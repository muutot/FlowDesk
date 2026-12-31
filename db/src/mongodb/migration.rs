use super::*;

impl MongoBackend {
    /// Resolve the shared vault salt (from `{collection}_meta`, falling back
    /// to the local `.vault_salt` cache or a newly generated random salt),
    /// derive the v4 key exactly once and cache it on `SyncState`. Fails
    /// closed so a passphrase-protected backup can never continue without its
    /// key.
pub(super)     fn initialize_secure_vault(&self) -> Result<(), String> {
        let Some(sync) = self.sync.as_ref() else {
            return Ok(());
        };
        if sync.vault.get().is_some() {
            return Ok(());
        }
        let meta = self
            .collection_client()
            .database(&self.db_name)
            .collection::<Document>(&format!("{}_meta", self.collection_name));
        let meta_doc = self.rt.block_on(async {
            meta.find_one(doc! { "_id": VAULT_SALT_META_ID })
                .await
                .map_err(|e| format!("read vault salt metadata: {e}"))
        })?;
        let meta_salt = match meta_doc {
            Some(doc) => Some(parse_meta_vault_salt(&doc).ok_or_else(|| {
                format!(
                    "invalid vault_salt document in {}_meta",
                    self.collection_name
                )
            })?),
            None => None,
        };
        let (chosen, publish) = choose_vault_salt(meta_salt, sync.read_local_vault_salt())?;
        if publish {
            self.rt.block_on(async {
                meta.insert_one(doc! {
                    "_id": VAULT_SALT_META_ID,
                    "salt": encode_vault_salt(&chosen.salt),
                    "iterations": i64::from(chosen.iterations),
                    "created_at": now_secs(),
                })
                .await
                .map(|_| ())
                .map_err(|e| format!("write vault salt metadata: {e}"))
            })?;
        }
        sync.install_vault_key(chosen)?;
        Ok(())
    }

    /// One-time migration: rewrite legacy v1 (random-salt, per-record PBKDF2),
    /// v2 (fixed-salt cached key) and v3 (fixed-salt + AAD) blobs into v4
    /// envelopes sealed with the per-vault key, whose header carries the random
    /// vault salt/iterations and whose GCM tag also authenticates each record's
    /// collection, kind, device_id and date; seed `revision` for docs that
    /// lack it. Runs once at init; idempotent. The completion marker is only
    /// written when every collection was scanned with zero failures; once read
    /// or written, legacy blobs are refused at read time.
pub(super)     fn migrate_secure_blobs(&self) {
        let Some(sync) = self.sync.as_ref() else {
            return;
        };
        let meta = self
            .collection_client()
            .database(&self.db_name)
            .collection::<mongodb::bson::Document>(&format!("{}_meta", self.collection_name));
        let (v3_done, v4_done) = self.rt.block_on(async {
            let v3 = meta
                .find_one(doc! { "_id": SECURE_V3_MARKER })
                .await
                .map(|o| o.is_some())
                .unwrap_or(false);
            let v4 = meta
                .find_one(doc! { "_id": SECURE_V4_MARKER })
                .await
                .map(|o| o.is_some())
                .unwrap_or(false);
            (v3, v4)
        });
        if v3_done || v4_done {
            sync.v3_only.store(true, Ordering::Release);
        }
        if v4_done {
            sync.v4_only.store(true, Ordering::Release);
            return;
        }
        let collections = [
            (self.collection_name.clone(), "stats"),
            (format!("{}_app_secure", self.collection_name), "apps"),
        ];
        self.rt.block_on(async {
            let mut completed = true;
            let mut failures = 0usize;
            for (collection_name, kind) in &collections {
                let col = self
                    .collection_client()
                    .database(&self.db_name)
                    .collection::<Document>(collection_name);
                let mut cursor = match col.find(doc! {}).await {
                    Ok(c) => c,
                    Err(e) => {
                        twarn!(
                            "mongodb",
                            "secure migration find failed for {}: {}",
                            collection_name,
                            e
                        );
                        completed = false;
                        failures += 1;
                        continue;
                    }
                };
                let mut migrated = 0usize;
                loop {
                    let doc = match cursor.try_next().await {
                        Ok(Some(doc)) => doc,
                        Ok(None) => break,
                        Err(e) => {
                            // Migration is best-effort; stop loudly rather than
                            // silently treating a network error as EOF.
                            twarn!("mongodb", "secure migration cursor failed: {}", e);
                            completed = false;
                            failures += 1;
                            break;
                        }
                    };
                    let blob = match doc.get_str("blob") {
                        Ok(blob) => blob.to_string(),
                        Err(_) => continue,
                    };
                    let revision = doc.get_i64("revision").unwrap_or(0);
                    let device_id = doc.get_str("device_id").unwrap_or("").to_string();
                    let date = doc.get_str("date").unwrap_or("").to_string();
                    let aad = secure_blob_aad(&self.collection_name, kind, &device_id, &date);
                    let version = blob_version(&blob);
                    let Some(vault) = sync.vault.get().copied() else {
                        twarn!(
                            "mongodb",
                            "secure migration skipped {} {}/{}: vault key not initialized",
                            kind,
                            device_id,
                            date
                        );
                        completed = false;
                        failures += 1;
                        continue;
                    };
                    if version == Some(0x04) {
                        // Already a v4 envelope: verify it opens with the vault
                        // key before trusting the version byte (a legacy v1
                        // random salt can start with 0x04 too).
                        if crypto::decrypt_v4_with_key(&blob, &vault.key, &aad).is_ok() {
                            if revision == 0 {
                                let Some(id) = doc.get("_id").cloned() else {
                                    twarn!(
                                        "mongodb",
                                        "secure migration skipped v4 {} doc without _id",
                                        kind
                                    );
                                    completed = false;
                                    failures += 1;
                                    continue;
                                };
                                match col
                                    .update_one(
                                        doc! { "_id": id },
                                        doc! { "$set": { "revision": 1i64 } },
                                    )
                                    .await
                                {
                                    Ok(_) => migrated += 1,
                                    Err(e) => {
                                        twarn!(
                                            "mongodb",
                                            "secure migration revision update failed: {}",
                                            e
                                        );
                                        completed = false;
                                        failures += 1;
                                    }
                                }
                            }
                            continue;
                        }
                    }
                    let legacy_key = match sync.legacy_key() {
                        Ok(key) => key,
                        Err(e) => {
                            twarn!("mongodb", "derive legacy E2E key failed: {}", e);
                            completed = false;
                            failures += 1;
                            continue;
                        }
                    };
                    let new_blob = match migrate_legacy_blob(
                        &blob,
                        &sync.passphrase,
                        &legacy_key,
                        &vault,
                        &aad,
                    ) {
                        Ok(b) => b,
                        Err(e) => {
                            twarn!(
                                "mongodb",
                                "skip migrate {} {}/{}: {}",
                                collection_name,
                                device_id,
                                date,
                                e
                            );
                            completed = false;
                            failures += 1;
                            continue;
                        }
                    };
                    let Some(id) = doc.get("_id").cloned() else {
                        twarn!(
                            "mongodb",
                            "secure migration skipped legacy {} doc without _id",
                            kind
                        );
                        completed = false;
                        failures += 1;
                        continue;
                    };
                    let rev = if revision == 0 { 1 } else { revision };
                    let update = doc! {
                        "$set": {
                            "blob": new_blob,
                            "revision": rev as i64,
                            "updated_at": now_secs(),
                        }
                    };
                    match col.update_one(doc! { "_id": id }, update).await {
                        Ok(_) => migrated += 1,
                        Err(e) => {
                            twarn!("mongodb", "secure migration update failed: {}", e);
                            completed = false;
                            failures += 1;
                            break;
                        }
                    }
                }
                if migrated > 0 {
                    tinfo!(
                        "mongodb",
                        "Migrated {} secure {} records to v4 (vault key).",
                        migrated,
                        kind
                    );
                }
            }
            if should_write_migration_marker(completed, failures) {
                // Record completion so steady-state boots skip the scan and
                // legacy blobs are refused instead of silently accepted.
                match meta
                    .insert_one(doc! { "_id": SECURE_V4_MARKER, "migrated_at": now_secs() })
                    .await
                {
                    Ok(_) => {
                        sync.v3_only.store(true, Ordering::Release);
                        sync.v4_only.store(true, Ordering::Release);
                    }
                    Err(e) => {
                        // A concurrent device may have written the marker.
                        let exists = meta
                            .find_one(doc! { "_id": SECURE_V4_MARKER })
                            .await
                            .map(|o| o.is_some())
                            .unwrap_or(false);
                        if exists {
                            sync.v3_only.store(true, Ordering::Release);
                            sync.v4_only.store(true, Ordering::Release);
                        } else {
                            twarn!(
                                "mongodb",
                                "secure v4 migration completion marker failed: {}",
                                e
                            );
                        }
                    }
                }
            } else {
                twarn!(
                    "mongodb",
                    "secure v4 migration incomplete ({} failures); completion marker not written",
                    failures
                );
            }
        });
    }
}
