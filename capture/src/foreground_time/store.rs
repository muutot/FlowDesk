use super::*;

/// Persisted usage store. One SQLite file, independent of the input journal so
/// adding this feature cannot corrupt or migrate existing databases.
///
/// `daily_usage` and `hourly_usage` stay compact per-(date, app) aggregates
/// (the 90-day benchmark showed 1.22 MB / 18000 rows for the old per-session
/// layout versus ~4 KB / 450 rows here). `foreground_segments` additionally
/// keeps merged, hour/day-split precise spans for the one-day timeline; it is
/// bounded by a configurable retention window while the aggregates are kept.
pub struct UsageStore {
    pub(super) conn: Mutex<Connection>,
    /// User-defined categories with an O(1) in-memory app->category index.
    /// Separate SQLite connection (WAL allows concurrent readers/writers), so
    /// category CRUD never blocks the 30s sampler write lock.
    pub(super) categories: Arc<crate::categories::CategoryStore>,
    /// Retention window for precise foreground segments. Older segments are
    /// dropped while daily/hourly aggregates remain; configured at startup.
    pub(super) segments_keep_days: AtomicU32,
    pub(super) segments_retention_enabled: AtomicBool,
    /// Local date of the last automatic retention prune.
    pub(super) last_prune_date: Mutex<String>,
}

impl UsageStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| {
            format!("数据库 {} 不可写或无法打开：{e}", path.display())
        })?;
        Self::open_with_connection(conn, path)
    }

pub(super)     fn open_with_connection(mut conn: Connection, path: &Path) -> Result<Self, String> {
        // Opening the file and reading the schema is not enough on a read-only
        // database or protected directory; prove write access before starting
        // the sampler so collection cannot silently fail every seal.
        crate::storage::verify_writable(&conn, &path.display().to_string())?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        // The pre-v3.1 `hourly_usage` stored a frozen `category` instead of the
        // app name. Category is now derived at query time so reassignments
        // reclassify history consistently across every view; those old rows
        // carry no app identity and cannot be reclassified. Drop the table and
        // rebuild it from `daily_usage` below (see `rebuild_hourly_in`).
        let legacy_hourly = {
            let has_table: u32 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='hourly_usage'",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            has_table > 0
                && conn
                    .query_row(
                        "SELECT COUNT(*) FROM pragma_table_info('hourly_usage') WHERE name='process_name'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0)
                    == 0
        };
        if legacy_hourly {
            conn.execute_batch("DROP TABLE hourly_usage;")
                .map_err(|e| e.to_string())?;
        }
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS daily_usage (
                 local_date TEXT NOT NULL,
                 process_name TEXT NOT NULL,
                 seconds INTEGER NOT NULL,
                 category TEXT NOT NULL,
                 PRIMARY KEY(local_date, process_name)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS hourly_usage (
                 local_date TEXT NOT NULL,
                 local_hour INTEGER NOT NULL,
                 process_name TEXT NOT NULL,
                 seconds INTEGER NOT NULL,
                 PRIMARY KEY(local_date, local_hour, process_name)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS foreground_segments (
                 local_date TEXT NOT NULL,
                 start_secs INTEGER NOT NULL,
                 end_secs INTEGER NOT NULL,
                 process_name TEXT NOT NULL,
                 PRIMARY KEY(local_date, start_secs, process_name)
             ) WITHOUT ROWID;",
        )
        .map_err(|e| e.to_string())?;
        // One-time migration from the old per-session `app_sessions` table.
        // Aggregate every finite, positive-duration session into the new table;
        // preserve all historical time, never delete the old rows (non-destructive).
        let has_old: u32 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='app_sessions'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_old > 0 {
            let migrated: u32 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='app_sessions_migrated'",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if migrated == 0 {
                let tx = conn.transaction().map_err(|e| e.to_string())?;
                {
                    let mut stmt = tx
                        .prepare(
                            "SELECT local_date, process_name, SUM(duration_secs), category
                             FROM app_sessions WHERE duration_secs > 0
                             GROUP BY local_date, process_name",
                        )
                        .map_err(|e| e.to_string())?;
                    let rows = stmt
                        .query_map([], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, i64>(2)?,
                                r.get::<_, String>(3).unwrap_or_else(|_| "other".to_string()),
                            ))
                        })
                        .map_err(|e| e.to_string())?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|e| e.to_string())?;
                    for (date, app, secs, category) in rows {
                        tx.execute(
                            "INSERT INTO daily_usage(local_date, process_name, seconds, category)
                             VALUES(?1,?2,?3,?4)
                             ON CONFLICT(local_date, process_name) DO UPDATE SET
                               seconds = seconds + excluded.seconds",
                            params![date, app, secs, category],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
                tx.execute(
                    "CREATE TABLE IF NOT EXISTS app_sessions_migrated(flag INTEGER)",
                    [],
                )
                .map_err(|e| e.to_string())?;
                tx.commit().map_err(|e| e.to_string())?;
            }
        }
        // Only repair when the legacy schema was just dropped, or when the
        // hourly cache is empty despite daily data existing (old daily-only
        // restore). NEVER rebuild on a normal restart: that would replace all
        // accurate hour-of-day samples with hour-0 placeholders.
        let hourly_rows: u32 = conn
            .query_row("SELECT COUNT(*) FROM hourly_usage", [], |r| r.get(0))
            .unwrap_or(0);
        let daily_rows: u32 = conn
            .query_row("SELECT COUNT(*) FROM daily_usage", [], |r| r.get(0))
            .unwrap_or(0);
        if legacy_hourly || (hourly_rows == 0 && daily_rows > 0) {
            Self::rebuild_hourly_in(&mut conn)?;
        }
        let cat_conn = Connection::open(path).map_err(|e| e.to_string())?;
        // Same write contention as the main connection: category CRUD can
        // arrive mid-seal (the sampler holds the daily_usage write lock for
        // a moment every ROLL_AFTER_SECS), so it must wait instead of
        // failing with an immediate SQLITE_BUSY.
        cat_conn
            .busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let categories = Arc::new(crate::categories::CategoryStore::open(cat_conn)?);
        Ok(Self {
            conn: Mutex::new(conn),
            categories,
            segments_keep_days: AtomicU32::new(180),
            segments_retention_enabled: AtomicBool::new(false),
            last_prune_date: Mutex::new(String::new()),
        })
    }

    /// Rebuild `hourly_usage` from the authoritative `daily_usage` table.
    /// Used only when there is no trustworthy hourly data to keep (legacy
    /// schema migration, empty cache after a daily-only restore, or an
    /// overwrite restore that replaced all daily rows).
    ///
    /// The compact backup format keeps only `{date, app, seconds}`, so the
    /// original hour is unrecoverable; those seconds land at hour 0 so the 24h
    /// chart stays consistent with the daily/category totals.
pub(super)     fn rebuild_hourly_in(conn: &mut Connection) -> Result<(), String> {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM hourly_usage", [])
            .map_err(|e| e.to_string())?;
        Self::reconcile_hourly_in_tx(&tx)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Add only the seconds present in `daily_usage` but missing from
    /// `hourly_usage`, at hour 0. Non-destructive: live hour-of-day samples
    /// are preserved. Used after a merge import so existing accurate hours
    /// are not replaced by hour-0 placeholders.
pub(super)     fn reconcile_hourly_in_tx(tx: &rusqlite::Transaction<'_>) -> Result<(), String> {
        // One row per (date, app) from both tables; delta = daily - hourly.
        let hourly: HashMap<(String, String), i64> = {
            let mut stmt = tx
                .prepare("SELECT local_date, process_name, SUM(seconds) FROM hourly_usage GROUP BY local_date, process_name")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
                })
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            rows.into_iter().map(|(d, a, s)| ((d, a), s)).collect()
        };
        let mut stmt = tx
            .prepare("SELECT local_date, process_name, seconds FROM daily_usage WHERE seconds > 0")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        for (date, app, seconds) in rows {
            let already = hourly.get(&(date.clone(), app.clone())).copied().unwrap_or(0);
            let delta = seconds.checked_sub(already).ok_or("前台时长累加溢出")?;
            if delta <= 0 {
                continue;
            }
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT seconds FROM hourly_usage WHERE local_date=?1 AND local_hour=0 AND process_name=?2",
                    params![date, app],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(existing) = existing {
                let total = existing.checked_add(delta).ok_or("前台时长累加溢出")?;
                tx.execute(
                    "UPDATE hourly_usage SET seconds=?1 WHERE local_date=?2 AND local_hour=0 AND process_name=?3",
                    params![total, date, app],
                )
                .map_err(|e| e.to_string())?;
            } else {
                tx.execute(
                    "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds) VALUES(?1, 0, ?2, ?3)",
                    params![date, app, delta],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Access the user-category store (CRUD commands go through here).
    pub fn categories(&self) -> &Arc<crate::categories::CategoryStore> {
        &self.categories
    }

    /// Resolve an app to its category id: user override first (O(1) hash),
    /// then the builtin name rules. Never allocates on the builtin path.
    pub fn category_of(&self, app: &str) -> String {
        self.categories
            .category_of(app)
            .unwrap_or_else(|| categorize(app).as_str().to_string())
    }

    /// Add `secs` to the (date, app) bucket. Kept for tests that construct a
    /// store without a wall-clock epoch; production uses `add_at`.
    #[cfg(test)]
pub(super)     fn add(&self, app: &str, date: &str, secs: i64) -> Result<(), String> {
        if secs <= 0 {
            return Ok(());
        }
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO daily_usage(local_date, process_name, seconds, category)
             VALUES(?1,?2,?3,?4)
             ON CONFLICT(local_date, process_name) DO UPDATE SET
               seconds = seconds + excluded.seconds",
            params![date, app, secs, categorize(app).as_str()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Configure the precise-segment retention window and prune old rows once.
    /// `keep_days` includes today (1 keeps only today). Daily/hourly aggregates
    /// are never touched, so pruned dates remain visible at aggregate/hour
    /// granularity and are marked as lacking precise segments.
    pub fn configure_segments(&self, keep_days: u32) -> Result<u64, String> {
        if !(1..=36_500).contains(&keep_days) {
            return Err("前台区段保留天数必须在 1–36500 天之间".into());
        }
        self.segments_keep_days.store(keep_days, Ordering::Relaxed);
        self.segments_retention_enabled.store(true, Ordering::Relaxed);
        self.prune_segments_at(now_secs())
    }

    fn prune_segments_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        now_secs: i64,
    ) -> Result<u64, String> {
        let keep_days = self.segments_keep_days.load(Ordering::Relaxed).max(1);
        let today = Local
            .timestamp_opt(now_secs, 0)
            .single()
            .map(|t| t.date_naive())
            .unwrap_or_else(|| Local::now().date_naive());
        let cutoff = (today - chrono::Duration::days((keep_days - 1) as i64))
            .format("%Y-%m-%d")
            .to_string();
        let removed = tx
            .execute(
                "DELETE FROM foreground_segments WHERE local_date < ?1",
                params![cutoff],
            )
            .map_err(|e| e.to_string())?;
        Ok(removed as u64)
    }

    /// Prune precise segments older than the configured retention window.
    pub fn prune_segments_at(&self, now_secs: i64) -> Result<u64, String> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let removed = self.prune_segments_in_tx(&tx, now_secs)?;
        tx.commit().map_err(|e| e.to_string())?;
        *self.last_prune_date.lock() = date_of(now_secs);
        Ok(removed)
    }

    fn record_single_segment_in_tx(
        tx: &rusqlite::Transaction<'_>,
        app: &str,
        start_secs: i64,
        end_secs: i64,
    ) -> Result<(), String> {
        if end_secs <= start_secs {
            return Ok(());
        }
        let date = date_of(start_secs);
        if date.is_empty() || date_of(end_secs - 1) != date {
            return Ok(());
        }
        // Merge with an adjacent previous segment of the same app on this day.
        let prev_start: Option<i64> = tx
            .query_row(
                "SELECT start_secs FROM foreground_segments
                 WHERE local_date=?1 AND process_name=?2 AND end_secs=?3
                 ORDER BY start_secs DESC LIMIT 1",
                params![date, app, start_secs],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let mut merged_start = start_secs;
        let mut merged_end = end_secs;
        if let Some(prev) = prev_start {
            tx.execute(
                "DELETE FROM foreground_segments WHERE local_date=?1 AND process_name=?2 AND start_secs=?3",
                params![date, app, prev],
            )
            .map_err(|e| e.to_string())?;
            merged_start = prev;
        }
        // Merge with the immediately following segment of the same app.
        let next_end: Option<i64> = tx
            .query_row(
                "SELECT end_secs FROM foreground_segments
                 WHERE local_date=?1 AND process_name=?2 AND start_secs=?3",
                params![date, app, merged_end],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(next) = next_end {
            tx.execute(
                "DELETE FROM foreground_segments WHERE local_date=?1 AND process_name=?2 AND start_secs=?3",
                params![date, app, merged_end],
            )
            .map_err(|e| e.to_string())?;
            merged_end = next;
        }
        tx.execute(
            "INSERT OR REPLACE INTO foreground_segments(local_date, start_secs, end_secs, process_name)
             VALUES(?1,?2,?3,?4)",
            params![date, merged_start, merged_end, app],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Split at local hour/day boundaries then merge adjacent same-app chunks,
    /// keeping precise segments compact and inside one local date.
    fn record_segment_in_tx(
        tx: &rusqlite::Transaction<'_>,
        app: &str,
        start_secs: i64,
        end_secs: i64,
    ) -> Result<(), String> {
        for (chunk_start, secs) in split_session_segments(start_secs, end_secs) {
            Self::record_single_segment_in_tx(tx, app, chunk_start, chunk_start + secs)?;
        }
        Ok(())
    }

    /// Add one segment at a specific epoch: dual-write the daily(app) bucket
    /// and the hourly(category) bucket inside one transaction, and record the
    /// matching precise segment on new data.
    fn add_segment_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        app: &str,
        epoch: i64,
        secs: i64,
        category: &str,
    ) -> Result<(), String> {
        if secs <= 0 {
            return Ok(());
        }
        let date = date_of(epoch);
        let hour = Local
            .timestamp_opt(epoch, 0)
            .single()
            .map(|t| t.hour() as i64)
            .unwrap_or(0);
        let existing_daily: Option<i64> = tx
            .query_row(
                "SELECT seconds FROM daily_usage WHERE local_date=?1 AND process_name=?2",
                params![date, app],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(existing) = existing_daily {
            let total = existing.checked_add(secs).ok_or("前台时长累加溢出")?;
            tx.execute(
                "UPDATE daily_usage SET seconds=?1 WHERE local_date=?2 AND process_name=?3",
                params![total, date, app],
            )
            .map_err(|e| e.to_string())?;
        } else {
            tx.execute(
                "INSERT INTO daily_usage(local_date, process_name, seconds, category) VALUES(?1,?2,?3,?4)",
                params![date, app, secs, category],
            )
            .map_err(|e| e.to_string())?;
        }
        let existing_hourly: Option<i64> = tx
            .query_row(
                "SELECT seconds FROM hourly_usage WHERE local_date=?1 AND local_hour=?2 AND process_name=?3",
                params![date, hour, app],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(existing) = existing_hourly {
            let total = existing.checked_add(secs).ok_or("前台时长累加溢出")?;
            tx.execute(
                "UPDATE hourly_usage SET seconds=?1 WHERE local_date=?2 AND local_hour=?3 AND process_name=?4",
                params![total, date, hour, app],
            )
            .map_err(|e| e.to_string())?;
        } else {
            tx.execute(
                "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds) VALUES(?1,?2,?3,?4)",
                params![date, hour, app, secs],
            )
            .map_err(|e| e.to_string())?;
        }
        Self::record_segment_in_tx(tx, app, epoch, epoch.saturating_add(secs))?;
        Ok(())
    }

    /// Add seconds at a specific epoch. Production sessions use
    /// `add_segments_at` so all segments commit together; this single-segment
    /// form remains for targeted tests.
    #[cfg(test)]
pub(super)     fn add_at(&self, app: &str, epoch: i64, secs: i64) -> Result<(), String> {
        if secs <= 0 {
            return Ok(());
        }
        let category = self.category_of(app);
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        self.add_segment_in_tx(&tx, app, epoch, secs, category.as_str())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Commit every segment of a sealed session in one transaction. A partial
    /// failure must not leave earlier segments committed while `open` stays at
    /// the original start: the next tick would replay and double-count them.
pub(super)     fn add_segments_at(&self, app: &str, segments: &[(i64, i64)]) -> Result<(), String> {
        if segments.iter().all(|(_, secs)| *secs <= 0) {
            return Ok(());
        }
        let category = self.category_of(app);
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for (epoch, secs) in segments {
            if *secs <= 0 {
                continue;
            }
            self.add_segment_in_tx(&tx, app, *epoch, *secs, category.as_str())?;
        }
        // Prune at most once per local day while retention is configured.
        if self.segments_retention_enabled.load(Ordering::Relaxed) {
            let now = now_secs();
            let today = date_of(now);
            let mut last = self.last_prune_date.lock();
            if *last != today {
                self.prune_segments_in_tx(&tx, now)?;
                *last = today;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Per-hour, per-category seconds for one date. Returns exactly 24 slots
    /// (0..23) so charts are stable. Categories are resolved from the CURRENT
    /// app->category mapping, so this view reclassifies history exactly like
    /// `report_by_category` and `report_by_date`.
    pub fn report_by_hour(&self, date: &str) -> Result<Vec<HourBucket>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT local_hour, process_name, SUM(seconds) FROM hourly_usage
                 WHERE local_date = ?1
                 GROUP BY local_hour, process_name",
            )
            .map_err(|e| e.to_string())?;
        let raw = stmt
            .query_map(params![date], |r| {
                Ok((r.get::<_, i64>(0)? as usize, r.get::<_, String>(1)?, r.get::<_, i64>(2)? as u64))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);
        let mut by_hour: [HashMap<String, u64>; 24] = std::array::from_fn(|_| HashMap::new());
        for (hour, app, seconds) in raw {
            if hour < 24 {
                let cat = self.category_of(&app);
                *by_hour[hour].entry(cat).or_default() += seconds;
            }
        }
        let buckets: Vec<HourBucket> = by_hour
            .into_iter()
            .enumerate()
            .map(|(hour, cats)| {
                let mut categories: Vec<CategoryRow> = cats
                    .into_iter()
                    .map(|(category, seconds)| CategoryRow { category, seconds })
                    .collect();
                categories.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(a.category.cmp(&b.category)));
                HourBucket { hour, categories }
            })
            .collect();
        Ok(buckets)
    }

    /// Aggregate foreground seconds per app over `[start, end]` (inclusive dates).
    pub fn report(&self, start: &str, end: &str) -> Result<Vec<UsageRow>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT process_name, SUM(seconds) FROM daily_usage
                 WHERE local_date BETWEEN ?1 AND ?2
                 GROUP BY process_name ORDER BY SUM(seconds) DESC, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![start, end], |r| {
                Ok(UsageRow {
                    app: r.get(0)?,
                    seconds: r.get::<_, i64>(1)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Aggregate foreground seconds per category over `[start, end]`.
    /// Regroups by the CURRENT app->category mapping so a category change
    /// reclassifies historical data immediately (Hindsight-style), without
    /// rewriting any stored rows. Cost is O(distinct apps in range).
    pub fn report_by_category(&self, start: &str, end: &str) -> Result<Vec<CategoryRow>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT process_name, SUM(seconds) FROM daily_usage
                 WHERE local_date BETWEEN ?1 AND ?2
                 GROUP BY process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![start, end], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);
        let mut totals: HashMap<String, u64> = HashMap::new();
        for (app, secs) in rows {
            *totals.entry(self.category_of(&app)).or_default() += secs;
        }
        let mut out: Vec<CategoryRow> = totals
            .into_iter()
            .map(|(category, seconds)| CategoryRow { category, seconds })
            .collect();
        out.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(a.category.cmp(&b.category)));
        Ok(out)
    }
    /// Per-day, per-category seconds over `[start, end]`, one entry per day
    /// that has data. Feeds the weekly/monthly stacked bars. Regroups by the
    /// current app->category mapping so category changes reclassify history.
    pub fn report_by_date(&self, start: &str, end: &str) -> Result<Vec<DayUsage>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT local_date, process_name, SUM(seconds) FROM daily_usage
                 WHERE local_date BETWEEN ?1 AND ?2
                 GROUP BY local_date, process_name ORDER BY local_date",
            )
            .map_err(|e| e.to_string())?;
        let raw = stmt
            .query_map(params![start, end], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? as u64))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);
        let mut by_date: HashMap<String, HashMap<String, u64>> = HashMap::new();
        for (date, app, seconds) in raw {
            let cat = self.category_of(&app);
            *by_date.entry(date).or_default().entry(cat).or_default() += seconds;
        }
        let mut days: Vec<DayUsage> = by_date
            .into_iter()
            .map(|(date, cats)| {
                let mut categories: Vec<CategoryRow> = cats
                    .into_iter()
                    .map(|(category, seconds)| CategoryRow { category, seconds })
                    .collect();
                categories.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(a.category.cmp(&b.category)));
                DayUsage { date, categories }
            })
            .collect();
        days.sort_by(|a, b| a.date.cmp(&b.date));
        Ok(days)
    }
    /// Distinct process basenames ever observed in the foreground store,
    /// ordered case-insensitively for the privacy ignore-list picker.
    pub fn observed_apps(&self) -> Result<Vec<String>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT process_name FROM daily_usage
                 WHERE process_name <> '' AND process_name <> 'unknown'
                 ORDER BY process_name COLLATE NOCASE, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let rows = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        // Windows process labels can vary in case across recordings; keep one
        // deterministic entry per case-insensitive basename for the picker.
        let mut apps: Vec<String> = Vec::new();
        for app in rows {
            let duplicate = apps.iter().any(|existing| {
                if existing.is_ascii() && app.is_ascii() {
                    existing.eq_ignore_ascii_case(&app)
                } else {
                    existing.to_lowercase() == app.to_lowercase()
                }
            });
            if !duplicate {
                apps.push(app);
            }
        }
        Ok(apps)
    }

    /// Full snapshot for backup — already one row per (date, app).
    pub fn snapshot(&self) -> Result<Vec<UsageBackupRow>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT local_date, process_name, seconds FROM daily_usage
                 ORDER BY local_date, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UsageBackupRow {
                    date: r.get(0)?,
                    app: r.get(1)?,
                    seconds: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Hour-of-day buckets for the complete local archive. Every stored row is
    /// exported so a restore reproduces the 24h chart, not a flattened hour-0
    /// approximation.
    pub fn snapshot_hourly(&self) -> Result<Vec<HourlyBackupRow>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT local_date, local_hour, process_name, seconds FROM hourly_usage
                 ORDER BY local_date, local_hour, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let hour: i64 = r.get(1)?;
                Ok(HourlyBackupRow {
                    date: r.get(0)?,
                    hour: u8::try_from(hour).map_err(|_| {
                        rusqlite::Error::InvalidColumnType(
                            1,
                            "local_hour".into(),
                            rusqlite::types::Type::Integer,
                        )
                    })?,
                    app: r.get(2)?,
                    seconds: r.get::<_, i64>(3)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn validate_hourly_rows(rows: &[HourlyBackupRow]) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            flowdesk_common::date::parse_canonical_date(&row.date)
                .ok_or_else(|| "前台小时记录日期无效".to_string())?;
            let app = row.app.trim();
            if row.hour > 23 || app.is_empty() || row.app.len() > 512 || row.seconds > i64::MAX as u64 {
                return Err("前台小时记录无效".into());
            }
            if !seen.insert((row.date.as_str(), row.hour, row.app.as_str())) {
                return Err("前台小时记录存在重复日期、小时和应用".into());
            }
        }
        Ok(())
    }

    /// Replace every hour bucket with the archive rows in one transaction.
    pub fn replace_hourly(&self, rows: &[HourlyBackupRow]) -> Result<(), String> {
        Self::validate_hourly_rows(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut dates: Vec<&str> = rows.iter().map(|row| row.date.as_str()).collect();
        dates.sort_unstable();
        dates.dedup();
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        // Mirror daily foreground overwrite semantics: only the dates present
        // in the restored hourly rows are replaced, other days stay intact.
        for date in &dates {
            tx.execute(
                "DELETE FROM hourly_usage WHERE local_date=?1",
                params![date],
            )
            .map_err(|e| e.to_string())?;
            // Hourly restore cannot reconstruct precise segments for these
            // dates; clear stale segments so the timeline falls back to the
            // explicitly aggregate/hour-only view instead of mixing old data.
            tx.execute(
                "DELETE FROM foreground_segments WHERE local_date=?1",
                params![date],
            )
            .map_err(|e| e.to_string())?;
        }
        for row in rows {
            tx.execute(
                "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds)
                 VALUES(?1,?2,?3,?4)",
                params![row.date, row.hour as i64, row.app, row.seconds as i64],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Merge one app identity into another (software rename / installer
    /// variant). Rewrites historical daily and hourly buckets in one
    /// transaction, preserving per-day and per-hour totals. The source rows
    /// disappear so the old name no longer shows up in the assign lists.
    pub fn merge_app_time(&self, from: &str, to: &str) -> Result<(), String> {
        let (from, to) = crate::categories::validate_merge_names(from, to)?;
        let from_norm = from.to_ascii_lowercase();
        let to_norm = to.to_ascii_lowercase();
        // Usage rows may contain several spellings of the same exe (different
        // case from older builds). Fold every variant into the target's exact
        // spelling, otherwise SQLite would keep "New Tool.exe" and
        // "new tool.exe" as two separate report rows after the merge.
        //
        // Reading and rewriting under one connection lock and one transaction:
        // a sealed session landing between the read and the delete would
        // otherwise be lost, and daily/hourly rows plus the app_category
        // mapping must move together or not at all.
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let daily_rows: Vec<(String, i64)> = {
            let mut stmt = tx
                .prepare("SELECT local_date, SUM(seconds) FROM daily_usage WHERE process_name=?1 COLLATE NOCASE OR process_name=?2 COLLATE NOCASE GROUP BY local_date")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![from, to], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            rows
        };
        let hourly_rows: Vec<(String, i64, i64)> = {
            let mut stmt = tx
                .prepare("SELECT local_date, local_hour, SUM(seconds) FROM hourly_usage WHERE process_name=?1 COLLATE NOCASE OR process_name=?2 COLLATE NOCASE GROUP BY local_date, local_hour")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            rows
        };
        let moved_category = crate::categories::CategoryStore::merge_app_in_tx(
            &tx, &from_norm, &to_norm,
        )?;
        let category = moved_category
            .clone()
            .or_else(|| self.categories.category_of(&to))
            .unwrap_or_else(|| categorize(&to).as_str().to_string());
        // Remove every variant first, then reinsert the summed buckets under
        // one canonical name. Inserting before the delete would erase rows
        // whose old spelling happened to match the target case-insensitively.
        tx.execute(
            "DELETE FROM daily_usage WHERE process_name=?1 COLLATE NOCASE OR process_name=?2 COLLATE NOCASE",
            params![from, to],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM hourly_usage WHERE process_name=?1 COLLATE NOCASE OR process_name=?2 COLLATE NOCASE",
            params![from, to],
        )
        .map_err(|e| e.to_string())?;
        let segment_rows: Vec<(i64, i64)> = {
            let mut stmt = tx
                .prepare("SELECT start_secs, end_secs FROM foreground_segments WHERE process_name=?1 COLLATE NOCASE OR process_name=?2 COLLATE NOCASE ORDER BY start_secs")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![from, to], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            rows
        };
        tx.execute(
            "DELETE FROM foreground_segments WHERE process_name=?1 COLLATE NOCASE OR process_name=?2 COLLATE NOCASE",
            params![from, to],
        )
        .map_err(|e| e.to_string())?;
        for (date, seconds) in daily_rows {
            tx.execute(
                "INSERT INTO daily_usage(local_date, process_name, seconds, category)
                 VALUES(?1,?2,?3,?4)",
                params![date, to, seconds, category],
            )
            .map_err(|e| e.to_string())?;
        }
        for (date, hour, seconds) in hourly_rows {
            tx.execute(
                "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds)
                 VALUES(?1,?2,?3,?4)",
                params![date, hour, to, seconds],
            )
            .map_err(|e| e.to_string())?;
        }
        for (start, end) in segment_rows {
            Self::record_segment_in_tx(&tx, &to, start, end)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        self.categories.apply_merged_index(
            &from_norm,
            &to_norm,
            moved_category.as_deref(),
        );
        Ok(())
    }

    pub fn validate_backup_rows(
        rows: &[UsageBackupRow],
        mode: crate::database::ImportMode,
    ) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            flowdesk_common::date::parse_canonical_date(&row.date)
                .ok_or_else(|| "前台时长记录日期无效".to_string())?;
            let app = row.app.trim();
            if app.is_empty() || row.app.len() > 512 || row.seconds > i64::MAX as u64 {
                return Err("前台时长记录无效".into());
            }
            if mode == crate::database::ImportMode::Overwrite
                && !seen.insert((row.date.as_str(), row.app.as_str()))
            {
                return Err("前台时长记录存在重复日期和应用".into());
            }
        }
        Ok(())
    }

    /// Merge import: add backup seconds into existing buckets (for `mode=merge`).
    /// Daily totals and hourly reconciliation commit in one transaction so a
    /// failed hourly update rolls the daily increments back with it.
    pub fn merge_import(&self, rows: &[UsageBackupRow]) -> Result<(), String> {
        Self::validate_backup_rows(rows, crate::database::ImportMode::Merge)?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for row in rows {
            let secs = row.seconds as i64;
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT seconds FROM daily_usage WHERE local_date=?1 AND process_name=?2",
                    params![row.date, row.app],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(existing) = existing {
                let total = existing.checked_add(secs).ok_or("前台时长累加溢出")?;
                tx.execute(
                    "UPDATE daily_usage SET seconds=?1 WHERE local_date=?2 AND process_name=?3",
                    params![total, row.date, row.app],
                )
                .map_err(|e| e.to_string())?;
            } else {
                tx.execute(
                    "INSERT INTO daily_usage(local_date, process_name, seconds, category) VALUES(?1,?2,?3,?4)",
                    params![row.date, row.app, secs, categorize(&row.app).as_str()],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        // Preserve accurate live hours; add only the imported delta at hour 0.
        Self::reconcile_hourly_in_tx(&tx)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Idempotent restore scoped to the dates present in the backup. Rows on
    /// other dates keep both their daily totals and their accurate hourly
    /// samples. The affected dates' daily and hourly rows are replaced in the
    /// same transaction so a failed hourly rebuild cannot leave a half state.
    pub fn replace_import(&self, rows: &[UsageBackupRow]) -> Result<(), String> {
        Self::validate_backup_rows(rows, crate::database::ImportMode::Overwrite)?;
        let dates: std::collections::HashSet<&str> =
            rows.iter().map(|row| row.date.as_str()).collect();
        if dates.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for date in &dates {
            tx.execute("DELETE FROM daily_usage WHERE local_date = ?1", [date])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM hourly_usage WHERE local_date = ?1", [date])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM foreground_segments WHERE local_date = ?1", [date])
                .map_err(|e| e.to_string())?;
        }
        for row in rows {
            tx.execute(
                "INSERT INTO daily_usage(local_date, process_name, seconds, category)
                 VALUES(?1,?2,?3,?4)",
                params![row.date, row.app, row.seconds as i64, categorize(&row.app).as_str()],
            )
            .map_err(|e| e.to_string())?;
        }
        // The compact backup has no hour-of-day information, so restored
        // dates land at hour 0. Other dates keep their live hourly samples.
        for date in &dates {
            tx.execute(
                "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds)
                 SELECT local_date, 0, process_name, seconds FROM daily_usage
                 WHERE local_date = ?1 AND seconds > 0",
                [date],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Hourly rows for one local date, used by the day timeline's aggregate
    /// fallback and report aggregation.
    pub fn hourly_for_day(&self, date: &str) -> Result<Vec<HourlyBackupRow>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT local_date, local_hour, process_name, seconds FROM hourly_usage
                 WHERE local_date=?1 ORDER BY local_hour, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![date], |r| {
                let hour: i64 = r.get(1)?;
                Ok(HourlyBackupRow {
                    date: r.get(0)?,
                    hour: u8::try_from(hour).map_err(|_| {
                        rusqlite::Error::InvalidColumnType(
                            1,
                            "local_hour".into(),
                            rusqlite::types::Type::Integer,
                        )
                    })?,
                    app: r.get(2)?,
                    seconds: r.get::<_, i64>(3)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Precise foreground segments for one local date, ordered by start.
    pub fn segments_for_day(&self, date: &str) -> Result<Vec<ForegroundSegment>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT start_secs, end_secs, process_name FROM foreground_segments
                 WHERE local_date=?1 ORDER BY start_secs, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![date], |r| {
                Ok(ForegroundSegment {
                    start_secs: r.get(0)?,
                    end_secs: r.get(1)?,
                    app: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Every stored precise segment for complete archives.
    pub fn snapshot_segments(&self) -> Result<Vec<SegmentBackupRow>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT local_date, start_secs, end_secs, process_name FROM foreground_segments
                 ORDER BY local_date, start_secs, process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SegmentBackupRow {
                    date: r.get(0)?,
                    start_secs: r.get(1)?,
                    end_secs: r.get(2)?,
                    app: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn validate_segments(rows: &[SegmentBackupRow]) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            flowdesk_common::date::parse_canonical_date(&row.date)
                .ok_or_else(|| "前台区段日期无效".to_string())?;
            let app = row.app.trim();
            if app.is_empty() || row.app.len() > 512 {
                return Err("前台区段应用无效".into());
            }
            if row.start_secs < 0
                || row.end_secs <= row.start_secs
                || row.end_secs.saturating_sub(row.start_secs) > 172_800
            {
                return Err("前台区段时间范围无效".into());
            }
            if date_of(row.start_secs) != row.date || date_of(row.end_secs - 1) != row.date {
                return Err("前台区段必须位于同一天内".into());
            }
            if !seen.insert((row.date.as_str(), row.start_secs, row.app.as_str())) {
                return Err("前台区段存在重复记录".into());
            }
        }
        let mut ordered: Vec<&SegmentBackupRow> = rows.iter().collect();
        ordered.sort_by(|a, b| {
            (a.date.as_str(), a.app.as_str(), a.start_secs).cmp(&(
                b.date.as_str(),
                b.app.as_str(),
                b.start_secs,
            ))
        });
        let mut previous: Option<(&str, &str, i64)> = None;
        for row in ordered {
            if let Some((date, app, end)) = previous {
                if date == row.date && app == row.app.as_str() && row.start_secs < end {
                    return Err("前台区段存在重叠记录".into());
                }
            }
            previous = Some((row.date.as_str(), row.app.as_str(), row.end_secs));
        }
        Ok(())
    }

    /// Replace precise segments for the dates present in `rows` (archive
    /// restore). Other dates stay untouched. Adjacent rows merge through the
    /// same path as live writes.
    pub fn replace_segments(&self, rows: &[SegmentBackupRow]) -> Result<(), String> {
        Self::validate_segments(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut dates: Vec<&str> = rows.iter().map(|row| row.date.as_str()).collect();
        dates.sort_unstable();
        dates.dedup();
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for date in &dates {
            tx.execute(
                "DELETE FROM foreground_segments WHERE local_date=?1",
                params![date],
            )
            .map_err(|e| e.to_string())?;
        }
        for row in rows {
            Self::record_segment_in_tx(&tx, &row.app, row.start_secs, row.end_secs)?;
        }
        tx.commit().map_err(|e| e.to_string())
    }
}
