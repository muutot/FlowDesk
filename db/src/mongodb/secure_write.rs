use super::*;

/// Upsert one device's encrypted snapshot document with a monotonic revision.
/// When `applied_op` is set, the idempotency key is recorded atomically with
/// the ciphertext so an ambiguous retry can be recognized.
pub(super) async fn upsert_secure_doc(
    col: &mongodb::Collection<Document>,
    device_id: &str,
    date: &str,
    blob: &str,
    applied_op: Option<&str>,
) -> Result<(), String> {
    let filter = doc! {
        "device_id": device_id,
        "date": date,
        "$or": [
            { "revision": { "$exists": false } },
            { "revision": { "$lt": i64::MAX } },
        ],
    };
    let mut update = doc! {
        "$set": {
            "device_id": device_id,
            "date": date,
            "blob": blob,
            "updated_at": now_secs(),
        },
        "$inc": { "revision": 1i64 },
    };
    if let Some(op_id) = applied_op {
        update.insert("$addToSet", doc! { "applied_ops": op_id });
    }
    col.update_one(filter, update)
        .upsert(true)
        .await
        .map_err(|e| format!("upsert secure doc for {date}: {e}"))?;
    Ok(())
}

impl<'a> SecureOps<'a> {
    /// Logical-day app-stats import: Overwrite replaces every device's app
    /// snapshot for the date with this device's copy; Merge adds to this
    /// device's snapshot (so the aggregate grows by the incoming values).
pub(super)     fn import_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let col = self.secure_app_collection_raw();
        match mode {
            ImportMode::Overwrite => {
                if app_stats.is_empty() {
                    self.rt.block_on(async {
                        col.delete_many(doc! { "date": date_str })
                            .await
                            .map_err(|e| format!("delete overwritten app stats: {e}"))?;
                        Ok::<(), String>(())
                    })?;
                } else {
                    let blob = self.encrypt_app_map_for(&device_id, date_str, app_stats)?;
                    self.rt.block_on(async {
                        upsert_secure_doc(&col, &device_id, date_str, &blob, None).await?;
                        col.delete_many(doc! {
                            "date": date_str,
                            "device_id": { "$ne": &device_id },
                        })
                        .await
                        .map_err(|e| format!("delete other devices' app stats: {e}"))?;
                        Ok::<(), String>(())
                    })?;
                }
            }
            ImportMode::Merge => {
                let existing = self.rt.block_on(async {
                    self.secure_app_collection()
                        .find_one(doc! { "device_id": &device_id, "date": date_str })
                        .await
                        .map_err(|e| format!("find local secure app stats: {e}"))
                })?;
                let mut merged = match existing {
                    Some(d) => {
                        validate_local_secure_doc(
                            &device_id,
                            date_str,
                            &d.device_id,
                            &d.date,
                        )?;
                        self.decrypt_app_blob_for(&d.blob, &device_id, date_str)?
                    }
                    None => HashMap::new(),
                };
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                let blob = self.encrypt_app_map_for(&device_id, date_str, &merged)?;
                self.rt.block_on(async {
                    upsert_secure_doc(&col, &device_id, date_str, &blob, None).await?;
                    Ok::<(), String>(())
                })?;
            }
        }
        Ok(())
    }

    /// Idempotent Merge app-stats import: the op id is stored atomically with
    /// the new ciphertext (`$addToSet`), so an ambiguous retry sees it and
    /// returns Ok without adding the incoming totals a second time.
pub(super)     fn import_daily_app_stats_with_op(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        op_id: &str,
    ) -> Result<(), String> {
        if mode == ImportMode::Overwrite {
            return self.import_daily_app_stats(date_str, app_stats, mode);
        }
        let device_id = self.sync.device_id.clone();
        let col = self.secure_app_collection_raw();
        let existing = self.rt.block_on(async {
            self.secure_app_collection()
                .find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("find local secure app stats: {e}"))
        })?;
        let mut merged = match existing {
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                if d.applied_ops.iter().any(|id| id == op_id) {
                    return Ok(());
                }
                self.decrypt_app_blob_for(&d.blob, &device_id, date_str)?
            }
            None => HashMap::new(),
        };
        checked_merge_app_stats(&mut merged, app_stats, date_str)?;
        let blob = self.encrypt_app_map_for(&device_id, date_str, &merged)?;
        self.rt.block_on(async {
            upsert_secure_doc(&col, &device_id, date_str, &blob, Some(op_id)).await?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

pub(super)     fn upsert_day_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let blob = self.encrypt_map_for(&device_id, date_str, data)?;
        let col = self.secure_collection();
        self.rt.block_on(async {
            // Monotonic revision: every accepted write increments it, so the
            // stored revision always reflects how many writes landed. It does
            // NOT reject concurrent multi-device writes (last-write-wins still
            // applies); its purpose is to keep the counter ordered, not to
            // serialize writers.
            let filter = doc! {
                "device_id": &device_id,
                "date": date_str,
                "$or": [
                    { "revision": { "$exists": false } },
                    { "revision": { "$lt": i64::MAX } },
                ],
            };
            let update = doc! {
                "$set": {
                    "device_id": &device_id,
                    "date": date_str,
                    "blob": blob,
                    "updated_at": now_secs(),
                },
                "$inc": { "revision": 1i64 },
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("upsert secure day: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

pub(super)     fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let col = self.secure_collection();
        // Read this device's existing snapshot for the day, merge, re-encrypt.
        let existing: Option<SecureStat> = self.rt.block_on(async {
            col.find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("find secure day: {e}"))
        })?;
        let mut merged = match existing {
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                self.decrypt_blob_for(&d.blob, &device_id, date_str)?
            }
            None => HashMap::new(),
        };
        for (k, v) in data {
            *merged.entry(k.clone()).or_insert(0) += *v;
        }
        let blob = self.encrypt_map_for(&device_id, date_str, &merged)?;
        self.rt.block_on(async {
            let filter = doc! {
                "device_id": &device_id,
                "date": date_str,
                "$or": [
                    { "revision": { "$exists": false } },
                    { "revision": { "$lt": i64::MAX } },
                ],
            };
            let update = doc! {
                "$set": {
                    "device_id": &device_id,
                    "date": date_str,
                    "blob": blob,
                    "updated_at": now_secs(),
                },
                "$inc": { "revision": 1i64 },
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("merge secure day: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

pub(super)     fn upsert_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let blob = self.encrypt_app_map_for(&device_id, date_str, app_stats)?;
        let col = self.secure_app_collection();
        self.rt.block_on(async {
            // Same monotonic-revision guard as the per-key secure upsert: it
            // keeps the counter ordered, but does not serialize writers.
            let filter = doc! {
                "device_id": &device_id,
                "date": date_str,
                "$or": [
                    { "revision": { "$exists": false } },
                    { "revision": { "$lt": i64::MAX } },
                ],
            };
            let update = doc! {
                "$set": {
                    "device_id": &device_id,
                    "date": date_str,
                    "blob": blob,
                    "updated_at": now_secs(),
                },
                "$inc": { "revision": 1i64 },
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("upsert secure app stats: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

pub(super)     fn clear_all(&self) -> Result<(), String> {
        let col = self.secure_collection();
        let apps = self.secure_app_collection();
        // The plain summary collection is written in secure mode too
        // (`upsert_daily_summary` has no sync-mode branch), so it must be
        // cleared as well — leftover peaks would survive a failover.
        let summary = self.summary_collection();
        self.rt.block_on(async {
            col.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear secure all: {e}"))?;
            apps.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear secure app stats: {e}"))?;
            summary
                .delete_many(doc! {})
                .await
                .map_err(|e| format!("clear secure summary: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }
}
