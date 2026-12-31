use super::*;

impl<'a> SecureOps<'a> {
pub(super)     fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        let col = self.secure_collection();
        let filter = export_date_filter("date", start_date, end_date);
        // Count first so progress has a total, then stream the cursor
        // straight into the per-date merge: materializing every encrypted
        // document (Vec<SecureStat>) would hold the whole collection twice.
        let total: u64 = self.rt.block_on(async {
            col.count_documents(filter.clone())
                .await
                .map_err(|e| format!("count secure export: {e}"))
        })?;
        progress.set_total(total);
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        let exported_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut out = String::with_capacity(total.saturating_mul(200) as usize);
        out.push('{');
        write_json_str(&mut out, "backend");
        out.push_str(":\"mongodb-secure\",");
        write_json_str(&mut out, "exported_at");
        out.push(':');
        write_json_str(&mut out, &exported_at);
        out.push_str(",\"records\":");

        // Secure mode stores one document per (device, date). Merge every
        // device's snapshot per date BEFORE emitting: writing one object per
        // document would produce duplicate JSON keys for a day seen by
        // multiple devices (parsers keep the last, silently dropping the
        // others), and flat records would repeat the same (date, key).
        let mut by_date: BTreeMap<String, HashMap<String, u64>> = BTreeMap::new();
        let mut current = 0u64;
        self.rt.block_on(async {
            let mut cursor = col
                .find(filter)
                .await
                .map_err(|e| format!("query secure export: {e}"))?;
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure export: {e}"))?
            {
                if progress.is_cancelled() {
                    return Err(crate::EXPORT_CANCELLED.to_string());
                }
                if !accept_secure_agg_doc(
                    &mut seen,
                    start_date,
                    end_date,
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                current += 1;
                progress.update_current(current);
                let entry = by_date.entry(d.date.clone()).or_default();
                for (k, v) in map {
                    *entry.entry(k).or_insert(0) += v;
                }
            }
            Ok::<(), String>(())
        })?;
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }

        if format == "flat" {
            out.push('[');
            let mut first = true;
            for (date, map) in &by_date {
                for (k, v) in map {
                    if first {
                        first = false;
                    } else {
                        out.push(',');
                    }
                    out.push_str("{\"date\":");
                    write_json_str(&mut out, date);
                    out.push_str(",\"key\":");
                    write_json_str(&mut out, k);
                    out.push_str(",\"count\":");
                    out.push_str(&v.to_string());
                    out.push('}');
                }
            }
            out.push(']');
        } else {
            // Nested format: { "YYYY-MM-DD": { "key": count, ... }, ... }
            out.push('{');
            let mut first_date = true;
            for (date, map) in &by_date {
                if first_date {
                    first_date = false;
                } else {
                    out.push(',');
                }
                write_json_str(&mut out, date);
                out.push_str(":{");
                let mut first_key = true;
                for (k, v) in map {
                    if first_key {
                        first_key = false;
                    } else {
                        out.push(',');
                    }
                    write_json_str(&mut out, k);
                    out.push(':');
                    out.push_str(&v.to_string());
                }
                out.push('}');
            }
            out.push('}');
        }
        out.push('}');
        Ok(out)
    }

pub(super)     fn import_from_json(
        &self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure> {
        let value: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("parse json: {e}"))?;
        let records_map = parse_import_records(&value)?;
        if records_map.is_empty() {
            twarn!("mongodb", "Import JSON contains 0 records, skipping.");
            return Ok(());
        }
        let device_id = self.sync.device_id.clone();
        let col_raw = self.secure_collection_raw();

        // Import semantics are logical-day based: reads/reports aggregate
        // every device's snapshot for a date, so imports must leave that
        // aggregate equal to the imported values (Overwrite) or equal to the
        // previous aggregate plus the incoming values (Merge).
        match mode {
            ImportMode::Overwrite => {
                // Encrypt everything before mutating any document so a
                // serialization/encryption failure cannot leave a partial day.
                let mut encrypted: Vec<(&str, Option<String>)> =
                    Vec::with_capacity(records_map.len());
                for (date, incoming) in &records_map {
                    let blob = if incoming.is_empty() {
                        None
                    } else {
                        Some(self.encrypt_map_for(&device_id, date, incoming)?)
                    };
                    encrypted.push((date.as_str(), blob));
                }
                self.rt
                    .block_on(async {
                        for (date, blob) in encrypted {
                            match blob {
                                Some(blob) => {
                                    // Write this device's snapshot first, then drop
                                    // every other device's document for the date.
                                    // A crash in between can only leave extra
                                    // counts, and retrying Overwrite converges.
                                    upsert_secure_doc(
                                        &col_raw,
                                        &device_id,
                                        date,
                                        &blob,
                                        None,
                                    )
                                    .await?;
                                    col_raw
                                        .delete_many(doc! {
                                            "date": date,
                                            "device_id": { "$ne": &device_id },
                                        })
                                        .await
                                        .map_err(|e| {
                                            format!("delete other devices for {date}: {e}")
                                        })?;
                                }
                                None => {
                                    col_raw
                                        .delete_many(doc! { "date": date })
                                        .await
                                        .map_err(|e| {
                                            format!("delete overwritten day {date}: {e}")
                                        })?;
                                }
                            }
                        }
                        Ok::<(), String>(())
                    })
                    .map_err(ImportFailure::remote_partial)?;
            }
            ImportMode::Merge => {
                // Merge into this device's own snapshot: the logical-day
                // aggregate then grows by the incoming values exactly once.
                // Validate and encrypt every date before writing any of them.
                let col = self.secure_collection();
                let dates: Vec<&str> = records_map.keys().map(String::as_str).collect();
                let existing_map: HashMap<String, SecureStat> = self
                    .rt
                    .block_on(async {
                        let mut cursor = col
                            .find(doc! {
                                "device_id": &device_id,
                                "date": { "$in": &dates },
                            })
                            .await
                            .map_err(|e| format!("find secure import days: {e}"))?;
                        let mut map = HashMap::new();
                        while let Some(d) = cursor
                            .try_next()
                            .await
                            .map_err(|e| format!("cursor secure import days: {e}"))?
                        {
                            map.insert(d.date.clone(), d);
                        }
                        Ok::<_, String>(map)
                    })
                    .map_err(ImportFailure::remote)?;
                let mut to_write: Vec<(&str, String)> = Vec::with_capacity(records_map.len());
                for (date, incoming) in &records_map {
                    if incoming.is_empty() {
                        continue;
                    }
                    let mut merged = match existing_map.get(date) {
                        Some(d) => {
                            validate_local_secure_doc(
                                &device_id,
                                date,
                                &d.device_id,
                                &d.date,
                            )?;
                            self.decrypt_blob_for(&d.blob, &device_id, date)?
                        }
                        None => HashMap::new(),
                    };
                    checked_merge_counts(&mut merged, incoming, date)?;
                    to_write.push((
                        date.as_str(),
                        self.encrypt_map_for(&device_id, date, &merged)?,
                    ));
                }
                // Sequential upserts instead of one bulk_write: older MongoDB
                // servers reject bulk_write, and per-date upserts are the same
                // operation one at a time.
                self.rt
                    .block_on(async {
                        for (date, blob) in to_write {
                            upsert_secure_doc(
                                &col_raw,
                                &device_id,
                                date,
                                &blob,
                                None,
                            )
                            .await?;
                        }
                        Ok::<(), String>(())
                    })
                    .map_err(ImportFailure::remote_partial)?;
            }
        }
        tinfo!(
            "mongodb",
            "Secure-imported {} date records (mode: {:?}).",
            records_map.len(),
            mode
        );
        Ok(())
    }
}
