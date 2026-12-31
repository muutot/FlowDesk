use super::*;

/// Maximum number of snapshot write operations kept in flight per backup
/// write wave. Keeps remote fan-out bounded while amortizing RTTs across days.
pub(super) const SNAPSHOT_WRITE_CONCURRENCY: usize = 32;

/// Run async write operations with bounded concurrency, starting the next
/// operation as soon as a slot frees instead of waiting for a fixed chunk's
/// slowest member.
pub(super) async fn run_bounded_writes<T, F, Fut>(
    items: Vec<T>,
    limit: usize,
    make: F,
) -> Result<(), String>
where
    T: Send + 'static,
    F: Fn(T) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    use futures::{StreamExt, TryStreamExt};
    futures::stream::iter(items)
        .map(make)
        .buffer_unordered(limit.max(1))
        .try_collect::<Vec<()>>()
        .await
        .map(|_| ())
}

impl DatabaseBackend for MongoBackend {
    fn backend_type(&self) -> BackendType {
        BackendType::MongoDb
    }

    fn identity(&self) -> String {
        let device = self
            .sync
            .as_ref()
            .map(|s| s.device_id.as_str())
            .unwrap_or("");
        format!(
            "mongodb:{}/{}:{}",
            self.db_name, self.collection_name, device
        )
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_initialized()
    }

    fn try_ping(&self) -> Result<(), String> {
        if !self.initialized.load(Ordering::Acquire) {
            return self.ensure_initialized();
        }
        self.ping_with_timeout(PROBE_PING_TIMEOUT)
    }

    fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
        if dates.is_empty() {
            return Ok(Vec::new());
        }
        let mut sorted = dates.to_vec();
        sorted.sort();
        let start = sorted.first().expect("non-empty dates").clone();
        let end = sorted.last().expect("non-empty dates").clone();
        // Three range queries total regardless of how many dirty dates exist.
        // In secure mode only this device's snapshots may seed the local
        // fallback base; the all-device aggregate is for reports/exports and
        // would double-count other devices when written back as our snapshot.
        let (counts_by_day, apps_by_day) = if let Some(ops) = self.secure_ops() {
            (
                ops.get_local_stats_by_day(&start, &end)?,
                ops.get_local_daily_app_stats_by_day(&start, &end)?,
            )
        } else {
            (
                self.get_stats_by_day(&start, &end)?,
                self.get_daily_app_stats_by_day(&start, &end)?,
            )
        };
        let peaks_by_day: HashMap<String, (u64, u64)> = self
            .get_daily_summary_range(&start, &end)?
            .into_iter()
            .map(|(date, kps, cps)| (date, (kps, cps)))
            .collect();
        let mut rows = Vec::with_capacity(sorted.len());
        for date in sorted {
            rows.push(DayRow {
                counts: counts_by_day.get(&date).cloned().unwrap_or_default(),
                peaks: peaks_by_day.get(&date).copied().unwrap_or((0, 0)),
                apps: apps_by_day.get(&date).cloned().unwrap_or_default(),
                date,
            });
        }
        Ok(rows)
    }

    fn upsert_day_snapshots(&self, rows: &[DayRow]) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        if let Some(ops) = self.secure_ops() {
            // Full-day snapshot sync uses replace semantics for the summary so
            // a lowered peak (e.g. after an Overwrite import) is not kept.
            // Encrypt every row up front (CPU-bound), then issue the three
            // write waves with bounded concurrency so secure backups scale
            // like the plaintext batch instead of 3 serial RTTs per date.
            let device_id = ops.sync.device_id.clone();
            let stats_col = ops.secure_collection_raw();
            let apps_col = ops.secure_app_collection_raw();
            let summary_col = ops.summary_collection();
            let mut prepared = Vec::with_capacity(rows.len());
            for row in rows {
                let stats_blob = ops.encrypt_map_for(&device_id, &row.date, &row.counts)?;
                let apps_blob = ops.encrypt_app_map_for(&device_id, &row.date, &row.apps)?;
                prepared.push((row.date.clone(), stats_blob, apps_blob, row.peaks));
            }
            return self.rt.block_on(async {
                let stats_items: Vec<(String, String)> = prepared
                    .iter()
                    .map(|(date, blob, _, _)| (date.clone(), blob.clone()))
                    .collect();
                run_bounded_writes(stats_items, SNAPSHOT_WRITE_CONCURRENCY, |(date, blob)| {
                    let col = stats_col.clone();
                    let device_id = device_id.clone();
                    async move { upsert_secure_doc(&col, &device_id, &date, &blob, None).await }
                })
                .await?;
                let summary_items: Vec<(String, (u64, u64))> = prepared
                    .iter()
                    .map(|(date, _, _, peaks)| (date.clone(), *peaks))
                    .collect();
                run_bounded_writes(
                    summary_items,
                    SNAPSHOT_WRITE_CONCURRENCY,
                    |(date, (peak_kps, peak_cps))| {
                        let summary = summary_col.clone();
                        async move {
                            summary
                                .update_one(
                                    doc! { "date": &date },
                                    summary_replace_update((peak_kps, peak_cps)),
                                )
                                .upsert(true)
                                .await
                                .map(|_| ())
                                .map_err(|e| format!("upsert daily summary {date}: {e}"))
                        }
                    },
                )
                .await?;
                let apps_items: Vec<(String, String)> = prepared
                    .iter()
                    .map(|(date, _, blob, _)| (date.clone(), blob.clone()))
                    .collect();
                run_bounded_writes(apps_items, SNAPSHOT_WRITE_CONCURRENCY, |(date, blob)| {
                    let col = apps_col.clone();
                    let device_id = device_id.clone();
                    async move { upsert_secure_doc(&col, &device_id, &date, &blob, None).await }
                })
                .await?;
                Ok::<(), String>(())
            });
        }
        let raw = self.raw_collection();
        let summary = self.summary_collection();
        let apps_col = self.app_stats_collection();
        self.rt.block_on(async {
            // Bounded concurrent waves: 3 waves total (counts, summaries,
            // apps) instead of 3 sequential round trips per dirty date.
            for chunk in rows.chunks(SNAPSHOT_WRITE_CONCURRENCY) {
                let mut futures = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let raw = raw.clone();
                    let date = row.date.clone();
                    let data = row.counts.clone();
                    futures.push(async move {
                        let mut stats = Document::new();
                        let mut any = false;
                        for (label, count) in &data {
                            if let Some(col) = label_to_column(label) {
                                stats.insert(col.into_owned(), *count as i64);
                                any = true;
                            }
                        }
                        if data.is_empty() || !any {
                            raw.delete_one(doc! { "_id": &date })
                                .await
                                .map(|_| ())
                                .map_err(|e| format!("delete day stats {date}: {e}"))
                        } else {
                            raw.replace_one(
                                doc! { "_id": &date },
                                doc! { "_id": &date, "stats": stats },
                            )
                            .upsert(true)
                            .await
                            .map(|_| ())
                            .map_err(|e| format!("upsert day stats {date}: {e}"))
                        }
                    });
                }
                futures::future::try_join_all(futures).await?;
            }
            for chunk in rows.chunks(SNAPSHOT_WRITE_CONCURRENCY) {
                let mut futures = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let summary = summary.clone();
                    let date = row.date.clone();
                    let (peak_kps, peak_cps) = row.peaks;
                    futures.push(async move {
                        summary
                            .update_one(
                                doc! { "date": &date },
                                summary_replace_update((peak_kps, peak_cps)),
                            )
                            .upsert(true)
                            .await
                            .map(|_| ())
                            .map_err(|e| format!("upsert daily summary {date}: {e}"))
                    });
                }
                futures::future::try_join_all(futures).await?;
            }
            for chunk in rows.chunks(SNAPSHOT_WRITE_CONCURRENCY) {
                let mut futures = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let col = apps_col.clone();
                    let date = row.date.clone();
                    let documents: Vec<AppStatDoc> = row
                        .apps
                        .iter()
                        .map(|(app, (keys, clicks))| AppStatDoc {
                            date: row.date.clone(),
                            app: app.clone(),
                            keys: *keys,
                            clicks: *clicks,
                        })
                        .collect();
                    futures.push(async move {
                        col.delete_many(doc! { "date": &date })
                            .await
                            .map_err(|e| format!("delete app stats {date}: {e}"))?;
                        if !documents.is_empty() {
                            col.insert_many(documents)
                                .await
                                .map_err(|e| format!("insert app stats {date}: {e}"))?;
                        }
                        Ok::<(), String>(())
                    });
                }
                futures::future::try_join_all(futures).await?;
            }
            Ok::<(), String>(())
        })
    }

    fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_stats_for_day(date_str);
        }
        let collection = self.raw_collection();
        self.rt.block_on(async {
            match collection
                .find_one(doc! { "_id": date_str })
                .await
                .map_err(|e| format!("query day stats: {e}"))?
            {
                Some(doc) => Ok(wide_doc_to_map(&doc)),
                None => Ok(HashMap::new()),
            }
        })
    }

    fn get_local_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_local_stats_for_day(date_str);
        }
        self.get_stats_for_day(date_str)
    }

    fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_stats_for_range(start_date, end_date);
        }
        let raw = self.raw_collection();
        let pipeline = vec![
            doc! { "$match": { "_id": { "$gte": start_date, "$lte": end_date } } },
            doc! { "$project": { "pairs": { "$objectToArray": "$stats" } } },
            doc! { "$unwind": "$pairs" },
            doc! { "$group": { "_id": "$pairs.k", "total": { "$sum": "$pairs.v" } } },
        ];
        self.rt.block_on(async {
            let t0 = Instant::now();
            let mut cursor = raw
                .aggregate(pipeline)
                .await
                .map_err(|e| format!("aggregate range: {e}"))?;
            let t1 = Instant::now();

            let mut aggregated = HashMap::new();
            let mut count = 0u64;
            let mut network_total = Duration::ZERO;
            let mut process_total = Duration::ZERO;
            loop {
                let fetch_start = Instant::now();
                let result = cursor
                    .try_next()
                    .await
                    .map_err(|e| format!("cursor: {e}"))?;
                network_total += fetch_start.elapsed();

                let Some(doc) = result else { break };
                count += 1;

                let proc_start = Instant::now();
                if let (Some(col), Some(value)) = (
                    doc.get_str("_id").ok(),
                    doc.get_i64("total").ok().map(|v| v as u64),
                ) {
                    if is_data_column(col) {
                        if let Some(label) = column_to_label(col) {
                            aggregated.insert(label, value);
                        }
                    }
                }
                process_total += proc_start.elapsed();
            }
            let t2 = Instant::now();

            tdebug!(
                "mongodb",
                "get_stats_for_range(start={}, end={}): \
                 aggregate(server)={:?}, iterate(network)={:?}, \
                 iterate(process)={:?} ({} docs), total={:?}",
                start_date,
                end_date,
                t1 - t0,
                network_total,
                process_total,
                count,
                t2 - t0,
            );
            Ok(aggregated)
        })
    }
    fn get_daily_totals(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_daily_totals(start_date, end_date);
        }
        let raw = self.raw_collection();
        let pipeline = vec![
            doc! { "$match": { "_id": { "$gte": start_date, "$lte": end_date } } },
            doc! { "$project": { "pairs": { "$objectToArray": "$stats" } } },
            doc! { "$unwind": "$pairs" },
            doc! { "$group": { "_id": "$_id", "total": { "$sum": "$pairs.v" } } },
            doc! { "$sort": { "_id": 1 } },
        ];
        self.rt.block_on(async {
            let mut cursor = raw
                .aggregate(pipeline)
                .await
                .map_err(|e| format!("aggregate daily totals: {e}"))?;
            let mut out = Vec::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor: {e}"))?
            {
                if let (Some(date), Some(total)) = (
                    doc.get_str("_id").ok(),
                    doc.get_i64("total").ok().map(|v| v as u64),
                ) {
                    out.push((date.to_string(), total));
                }
            }
            Ok(out)
        })
    }

    fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_stats_by_day(start_date, end_date);
        }
        let raw = self.raw_collection();
        // One cursor over the whole range instead of the trait default's
        // per-date loop (an N+1 of round trips on every Hindsight report).
        self.rt.block_on(async {
            let mut cursor = raw
                .find(doc! { "_id": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query stats by day: {e}"))?;
            let mut out = HashMap::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor stats by day: {e}"))?
            {
                let Some(date) = doc
                    .get("_id")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                else {
                    continue;
                };
                out.insert(date, wide_doc_to_map(&doc));
            }
            Ok(out)
        })
    }

    fn upsert_day_stats(&self, date_str: &str, data: &HashMap<String, u64>) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.upsert_day_stats(date_str, data);
        }
        let raw = self.raw_collection();
        let t0 = Instant::now();
        let key_count = data.len();
        let is_empty = data.is_empty();
        self.rt.block_on(async {
            if data.is_empty() {
                raw.delete_one(doc! { "_id": date_str })
                    .await
                    .map_err(|e| format!("delete day stats: {e}"))?;
            } else {
                let mut stats = Document::new();
                let mut any = false;
                for (label, count) in data.iter() {
                    if let Some(col) = label_to_column(label) {
                        stats.insert(col.into_owned(), *count as i64);
                        any = true;
                    }
                }
                if any {
                    raw.replace_one(
                        doc! { "_id": date_str },
                        doc! { "_id": date_str, "stats": stats },
                    )
                    .upsert(true)
                    .await
                    .map_err(|e| format!("upsert day stats: {e}"))?;
                } else {
                    raw.delete_one(doc! { "_id": date_str })
                        .await
                        .map_err(|e| format!("delete unmappable: {e}"))?;
                }
            }
            let t1 = Instant::now();
            tdebug!(
                "mongodb",
                "upsert_day_stats({}): {:?} ({} keys{})",
                date_str,
                t1 - t0,
                key_count,
                if is_empty { ", empty" } else { "" },
            );
            Ok(())
        })
    }

    fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.merge_incremental_stats(date_str, data);
        }
        let raw = self.raw_collection();
        let t0 = Instant::now();
        let key_count = data.len();

        if data.is_empty() {
            tdebug!(
                "mongodb",
                "merge_incremental_stats({}): empty, nothing to do",
                date_str
            );
            return Ok(());
        }

        self.rt.block_on(async {
            let mut inc = Document::new();
            for (label, count) in data.iter() {
                if let Some(col) = label_to_column(label) {
                    inc.insert(format!("stats.{}", col), *count as i64);
                }
            }
            if inc.is_empty() {
                return Ok(());
            }
            raw.update_one(
                doc! { "_id": date_str },
                doc! { "$inc": inc },
            )
            .upsert(true)
            .await
            .map_err(|e| format!("merge inc stats: {e}"))?;
            let t1 = Instant::now();
            tdebug!(
                "mongodb",
                "merge_incremental_stats({}): update={:?} ({} keys)",
                date_str,
                t1 - t0,
                key_count,
            );
            Ok(())
        })
    }

    fn upsert_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": date_str };
            // `$max` keeps the stored peak monotonic AND creates the fields on
            // insert when the filter misses. Adding `$set` on the same paths
            // makes MongoDB reject the update with ConflictingUpdateOperators
            // (code 40), so `$max` alone is both sufficient and correct.
            let update = doc! {
                "$max": {
                    "peak_kps": peak_kps as i64,
                    "peak_cps": peak_cps as i64,
                }
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("upsert daily summary: {e}"))?;
            Ok(())
        })
    }

    fn replace_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": date_str };
            col.update_one(filter, summary_replace_update((peak_kps, peak_cps)))
                .upsert(true)
                .await
                .map_err(|e| format!("replace daily summary: {e}"))?;
            Ok(())
        })
    }

    fn get_daily_summary(&self, date_str: &str) -> Result<Option<(u64, u64)>, String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": date_str };
            match col.find_one(filter).await {
                Ok(Some(doc)) => Ok(Some((doc.peak_kps, doc.peak_cps))),
                Ok(None) => Ok(None),
                Err(e) => Err(format!("get daily summary: {e}")),
            }
        })
    }

    fn get_daily_summary_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64, u64)>, String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": { "$gte": start_date, "$lte": end_date } };
            let mut cursor = col
                .find(filter)
                .sort(doc! { "date": 1i32 })
                .await
                .map_err(|e| format!("summary range find: {e}"))?;
            let mut out = Vec::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("summary range cursor: {e}"))?
            {
                out.push((doc.date, doc.peak_kps, doc.peak_cps));
            }
            Ok(out)
        })
    }

    fn upsert_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.upsert_daily_app_stats(date_str, app_stats);
        }
        // The map is the full-day cumulative; replace (not add) it.
        let col = self.app_stats_collection();
        self.rt.block_on(async {
            if app_stats.is_empty() {
                col.delete_many(doc! { "date": date_str })
                    .await
                    .map_err(|e| format!("delete app stats: {e}"))?;
                return Ok(());
            }
            let documents: Vec<AppStatDoc> = app_stats
                .iter()
                .map(|(app, (keys, clicks))| AppStatDoc {
                    date: date_str.to_string(),
                    app: app.clone(),
                    keys: *keys,
                    clicks: *clicks,
                })
                .collect();
            // A mixed DeleteManyModel+InsertOneModel bulk_write requires
            // MongoDB 8.0+; on older servers it fails with "the bulk write
            // feature is only supported on MongoDB 8.0+". delete_many +
            // insert_many keeps this path portable across server versions.
            col.delete_many(doc! { "date": date_str })
                .await
                .map_err(|e| format!("delete app stats: {e}"))?;
            if !documents.is_empty() {
                col.insert_many(documents)
                    .await
                    .map_err(|e| format!("insert app stats: {e}"))?;
            }
            Ok::<(), String>(())
        })
    }

    fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_daily_app_stats_range(start_date, end_date);
        }
        let col = self.app_stats_collection();
        let pipeline = vec![
            doc! { "$match": { "date": { "$gte": start_date, "$lte": end_date } } },
            doc! { "$group": { "_id": "$app", "keys": { "$sum": "$keys" }, "clicks": { "$sum": "$clicks" } } },
        ];
        self.rt.block_on(async {
            let mut cursor = col
                .aggregate(pipeline)
                .await
                .map_err(|e| format!("aggregate app stats: {e}"))?;
            let mut out = HashMap::new();
            // A cursor error is NOT end-of-stream: returning a partial map as
            // Ok would silently under-report the top-apps ranking. Propagate.
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("aggregate app stats cursor: {e}"))?
            {
                if let (Some(app), Some(keys), Some(clicks)) = (
                    doc.get_str("_id").ok().map(String::from),
                    doc.get_i64("keys").ok().map(|v| v as u64),
                    doc.get_i64("clicks").ok().map(|v| v as u64),
                ) {
                    out.insert(app, (keys, clicks));
                }
            }
            Ok(out)
        })
    }

    fn get_local_daily_app_stats(
        &self,
        date_str: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_local_daily_app_stats(date_str);
        }
        self.get_daily_app_stats_range(date_str, date_str)
    }

    fn import_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.import_daily_app_stats(date_str, app_stats, mode);
        }
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date_str, app_stats),
            ImportMode::Merge => {
                let mut merged = self.get_daily_app_stats_range(date_str, date_str)?;
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                self.upsert_daily_app_stats(date_str, &merged)
            }
        }
    }

    fn import_daily_app_stats_with_op(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        op_id: &str,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.import_daily_app_stats_with_op(date_str, app_stats, mode, op_id);
        }
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date_str, app_stats),
            ImportMode::Merge => {
                // The marker records the merged result BEFORE the day is
                // replaced. A retry that finds the marker re-applies the same
                // absolute result instead of merging the incoming values a
                // second time.
                let ops_col = self.applied_ops_collection();
                let existing: Option<Document> = self.rt.block_on(async {
                    ops_col
                        .find_one(doc! { "_id": op_id })
                        .await
                        .map_err(|e| format!("find applied import op: {e}"))
                })?;
                if let Some(marker) = existing {
                    if marker.get_str("date").ok() != Some(date_str) {
                        return Err(format!(
                            "applied import op {} belongs to a different date",
                            op_id
                        ));
                    }
                    let apps = marker
                        .get_array("apps")
                        .map(|arr| decode_app_entries(arr))
                        .map_err(|e| format!("applied import op {} missing apps: {e}", op_id))?;
                    return self.upsert_daily_app_stats(date_str, &apps);
                }
                let mut merged = self.get_daily_app_stats_range(date_str, date_str)?;
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                let marker = doc! {
                    "_id": op_id,
                    "date": date_str,
                    "applied_at": now_secs(),
                    "apps": encode_app_entries(&merged),
                };
                self.rt.block_on(async {
                    ops_col
                        .replace_one(doc! { "_id": op_id }, marker)
                        .upsert(true)
                        .await
                        .map_err(|e| format!("record applied import op: {e}"))?;
                    Ok::<(), String>(())
                })?;
                self.upsert_daily_app_stats(date_str, &merged)
            }
        }
    }

    fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_daily_app_stats_by_day(start_date, end_date);
        }
        let col = self.app_stats_collection();
        // One cursor over the range instead of the trait default's per-date
        // loop (an N+1 of round trips on every Hindsight report).
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query app stats by day: {e}"))?;
            let mut out: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor app stats by day: {e}"))?
            {
                let entry = out.entry(doc.date.clone()).or_default();
                let e = entry.entry(doc.app.clone()).or_insert((0, 0));
                e.0 += doc.keys;
                e.1 += doc.clicks;
            }
            Ok(out)
        })
    }

    fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        if let Some(ops) = self.secure_ops() {
            return ops.export_to_json(format, start_date, end_date, progress);
        }
        let raw = self.raw_collection();

        let filter = export_date_filter("_id", start_date, end_date);

        self.rt.block_on(async {
            let total = raw
                .count_documents(filter.clone())
                .await
                .map_err(|e| format!("count: {e}"))?;
            progress.set_total(total);
            if progress.is_cancelled() {
                return Err(crate::EXPORT_CANCELLED.to_string());
            }

            let mut cursor = raw
                .find(filter)
                .sort(doc! { "_id": 1i32 })
                .await
                .map_err(|e| format!("query export: {e}"))?;

            let mut out = String::with_capacity((total as usize).saturating_mul(80));
            let exported_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

            out.push('{');
            write_json_str(&mut out, "backend");
            out.push_str(":\"mongodb\",");
            write_json_str(&mut out, "exported_at");
            out.push(':');
            write_json_str(&mut out, &exported_at);
            out.push_str(",\"records\":");

            let processed = match format {
                "flat" => {
                    out.push('[');
                    let mut first = true;
                    let mut current = 0u64;
                    let mut last_pct = -1i32;
                    while let Some(doc) = cursor
                        .try_next()
                        .await
                        .map_err(|e| format!("cursor: {e}"))?
                    {
                        if progress.is_cancelled() {
                            return Err(crate::EXPORT_CANCELLED.to_string());
                        }
                        current += 1;
                        let _pct = update_export_progress(progress, current, total, &mut last_pct);
                        let date = doc.get_str("_id").unwrap_or("").to_string();
                        if let Ok(stats) = doc.get_document("stats") {
                            for (col, val) in stats.iter() {
                                let cnt = val.as_i64().unwrap_or(0);
                                if cnt <= 0 {
                                    continue;
                                }
                                let Some(label) = column_to_label(col) else {
                                    continue;
                                };
                                if first {
                                    first = false;
                                } else {
                                    out.push(',');
                                }
                                out.push_str("{\"date\":");
                                write_json_str(&mut out, &date);
                                out.push_str(",\"key\":");
                                write_json_str(&mut out, &label);
                                out.push_str(",\"count\":");
                                out.push_str(&cnt.to_string());
                                out.push('}');
                            }
                        }
                    }
                    out.push(']');
                    current
                }
                _ => {
                    out.push('{');
                    let mut first_date = true;
                    let mut current = 0u64;
                    let mut last_pct = -1i32;
                    while let Some(doc) = cursor
                        .try_next()
                        .await
                        .map_err(|e| format!("cursor: {e}"))?
                    {
                        if progress.is_cancelled() {
                            return Err(crate::EXPORT_CANCELLED.to_string());
                        }
                        current += 1;
                        let _pct = update_export_progress(progress, current, total, &mut last_pct);
                        let date = doc.get_str("_id").unwrap_or("").to_string();
                        if !first_date {
                            out.push(',');
                        }
                        first_date = false;
                        write_json_str(&mut out, &date);
                        out.push_str(":{");
                        let mut first_key = true;
                        if let Ok(stats) = doc.get_document("stats") {
                            for (col, val) in stats.iter() {
                                let cnt = val.as_i64().unwrap_or(0);
                                if cnt <= 0 {
                                    continue;
                                }
                                let Some(label) = column_to_label(col) else {
                                    continue;
                                };
                                if first_key {
                                    first_key = false;
                                } else {
                                    out.push(',');
                                }
                                write_json_str(&mut out, &label);
                                out.push(':');
                                out.push_str(&cnt.to_string());
                            }
                        }
                        out.push('}');
                    }
                    out.push('}');
                    current
                }
            };
            if progress.is_cancelled() {
                return Err(crate::EXPORT_CANCELLED.to_string());
            }
            tdebug!(
                "mongodb",
                "export cursor exhausted: processed={}, expected={}",
                processed,
                total
            );
            out.push('}');
            Ok(out)
        })
    }
    fn import_from_json(
        &mut self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure> {
        if let Some(ops) = self.secure_ops() {
            return ops.import_from_json(json_str, mode);
        }
        let value: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("parse json: {e}"))?;
        let records_map = parse_import_records(&value)?;
        if records_map.is_empty() {
            twarn!("mongodb", "Import JSON contains 0 records, skipping.");
            return Ok(());
        }

        let total = records_map.len();
        let raw = self.raw_collection();
        let existing_map = if mode == ImportMode::Merge {
            let dates: Vec<String> = records_map.keys().cloned().collect();
            self.rt
                .block_on(async {
                    let filter = doc! { "_id": { "$in": &dates } };
                    let mut existing: HashMap<String, HashMap<String, u64>> = HashMap::new();
                    let mut cursor = raw
                        .find(filter)
                        .await
                        .map_err(|e| format!("query for merge: {e}"))?;
                    while let Some(d) = cursor
                        .try_next()
                        .await
                        .map_err(|e| format!("cursor: {e}"))?
                    {
                        if let Some(date) = d.get_str("_id").ok().map(String::from) {
                            existing.insert(date, wide_doc_to_map(&d));
                        }
                    }
                    Ok::<_, String>(existing)
                })
                .map_err(ImportFailure::remote)?
        } else {
            HashMap::new()
        };

        // Build and validate every document BEFORE touching the collection.
        // The old delete_many-then-insert flow permanently lost existing days
        // when a later overflow check or insert failed; per-date upserts are
        // atomic and make retries idempotent.
        let docs = build_plaintext_import_docs(&records_map, existing_map, mode)?;
        self.rt
            .block_on(async {
                for (date, document) in docs {
                    raw.replace_one(doc! { "_id": &date }, document)
                        .upsert(true)
                        .await
                        .map_err(|e| format!("replace imported day {date}: {e}"))?;
                }
                Ok::<(), String>(())
            })
            .map_err(ImportFailure::remote_partial)?;

        tinfo!(
            "mongodb",
            "Imported {} date records from JSON (mode: {:?}).",
            total,
            mode
        );
        Ok(())
    }

    fn get_dates(&self) -> Result<Vec<String>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_dates();
        }
        let raw = self.raw_collection();
        let dates = self.rt.block_on(async {
            let cursor = raw
                .distinct("_id", doc! {})
                .await
                .map_err(|e| format!("distinct dates: {e}"))?;
            let mut out: Vec<String> = cursor
                .into_iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            out.sort();
            Ok::<Vec<String>, String>(out)
        })?;
        Ok(dates)
    }

    fn clear_all(&self) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.clear_all();
        }
        let raw = self.raw_collection();
        let summary = self.summary_collection();
        let apps = self.app_stats_collection();
        let applied_ops = self.applied_ops_collection();
        self.rt.block_on(async {
            // Clear main + companion collections; leaving stale peak/app docs
            // would desync reports after a fallback-to-primary failover.
            raw.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear all: {e}"))?;
            summary
                .delete_many(doc! {})
                .await
                .map_err(|e| format!("clear summary: {e}"))?;
            apps.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear app stats: {e}"))?;
            applied_ops
                .delete_many(doc! {})
                .await
                .map_err(|e| format!("clear applied ops: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }
}
