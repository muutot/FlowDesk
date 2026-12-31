use super::*;

impl<'a> SecureOps<'a> {
pub(super)     fn secure_collection(&self) -> mongodb::Collection<SecureStat> {
        self.client
            .database(self.db_name)
            .collection(self.collection_name)
    }

pub(super)     fn secure_app_collection(&self) -> mongodb::Collection<SecureAppStat> {
        self.client
            .database(self.db_name)
            .collection(&format!("{}_app_secure", self.collection_name))
    }

pub(super)     fn summary_collection(&self) -> mongodb::Collection<FlatSummary> {
        self.client
            .database(self.db_name)
            .collection(&format!("{}_summary", self.collection_name))
    }

pub(super)     fn encrypt_map_for(
        &self,
        device_id: &str,
        date: &str,
        data: &HashMap<String, u64>,
    ) -> Result<String, String> {
        let json = serde_json::to_string(data).map_err(|e| format!("serialize day: {e}"))?;
        let aad = secure_blob_aad(self.collection_name, "stats", device_id, date);
        self.sync.encrypt_for(json.as_bytes(), &aad)
    }

pub(super)     fn decrypt_blob_for(
        &self,
        blob: &str,
        device_id: &str,
        date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        let aad = secure_blob_aad(self.collection_name, "stats", device_id, date);
        let bytes = decrypt_secure_blob(blob, self.sync, &aad)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("parse decrypted day: {e}"))
    }

pub(super)     fn encrypt_app_map_for(
        &self,
        device_id: &str,
        date: &str,
        data: &HashMap<String, (u64, u64)>,
    ) -> Result<String, String> {
        let json = serde_json::to_string(data).map_err(|e| format!("serialize app day: {e}"))?;
        let aad = secure_blob_aad(self.collection_name, "apps", device_id, date);
        self.sync.encrypt_for(json.as_bytes(), &aad)
    }

pub(super)     fn decrypt_app_blob_for(
        &self,
        blob: &str,
        device_id: &str,
        date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let aad = secure_blob_aad(self.collection_name, "apps", device_id, date);
        let bytes = decrypt_secure_blob(blob, self.sync, &aad)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("parse decrypted app day: {e}"))
    }

pub(super)     fn secure_collection_raw(&self) -> mongodb::Collection<Document> {
        self.client.database(self.db_name).collection(self.collection_name)
    }

pub(super)     fn secure_app_collection_raw(&self) -> mongodb::Collection<Document> {
        self.client
            .database(self.db_name)
            .collection(&format!("{}_app_secure", self.collection_name))
    }

    /// Read this device's own snapshot for `date_str` (never other devices').
pub(super)     fn get_local_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        let col = self.secure_collection();
        let device_id = self.sync.device_id.clone();
        let doc = self.rt.block_on(async {
            col.find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("query local secure day: {e}"))
        })?;
        match doc {
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                self.decrypt_blob_for(&d.blob, &device_id, date_str)
            }
            None => Ok(HashMap::new()),
        }
    }

    /// Read this device's own per-app snapshot for `date_str`.
pub(super)     fn get_local_daily_app_stats(
        &self,
        date_str: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let col = self.secure_app_collection();
        let device_id = self.sync.device_id.clone();
        let doc = self.rt.block_on(async {
            col.find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("query local secure app stats: {e}"))
        })?;
        match doc {
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                self.decrypt_app_blob_for(&d.blob, &device_id, date_str)
            }
            None => Ok(HashMap::new()),
        }
    }

    /// This device's own snapshots across a date range, for fallback
    /// mirroring. Aggregate reads below sum every device and are only valid
    /// for reports/exports, never as a per-device base.
pub(super)     fn get_local_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        let col = self.secure_collection();
        let device_id = self.sync.device_id.clone();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! {
                    "device_id": &device_id,
                    "date": { "$gte": start_date, "$lte": end_date },
                })
                .await
                .map_err(|e| format!("query local secure stats by day: {e}"))?;
            let mut out: HashMap<String, HashMap<String, u64>> = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor local secure stats by day: {e}"))?
            {
                validate_local_secure_doc(&device_id, &d.date, &d.device_id, &d.date)?;
                let map = self.decrypt_blob_for(&d.blob, &device_id, &d.date)?;
                out.insert(d.date.clone(), map);
            }
            Ok(out)
        })
    }

pub(super)     fn get_local_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        let col = self.secure_app_collection();
        let device_id = self.sync.device_id.clone();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! {
                    "device_id": &device_id,
                    "date": { "$gte": start_date, "$lte": end_date },
                })
                .await
                .map_err(|e| format!("query local secure app stats by day: {e}"))?;
            let mut out: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor local secure app stats by day: {e}"))?
            {
                validate_local_secure_doc(&device_id, &d.date, &d.device_id, &d.date)?;
                let map = self.decrypt_app_blob_for(&d.blob, &device_id, &d.date)?;
                out.insert(d.date.clone(), map);
            }
            Ok(out)
        })
    }

pub(super)     fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure stats by day: {e}"))?;
            // One document per (device, date): sum each device's snapshot into
            // the day's map, mirroring get_stats_for_day_secure per day.
            let mut out: HashMap<String, HashMap<String, u64>> = HashMap::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure stats by day: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                let entry = out.entry(d.date.clone()).or_default();
                for (k, v) in map {
                    *entry.entry(k).or_insert(0) += v;
                }
            }
            Ok(out)
        })
    }

pub(super)     fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        let col = self.secure_app_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure app stats by day: {e}"))?;
            // One document per (device, date): sum each device's snapshot into
            // the day's per-app map, mirroring get_daily_app_stats_range_secure.
            let mut out: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure app stats by day: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_app_blob_for(&d.blob, &d.device_id, &d.date)?;
                let entry = out.entry(d.date.clone()).or_default();
                for (app, (keys, clicks)) in map {
                    let e = entry.entry(app).or_insert((0, 0));
                    e.0 += keys;
                    e.1 += clicks;
                }
            }
            Ok(out)
        })
    }

pub(super)     fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        // Stream the cursor: a day can have one document per device, and we
        // must not hold all encrypted blobs + decrypted maps in memory at once.
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": date_str })
                .await
                .map_err(|e| format!("query secure day: {e}"))?;
            let mut out = HashMap::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure day: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(date_str),
                    Some(date_str),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                for (k, v) in map {
                    *out.entry(k).or_insert(0) += v;
                }
            }
            Ok(out)
        })
    }

pub(super)     fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure range: {e}"))?;
            let mut out = HashMap::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure range: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                for (k, v) in map {
                    *out.entry(k).or_insert(0) += v;
                }
            }
            Ok(out)
        })
    }

pub(super)     fn get_daily_totals(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure totals: {e}"))?;
            // Per-date total = sum of that day's counts across all device snapshots.
            // Streaming keeps memory bounded to the number of distinct dates.
            let mut totals: HashMap<String, u64> = HashMap::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure totals: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                let day_total: u64 = map.values().sum();
                *totals.entry(d.date.clone()).or_insert(0) += day_total;
            }
            let mut out: Vec<(String, u64)> = totals.into_iter().collect();
            out.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(out)
        })
    }

pub(super)     fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let col = self.secure_app_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure app range: {e}"))?;
            // Sum per-app (keys, clicks) across all device-day snapshots,
            // streaming the cursor to keep memory bounded.
            let mut out = HashMap::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure app range: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
                let map = self.decrypt_app_blob_for(&d.blob, &d.device_id, &d.date)?;
                for (app, (keys, clicks)) in map {
                    let entry = out.entry(app).or_insert((0u64, 0u64));
                    entry.0 += keys;
                    entry.1 += clicks;
                }
            }
            Ok(out)
        })
    }

pub(super)     fn get_dates(&self) -> Result<Vec<String>, String> {
        let col = self.secure_collection();
        let dates: Vec<String> = self.rt.block_on(async {
            let mut cursor = col
                .distinct("date", doc! {})
                .await
                .map_err(|e| format!("distinct secure dates: {e}"))?
                .into_iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect::<Vec<_>>();
            cursor.sort();
            Ok::<Vec<String>, String>(cursor)
        })?;
        Ok(dates)
    }
}
