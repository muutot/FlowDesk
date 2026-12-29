//! Local minute-level activity journal. Never stores typed text or window titles.
use crate::data::EventKind;
use chrono::{Local, NaiveDate, TimeZone, Timelike};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{ser::SerializeSeq, Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bucket {
    pub minute: i64,
    pub date: String,
    pub app: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_mask: u64,
}
impl Bucket {
    fn merge(&mut self, other: &Self) {
        self.keys += other.keys;
        self.clicks += other.clicks;
        self.scrolls += other.scrolls;
        self.active_mask |= other.active_mask;
    }
}
#[derive(Default)]
pub struct ActivityBuffer {
    pub pending: BTreeMap<(i64, Arc<str>), Bucket>,
}
impl ActivityBuffer {
    /// Record an event into the minute bucket. `epoch_secs` is the event's
    /// whole unix second (computed once on the hot path); the local date is
    /// derived lazily only when a new `(minute, app)` bucket is created.
    pub fn record_at(&mut self, epoch_secs: i64, kind: EventKind, app: &Arc<str>) {
        let minute = epoch_secs.div_euclid(60) * 60;
        let second = epoch_secs.rem_euclid(60) as u32;
        let row = self
            .pending
            .entry((minute, Arc::clone(app)))
            .or_insert_with(|| Bucket {
                minute,
                date: Local
                    .timestamp_opt(epoch_secs, 0)
                    .single()
                    .map(|t| t.format("%Y-%m-%d").to_string())
                    .unwrap_or_default(),
                app: app.to_string(),
                ..Bucket::default()
            });
        match kind {
            EventKind::Keyboard => row.keys += 1,
            EventKind::MouseClick => row.clicks += 1,
            EventKind::Other => row.scrolls += 1,
        }
        row.active_mask |= 1_u64 << second;
    }
}
pub struct ActivityStore {
    conn: Connection,
    /// Decoded per-local-date summaries of archived UTC days. Keyed by UTC day
    /// with a header/payload-size fingerprint; store mutations invalidate the
    /// affected days explicitly.
    archive_cache: std::sync::Mutex<HashMap<i64, CachedArchiveDay>>,
    #[cfg(any(test, feature = "test-support"))]
    archive_decode_count: std::sync::atomic::AtomicU64,
    #[cfg(any(test, feature = "test-support"))]
    persisted_base_calls: std::sync::atomic::AtomicU64,
}

struct CachedArchiveDay {
    fingerprint: u64,
    fragments: Vec<(String, Arc<ActivitySummary>)>,
}
pub struct ActivitySnapshot<'a> {
    store: &'a ActivityStore,
    pending: &'a BTreeMap<(i64, Arc<str>), Bucket>,
}
impl Serialize for ActivitySnapshot<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(None)?;
        self.store
            .visit_range("0001-01-01", "9999-12-31", self.pending, |row| {
                sequence.serialize_element(&row).map_err(|e| e.to_string())
            })
            .map_err(serde::ser::Error::custom)?;
        sequence.end()
    }
}
/// Add a bucket to an existing row (or insert it) inside the caller's
/// transaction. Counters are checked against `i64::MAX` before writing so
/// SQLite never promotes an overflowing integer expression to REAL.
fn add_bucket_in_tx(
    tx: &rusqlite::Transaction<'_>,
    b: &Bucket,
    replace_date: bool,
) -> Result<(), String> {
    let add_keys = i64::try_from(b.keys).map_err(|_| "按键计数过大")?;
    let add_clicks = i64::try_from(b.clicks).map_err(|_| "点击计数过大")?;
    let add_scrolls = i64::try_from(b.scrolls).map_err(|_| "滚动计数过大")?;
    let mask = i64::try_from(b.active_mask).map_err(|_| "活动秒位图无效")?;
    let existing: Option<(i64, i64, i64)> = tx
        .query_row(
            "SELECT keys, clicks, scrolls FROM minute_activity WHERE minute=?1 AND app=?2",
            params![b.minute, b.app],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match existing {
        Some((keys, clicks, scrolls)) => {
            let keys = keys.checked_add(add_keys).ok_or("按键计数溢出")?;
            let clicks = clicks.checked_add(add_clicks).ok_or("点击计数溢出")?;
            let scrolls = scrolls.checked_add(add_scrolls).ok_or("滚动计数溢出")?;
            if replace_date {
                tx.execute(
                    "UPDATE minute_activity SET date=?1, keys=?2, clicks=?3, scrolls=?4, active_mask=active_mask | ?5 WHERE minute=?6 AND app=?7",
                    params![b.date, keys, clicks, scrolls, mask, b.minute, b.app],
                )
                .map_err(|e| e.to_string())?;
            } else {
                tx.execute(
                    "UPDATE minute_activity SET keys=?1, clicks=?2, scrolls=?3, active_mask=active_mask | ?4 WHERE minute=?5 AND app=?6",
                    params![keys, clicks, scrolls, mask, b.minute, b.app],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        None => {
            tx.execute(
                "INSERT INTO minute_activity VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![b.minute, b.date, b.app, add_keys, add_clicks, add_scrolls, mask],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

impl ActivityStore {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        crate::storage::verify_writable(&conn, &path.display().to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS minute_activity (
                minute INTEGER NOT NULL, date TEXT NOT NULL, app TEXT NOT NULL,
                keys INTEGER NOT NULL, clicks INTEGER NOT NULL, scrolls INTEGER NOT NULL,
                active_mask INTEGER NOT NULL, PRIMARY KEY(minute, app));
            CREATE INDEX IF NOT EXISTS activity_date ON minute_activity(date);",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            conn,
            archive_cache: std::sync::Mutex::new(HashMap::new()),
            #[cfg(any(test, feature = "test-support"))]
            archive_decode_count: std::sync::atomic::AtomicU64::new(0),
            #[cfg(any(test, feature = "test-support"))]
            persisted_base_calls: std::sync::atomic::AtomicU64::new(0),
        })
    }
    /// Commit the entire pending delta atomically. Caller only clears it on success.
    pub fn flush(&mut self, rows: &BTreeMap<(i64, Arc<str>), Bucket>) -> Result<(), String> {
        let days: BTreeSet<i64> = rows
            .values()
            .map(|row| crate::activity_archive::utc_day(row.minute))
            .collect();
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        crate::activity_archive::rehydrate_days(&tx, days.iter().copied())?;
        for b in rows.values() {
            add_bucket_in_tx(&tx, b, false)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.invalidate_archive_days(days);
        Ok(())
    }
    pub fn archive_one_day(
        &mut self,
        cutoff_utc_day: i64,
    ) -> Result<Option<crate::activity_archive::ArchiveOutcome>, String> {
        let outcome = crate::activity_archive::archive_one_day(&mut self.conn, cutoff_utc_day)?;
        if let Some(outcome) = &outcome {
            self.invalidate_archive_days([outcome.utc_day]);
        }
        Ok(outcome)
    }
    pub fn range(&self, start: &str, end: &str) -> Result<Vec<Bucket>, String> {
        let mut rows = Vec::new();
        self.visit_range(start, end, &BTreeMap::new(), |row| {
            rows.push(row);
            Ok(())
        })?;
        Ok(rows)
    }
    /// Drop decoded archive-day summaries retained for report caching. Called
    /// when all UI windows close so idle tray memory stays bounded.
    pub fn clear_archive_cache(&self) {
        self.archive_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
    fn invalidate_archive_days(&self, days: impl IntoIterator<Item = i64>) {
        let mut cache = self
            .archive_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for day in days {
            cache.remove(&day);
        }
    }
    fn archive_fragments(
        &self,
        header: &crate::activity_archive::ArchiveHeader,
    ) -> Result<Vec<(String, Arc<ActivitySummary>)>, String> {
        let fingerprint = archive_fingerprint(header);
        {
            let cache = self
                .archive_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(entry) = cache.get(&header.utc_day) {
                if entry.fingerprint == fingerprint {
                    return Ok(entry.fragments.clone());
                }
            }
        }
        let rows = crate::activity_archive::decode_archive_day(&self.conn, header)?;
        #[cfg(any(test, feature = "test-support"))]
        self.archive_decode_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let fragments = build_archive_fragments(rows);
        let mut cache = self
            .archive_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.insert(
            header.utc_day,
            CachedArchiveDay {
                fingerprint,
                fragments: fragments.clone(),
            },
        );
        Ok(fragments)
    }
    /// Build the persisted portion of a report exactly once per data revision.
    /// Archived UTC days contribute cached per-local-date rollups, so a live
    /// event or an unrelated save never decompresses history again. The raw
    /// cursor is merged in minute order with those rollups and at most keeps
    /// the latest minute open for the live overlay.
    pub fn persisted_base(
        &self,
        start: &str,
        end: &str,
    ) -> Result<ActivityBase, String> {
        #[cfg(any(test, feature = "test-support"))]
        self.persisted_base_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let has_archive = crate::activity_archive::table_exists(&self.conn)?;
        let (archived_earliest, headers) = if has_archive {
            crate::activity_archive::validate_archive_headers(&self.conn)?
        } else {
            (None, Vec::new())
        };
        let raw_earliest: Option<String> = self
            .conn
            .query_row("SELECT MIN(date) FROM minute_activity", [], |row| {
                row.get(0)
            })
            .map_err(|e| e.to_string())?;
        let coverage = match (raw_earliest, archived_earliest) {
            (Some(raw), Some(archived)) => Some(raw.min(archived)),
            (raw, archived) => raw.or(archived),
        };
        let mut fragments: Vec<Arc<ActivitySummary>> = Vec::new();
        for header in headers
            .iter()
            .filter(|header| header.min_date.as_str() <= end && header.max_date.as_str() >= start)
        {
            for (date, summary) in self.archive_fragments(header)? {
                if date.as_str() >= start && date.as_str() <= end {
                    fragments.push(summary);
                }
            }
        }
        fragments.sort_by_key(|summary| summary.first_minute);
        let summary = match self.summarize_persisted(start, end, &fragments)? {
            Some(summary) => summary,
            None => {
                // Raw and archived rows interleaved by minute (possible after
                // an interrupted migration). Keep the strict streaming merge
                // for exact ordering and duplicate detection.
                let mut summary = ActivitySummary::new();
                crate::activity_archive::visit_range(&self.conn, start, end, |row| {
                    summary.push(row);
                    Ok(())
                })?;
                summary
            }
        };
        Ok(ActivityBase { summary, coverage })
    }
    fn summarize_persisted(
        &self,
        start: &str,
        end: &str,
        fragments: &[Arc<ActivitySummary>],
    ) -> Result<Option<ActivitySummary>, String> {
        let mut raw_query = self
            .conn
            .prepare(
                "SELECT minute,date,app,keys,clicks,scrolls,active_mask
                 FROM minute_activity WHERE date BETWEEN ?1 AND ?2 ORDER BY minute,app",
            )
            .map_err(|e| e.to_string())?;
        let mut raw = raw_query
            .query_map(params![start, end], crate::activity_archive::read_bucket)
            .map_err(|e| e.to_string())?;
        let mut next_raw = raw.next().transpose().map_err(|e| e.to_string())?;
        let mut summary = ActivitySummary::new();
        let mut index = 0usize;
        loop {
            while let Some(fragment) = fragments.get(index) {
                let first = fragment
                    .first_minute
                    .expect("closed archive fragment has a first minute");
                let last = fragment
                    .last_minute
                    .expect("closed archive fragment has a last minute");
                if let Some(row) = &next_raw {
                    if row.minute < first {
                        break;
                    }
                    if row.minute <= last {
                        return Ok(None);
                    }
                }
                if summary
                    .last_seen_minute()
                    .is_some_and(|seen| first <= seen)
                {
                    return Ok(None);
                }
                summary.close_minute();
                summary.merge_closed_from(fragment);
                index += 1;
            }
            let Some(row) = next_raw.take() else { break };
            summary.push(row);
            next_raw = raw.next().transpose().map_err(|e| e.to_string())?;
        }
        Ok(Some(summary))
    }
    fn append_pending(
        &self,
        base: &ActivityBase,
        start: &str,
        end: &str,
        pending: &[Bucket],
    ) -> Result<ActivityReport, String> {
        let filtered: Vec<&Bucket> = pending
            .iter()
            .filter(|bucket| bucket.date.as_str() >= start && bucket.date.as_str() <= end)
            .collect();
        let appendable = match (base.summary.last_seen_minute(), filtered.first()) {
            (_, None) | (None, _) => true,
            (Some(last), Some(first)) => {
                first.minute > last
                    || (first.minute == last && base.summary.has_open_minute())
            }
        };
        if appendable {
            let mut summary = base.summary.clone();
            for bucket in &filtered {
                summary.push_ref(bucket);
            }
            let coverage = base
                .coverage
                .clone()
                .or_else(|| filtered.iter().map(|bucket| bucket.date.clone()).min());
            return Ok(summary.finish(coverage));
        }
        let coverage = base
            .coverage
            .clone()
            .or_else(|| filtered.iter().map(|bucket| bucket.date.clone()).min());
        let mut summary = ActivitySummary::new();
        let mut index = 0usize;
        crate::activity_archive::visit_range(&self.conn, start, end, |mut row| {
            while let Some(bucket) = filtered.get(index) {
                if (bucket.minute, bucket.app.as_str()) < (row.minute, row.app.as_str()) {
                    summary.push_ref(bucket);
                    index += 1;
                } else {
                    break;
                }
            }
            if let Some(bucket) = filtered.get(index) {
                if (bucket.minute, bucket.app.as_str()) == (row.minute, row.app.as_str()) {
                    row.merge(bucket);
                    index += 1;
                }
            }
            summary.push(row);
            Ok(())
        })?;
        for bucket in &filtered[index..] {
            summary.push_ref(bucket);
        }
        Ok(summary.finish(coverage))
    }
    /// Use a previously built persisted rollup and overlay only live rows.
    pub fn report_with_base(
        &self,
        base: &ActivityBase,
        start: &str,
        end: &str,
        pending: &[Bucket],
    ) -> Result<ActivityReport, String> {
        self.append_pending(base, start, end, pending)
    }
    /// Merge the small live delta while stepping the ordered database cursor.
    /// Reports never materialize or re-key the full minute history.
    pub fn report(
        &self,
        start: &str,
        end: &str,
        pending: &BTreeMap<(i64, Arc<str>), Bucket>,
    ) -> Result<ActivityReport, String> {
        let base = self.persisted_base(start, end)?;
        let rows: Vec<Bucket> = pending
            .values()
            .filter(|bucket| bucket.date.as_str() >= start && bucket.date.as_str() <= end)
            .cloned()
            .collect();
        self.report_with_base(&base, start, end, &rows)
    }
    fn visit_range(
        &self,
        start: &str,
        end: &str,
        pending: &BTreeMap<(i64, Arc<str>), Bucket>,
        mut visit: impl FnMut(Bucket) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut live = pending
            .iter()
            .filter(|(_, b)| b.date.as_str() >= start && b.date.as_str() <= end)
            .peekable();
        crate::activity_archive::visit_range(&self.conn, start, end, |mut row| {
            while live.peek().is_some_and(|((minute, app), _)| {
                (*minute, app.as_ref()) < (row.minute, row.app.as_str())
            }) {
                visit(live.next().unwrap().1.clone())?;
            }
            if live.peek().is_some_and(|((minute, app), _)| {
                (*minute, app.as_ref()) == (row.minute, row.app.as_str())
            }) {
                row.merge(live.next().unwrap().1);
            }
            visit(row)
        })?;
        for (_, row) in live {
            visit(row.clone())?;
        }
        Ok(())
    }
    /// Database plus in-memory deltas, for backup even when saving is blocked.
    pub fn snapshot_rows<'a>(
        &'a self,
        pending: &'a BTreeMap<(i64, Arc<str>), Bucket>,
    ) -> ActivitySnapshot<'a> {
        ActivitySnapshot {
            store: self,
            pending,
        }
    }
    pub fn snapshot(
        &self,
        pending: &BTreeMap<(i64, Arc<str>), Bucket>,
    ) -> Result<Vec<Bucket>, String> {
        let mut rows = Vec::new();
        self.visit_range("0001-01-01", "9999-12-31", pending, |row| {
            rows.push(row);
            Ok(())
        })?;
        Ok(rows)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn block_writes_for_test(&self) {
        self.conn.execute_batch("PRAGMA query_only=ON").unwrap();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn unblock_writes_for_test(&self) {
        self.conn.execute_batch("PRAGMA query_only=OFF").unwrap();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn archive_decode_count_for_test(&self) -> u64 {
        self.archive_decode_count
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn archive_cache_len_for_test(&self) -> usize {
        self.archive_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn persisted_base_calls_for_test(&self) -> u64 {
        self.persisted_base_calls
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Overwrite import: replace every minute row belonging to the affected
    /// local dates with the backup rows. Existing rows on those dates are
    /// deleted first (rehydrating any intersecting archived UTC days) so a
    /// date-level restore does not leave stale apps behind; dates outside the
    /// set are untouched and repeating the import is idempotent.
    pub fn replace_import_dates(
        &mut self,
        rows: &[Bucket],
        affected_dates: &BTreeSet<String>,
    ) -> Result<(), String> {
        for b in rows {
            i64::try_from(b.keys).map_err(|_| "按键计数过大")?;
            i64::try_from(b.clicks).map_err(|_| "点击计数过大")?;
            i64::try_from(b.scrolls).map_err(|_| "滚动计数过大")?;
            i64::try_from(b.active_mask).map_err(|_| "活动秒位图无效")?;
        }
        let mut days: BTreeSet<i64> = rows
            .iter()
            .map(|row| crate::activity_archive::utc_day(row.minute))
            .collect();
        if crate::activity_archive::table_exists(&self.conn)? {
            let (_, headers) = crate::activity_archive::validate_archive_headers(&self.conn)?;
            for header in headers {
                if affected_dates.iter().any(|date| {
                    date.as_str() >= header.min_date.as_str()
                        && date.as_str() <= header.max_date.as_str()
                }) {
                    days.insert(header.utc_day);
                }
            }
        }
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        crate::activity_archive::rehydrate_days(&tx, days.iter().copied())?;
        for date in affected_dates {
            tx.execute("DELETE FROM minute_activity WHERE date=?1", params![date])
                .map_err(|e| e.to_string())?;
        }
        for b in rows {
            tx.execute(
                "INSERT INTO minute_activity VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(minute,app) DO UPDATE SET date=excluded.date,
                 keys=excluded.keys, clicks=excluded.clicks,
                 scrolls=excluded.scrolls, active_mask=excluded.active_mask",
                params![
                    b.minute,
                    b.date,
                    b.app,
                    i64::try_from(b.keys).map_err(|_| "按键计数过大")?,
                    i64::try_from(b.clicks).map_err(|_| "点击计数过大")?,
                    i64::try_from(b.scrolls).map_err(|_| "滚动计数过大")?,
                    i64::try_from(b.active_mask).map_err(|_| "活动秒位图无效")?
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.invalidate_archive_days(days);
        Ok(())
    }

    /// Date-level restore using the backup rows' own dates (kept for callers
    /// that do not have a separate affected-date set).
    pub fn replace_import(&mut self, rows: &[Bucket]) -> Result<(), String> {
        let dates: BTreeSet<String> = rows.iter().map(|row| row.date.clone()).collect();
        self.replace_import_dates(rows, &dates)
    }

    /// Add imported rows to existing minute buckets (merge mode). Counters are
    /// added and active-second bitmaps are unioned, matching live delta flush
    /// semantics. Rehydration and all upserts share one transaction.
    pub fn merge_import(&mut self, rows: &[Bucket]) -> Result<(), String> {
        for b in rows {
            i64::try_from(b.keys).map_err(|_| "按键计数过大")?;
            i64::try_from(b.clicks).map_err(|_| "点击计数过大")?;
            i64::try_from(b.scrolls).map_err(|_| "滚动计数过大")?;
            i64::try_from(b.active_mask).map_err(|_| "活动秒位图无效")?;
        }
        let days: BTreeSet<i64> = rows
            .iter()
            .map(|row| crate::activity_archive::utc_day(row.minute))
            .collect();
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        crate::activity_archive::rehydrate_days(&tx, days.iter().copied())?;
        for b in rows {
            add_bucket_in_tx(&tx, b, true)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.invalidate_archive_days(days);
        Ok(())
    }
    pub fn coverage_start(&self) -> Option<String> {
        crate::activity_archive::coverage_start(&self.conn)
            .ok()
            .flatten()
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ActivityPoint {
    pub label: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_seconds: u64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct AppActivity {
    pub app: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_seconds: u64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Session {
    pub start: String,
    pub end: String,
    pub active_seconds: u64,
    pub keys: u64,
    pub clicks: u64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct ActivityReport {
    pub active_seconds: u64,
    pub active_minutes: u64,
    pub keys_per_active_minute: f64,
    pub hourly: Vec<ActivityPoint>,
    pub daily: Vec<ActivityPoint>,
    pub apps: Vec<AppActivity>,
    pub sessions: Vec<Session>,
    pub session_count: usize,
    pub longest_session_seconds: u64,
    pub coverage_start: Option<String>,
}
pub fn validate_range(start: &str, end: &str) -> Result<(NaiveDate, NaiveDate), String> {
    let a =
        NaiveDate::parse_from_str(start, "%Y-%m-%d").map_err(|_| "开始日期格式应为 YYYY-MM-DD")?;
    let b =
        NaiveDate::parse_from_str(end, "%Y-%m-%d").map_err(|_| "结束日期格式应为 YYYY-MM-DD")?;
    if a > b {
        return Err("开始日期不能晚于结束日期".into());
    }
    if (b - a).num_days() > 365 {
        return Err("单次查询最多支持 366 天".into());
    }
    Ok((a, b))
}
pub fn merge_pending(
    rows: Vec<Bucket>,
    pending: &BTreeMap<(i64, Arc<str>), Bucket>,
    start: &str,
    end: &str,
) -> Vec<Bucket> {
    // Retain the name in the value: callers summarize and export the values.
    let mut merged: BTreeMap<(i64, Arc<str>), Bucket> = rows
        .into_iter()
        .map(|r| {
            let app: Arc<str> = Arc::from(r.app.as_str());
            ((r.minute, app), r)
        })
        .collect();
    for (key, b) in pending
        .iter()
        .filter(|(_, b)| b.date.as_str() >= start && b.date.as_str() <= end)
    {
        merged
            .entry(key.clone())
            .and_modify(|r| r.merge(b))
            .or_insert_with(|| b.clone());
    }
    merged.into_values().collect()
}
pub fn summarize(rows: &[Bucket], coverage_start: Option<String>) -> ActivityReport {
    // Compatibility helper for callers with unordered in-memory rows. The
    // production report path streams directly through ActivityStore::report.
    let mut ordered: Vec<_> = rows.iter().collect();
    ordered.sort_by(|a, b| (a.minute, &a.app).cmp(&(b.minute, &b.app)));
    let mut summary = ActivitySummary::new();
    for row in ordered {
        summary.push(row.clone());
    }
    summary.finish(coverage_start)
}

pub struct ActivityBase {
    summary: ActivitySummary,
    coverage: Option<String>,
}

fn archive_fingerprint(header: &crate::activity_archive::ArchiveHeader) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    header.utc_day.hash(&mut hasher);
    header.version.hash(&mut hasher);
    header.min_date.hash(&mut hasher);
    header.max_date.hash(&mut hasher);
    header.row_count.hash(&mut hasher);
    header.payload_len.hash(&mut hasher);
    hasher.finish()
}

fn build_archive_fragments(
    rows: Vec<Bucket>,
) -> Vec<(String, Arc<ActivitySummary>)> {
    let mut by_date: BTreeMap<String, ActivitySummary> = BTreeMap::new();
    for row in rows {
        let date = row.date.clone();
        by_date
            .entry(date)
            .or_insert_with(ActivitySummary::new)
            .push(row);
    }
    by_date
        .into_iter()
        .map(|(date, mut summary)| {
            summary.close_minute();
            (date, Arc::new(summary))
        })
        .collect()
}

/// Holds one minute, application/day aggregates, and the newest 30 sessions.
/// Memory is independent of the number of historical minute records.
#[derive(Clone)]
struct ActivitySummary {
    minute: Option<Bucket>,
    apps: HashMap<String, AppActivity>,
    hourly: Vec<ActivityPoint>,
    daily: BTreeMap<String, ActivityPoint>,
    sessions: VecDeque<Session>,
    first_minute: Option<i64>,
    first_session: Option<Session>,
    last_minute: Option<i64>,
    active_seconds: u64,
    active_minutes: u64,
    keys: u64,
    session_count: usize,
    longest_session_seconds: u64,
}
impl ActivitySummary {
    fn new() -> Self {
        Self {
            minute: None,
            apps: HashMap::new(),
            hourly: (0..24)
                .map(|h| ActivityPoint {
                    label: format!("{:02}:00", h),
                    ..Default::default()
                })
                .collect(),
            daily: BTreeMap::new(),
            sessions: VecDeque::with_capacity(30),
            first_minute: None,
            first_session: None,
            last_minute: None,
            active_seconds: 0,
            active_minutes: 0,
            keys: 0,
            session_count: 0,
            longest_session_seconds: 0,
        }
    }
    fn push(&mut self, row: Bucket) {
        let app = self
            .apps
            .entry(row.app.clone())
            .or_insert_with(|| AppActivity {
                app: row.app.clone(),
                ..Default::default()
            });
        app.keys += row.keys;
        app.clicks += row.clicks;
        app.scrolls += row.scrolls;
        app.active_seconds += u64::from(row.active_mask.count_ones());
        if self.minute.as_ref().is_some_and(|b| b.minute == row.minute) {
            self.minute.as_mut().unwrap().merge(&row);
        } else {
            self.finish_minute();
            self.minute = Some(row);
        }
    }
    fn push_ref(&mut self, row: &Bucket) {
        let app = self
            .apps
            .entry(row.app.clone())
            .or_insert_with(|| AppActivity {
                app: row.app.clone(),
                ..Default::default()
            });
        app.keys += row.keys;
        app.clicks += row.clicks;
        app.scrolls += row.scrolls;
        app.active_seconds += u64::from(row.active_mask.count_ones());
        if self.minute.as_ref().is_some_and(|b| b.minute == row.minute) {
            self.minute.as_mut().unwrap().merge(row);
        } else {
            self.finish_minute();
            self.minute = Some(row.clone());
        }
    }
    fn has_open_minute(&self) -> bool {
        self.minute.is_some()
    }
    fn last_seen_minute(&self) -> Option<i64> {
        self.minute
            .as_ref()
            .map(|bucket| bucket.minute)
            .or(self.last_minute)
    }
    fn close_minute(&mut self) {
        self.finish_minute();
    }
    fn finish_minute(&mut self) {
        let Some(b) = self.minute.take() else { return };
        let minute = b.minute;
        if self.first_minute.is_none() {
            self.first_minute = Some(minute);
        }
        let sec = u64::from(b.active_mask.count_ones());
        self.active_seconds += sec;
        self.active_minutes += 1;
        self.keys += b.keys;
        // One timestamp conversion per minute bucket, reused for both the
        // hourly bin and the session label (the old code converted twice).
        let local_minute = Local.timestamp_opt(minute, 0).single();
        let hour = local_minute.map(|t| t.hour() as usize).unwrap_or(0);
        for p in [
            &mut self.hourly[hour],
            self.daily
                .entry(b.date.clone())
                .or_insert_with(|| ActivityPoint {
                    label: b.date.clone(),
                    ..Default::default()
                }),
        ] {
            p.keys += b.keys;
            p.clicks += b.clicks;
            p.scrolls += b.scrolls;
            p.active_seconds += sec;
        }
        let stamp = local_minute.map(|t| t.to_rfc3339()).unwrap_or_default();
        // A five-minute gap ends an input session. This is NOT foreground app usage time.
        if self
            .last_minute
            .map(|prev| minute - prev >= 300)
            .unwrap_or(true)
        {
            self.session_count += 1;
            if self.sessions.len() == 30 {
                self.sessions.pop_front();
            }
            self.sessions.push_back(Session {
                start: stamp.clone(),
                end: stamp.clone(),
                ..Default::default()
            });
            if self.first_session.is_none() {
                self.first_session = self.sessions.back().cloned();
            }
        }
        if let Some(s) = self.sessions.back_mut() {
            s.end = stamp;
            s.active_seconds += sec;
            s.keys += b.keys;
            s.clicks += b.clicks;
            self.longest_session_seconds = self.longest_session_seconds.max(s.active_seconds);
            if self.session_count == 1 {
                self.first_session = Some(s.clone());
            }
        }
        self.last_minute = Some(minute);
    }
    /// Append a finalized, later rollup. Both sides must have no open minute.
    fn merge_closed_from(&mut self, right: &ActivitySummary) {
        debug_assert!(self.minute.is_none());
        debug_assert!(right.minute.is_none());
        let Some(right_first) = right.first_minute else {
            return;
        };
        if self.first_minute.is_none() {
            *self = right.clone();
            return;
        }
        let left_last = self.last_minute.expect("closed left rollup has last minute");
        let merge_boundary = right_first - left_last < 300;
        self.active_seconds += right.active_seconds;
        self.active_minutes += right.active_minutes;
        self.keys += right.keys;
        for (app, other) in &right.apps {
            let entry = self
                .apps
                .entry(app.clone())
                .or_insert_with(|| AppActivity {
                    app: app.clone(),
                    ..Default::default()
                });
            entry.keys += other.keys;
            entry.clicks += other.clicks;
            entry.scrolls += other.scrolls;
            entry.active_seconds += other.active_seconds;
        }
        for (left, right) in self.hourly.iter_mut().zip(&right.hourly) {
            left.keys += right.keys;
            left.clicks += right.clicks;
            left.scrolls += right.scrolls;
            left.active_seconds += right.active_seconds;
        }
        for (date, other) in &right.daily {
            let entry = self.daily.entry(date.clone()).or_insert_with(|| ActivityPoint {
                label: date.clone(),
                ..Default::default()
            });
            entry.keys += other.keys;
            entry.clicks += other.clicks;
            entry.scrolls += other.scrolls;
            entry.active_seconds += other.active_seconds;
        }
        let left_count = self.session_count;
        let right_count = right.session_count;
        let left_first = self.first_session.clone();
        let mut sessions = std::mem::take(&mut self.sessions);
        let mut right_sessions = right.sessions.clone();
        if merge_boundary {
            let left_last_session = sessions
                .pop_back()
                .expect("closed left rollup with rows has a session");
            let right_first_session = if right_count <= right_sessions.len() {
                right_sessions
                    .pop_front()
                    .expect("right first session is in the retained history")
            } else {
                right
                    .first_session
                    .clone()
                    .expect("right rollup has its first session")
            };
            let merged = Session {
                start: left_last_session.start,
                end: right_first_session.end,
                active_seconds: left_last_session.active_seconds
                    + right_first_session.active_seconds,
                keys: left_last_session.keys + right_first_session.keys,
                clicks: left_last_session.clicks + right_first_session.clicks,
            };
            sessions.push_back(merged.clone());
            sessions.extend(right_sessions);
            while sessions.len() > 30 {
                sessions.pop_front();
            }
            self.sessions = sessions;
            self.session_count = left_count + right_count - 1;
            self.first_session = if left_count == 1 {
                Some(merged.clone())
            } else {
                left_first
            };
            self.longest_session_seconds = self
                .longest_session_seconds
                .max(right.longest_session_seconds)
                .max(merged.active_seconds);
        } else {
            sessions.extend(right_sessions);
            while sessions.len() > 30 {
                sessions.pop_front();
            }
            self.sessions = sessions;
            self.session_count = left_count + right_count;
            self.first_session = left_first.or_else(|| right.first_session.clone());
            self.longest_session_seconds = self
                .longest_session_seconds
                .max(right.longest_session_seconds);
        }
        self.last_minute = right.last_minute;
    }
    fn finish(mut self, coverage_start: Option<String>) -> ActivityReport {
        self.finish_minute();
        let mut apps: Vec<_> = self.apps.into_values().collect();
        apps.sort_by(|a, b| {
            (b.keys + b.clicks)
                .cmp(&(a.keys + a.clicks))
                .then(a.app.cmp(&b.app))
        });
        ActivityReport {
            active_seconds: self.active_seconds,
            active_minutes: self.active_minutes,
            keys_per_active_minute: if self.active_minutes == 0 {
                0.0
            } else {
                self.keys as f64 / self.active_minutes as f64
            },
            hourly: self.hourly,
            daily: self.daily.into_values().collect(),
            apps,
            sessions: self.sessions.into_iter().rev().collect(),
            session_count: self.session_count,
            longest_session_seconds: self.longest_session_seconds,
            coverage_start,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn row(minute: i64, app: &str, mask: u64) -> Bucket {
        Bucket {
            minute,
            date: "2026-11-28".into(),
            app: app.into(),
            keys: 2,
            active_mask: mask,
            ..Default::default()
        }
    }
    #[test]
    fn active_seconds_are_deduplicated_across_apps() {
        let r = summarize(&[row(0, "a", 3), row(0, "b", 6)], None);
        assert_eq!(r.active_seconds, 3);
        assert_eq!(r.active_minutes, 1);
        assert_eq!(r.keys_per_active_minute, 4.0);
    }
    #[test]
    fn sessions_split_after_five_minutes() {
        let r = summarize(&[row(0, "a", 1), row(60, "a", 1), row(360, "a", 1)], None);
        assert_eq!(r.session_count, 2);
        assert_eq!(r.longest_session_seconds, 2);
    }
    #[test]
    fn merge_import_adds_counters_and_unions_active_masks() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        let base = Bucket {
            minute: 0,
            date: "2026-11-28".into(),
            app: "a.exe".into(),
            keys: 3,
            clicks: 1,
            scrolls: 2,
            active_mask: 0b0011,
        };
        store.replace_import(&[base.clone()]).unwrap();
        store.merge_import(&[base.clone()]).unwrap();
        let got = store.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].keys, 6);
        assert_eq!(got[0].clicks, 2);
        assert_eq!(got[0].scrolls, 4);
        assert_eq!(got[0].active_mask, 0b0011, "same seconds are not double counted");
        let extra = Bucket {
            active_mask: 0b0100,
            keys: 1,
            clicks: 1,
            scrolls: 1,
            ..base
        };
        store.merge_import(&[extra]).unwrap();
        let got = store.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(got[0].keys, 7);
        assert_eq!(got[0].active_mask, 0b0111);
    }

    #[test]
    fn pending_flush_is_atomic_and_masks_union() {
        let mut s = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        let p = BTreeMap::from([((0, "a".into()), row(0, "a", 3))]);
        s.flush(&p).unwrap();
        s.flush(&p).unwrap();
        let r = s.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(r[0].keys, 4);
        assert_eq!(r[0].active_mask, 3);
    }
    #[test]
    fn invalid_ranges_are_rejected() {
        assert!(validate_range("2026-12-01", "2026-11-01").is_err());
        assert!(validate_range("bad", "2026-11-01").is_err());
        assert!(validate_range("2020-01-01", "2026-11-01").is_err());
    }
    #[test]
    fn pending_merges_without_double_counting() {
        let p = BTreeMap::from([((0, "a".into()), row(0, "a", 6))]);
        let r = merge_pending(vec![row(0, "a", 3)], &p, "2026-11-28", "2026-11-28");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].keys, 4);
        assert_eq!(r[0].active_mask, 7);
        assert_eq!(r[0].app, "a");
    }
    #[test]
    fn archived_reports_and_streamed_backups_keep_live_merges_and_restore_exactly() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        let rows = vec![
            row(0, "a.exe", 3),
            row(0, "b.exe", 6),
            row(60, "a.exe", 1),
            row(86400, "c.exe", 1),
        ];
        store.replace_import(&rows).unwrap();
        let pending = BTreeMap::from([
            ((0, Arc::from("a.exe")), row(0, "a.exe", 4)),
            ((120, Arc::from("live.exe")), row(120, "live.exe", 1)),
        ]);
        let before = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
        let snapshot = store.snapshot(&pending).unwrap();
        assert_eq!(store.archive_one_day(1).unwrap().unwrap().rows, 3);
        let after = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
        assert_eq!(
            serde_json::to_value(before).unwrap(),
            serde_json::to_value(after).unwrap()
        );
        assert_eq!(store.coverage_start().as_deref(), Some("2026-11-28"));
        let backup = serde_json::to_string(&store.snapshot_rows(&pending)).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&backup).unwrap(),
            serde_json::to_value(&snapshot).unwrap()
        );
        let restored_rows: Vec<Bucket> = serde_json::from_str(&backup).unwrap();
        let mut restored = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        restored.replace_import(&restored_rows).unwrap();
        restored.replace_import(&restored_rows).unwrap();
        assert_eq!(
            serde_json::to_value(restored.snapshot(&BTreeMap::new()).unwrap()).unwrap(),
            serde_json::to_value(snapshot).unwrap()
        );
        assert!(!crate::activity_archive::table_exists(&restored.conn).unwrap());
    }

    #[test]
    fn writes_to_archived_days_rehydrate_before_delta_or_absolute_import() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        store
            .replace_import(&[row(0, "a.exe", 3), row(60, "b.exe", 1)])
            .unwrap();
        store.archive_one_day(1).unwrap();
        let pending = BTreeMap::from([((0, Arc::from("a.exe")), row(0, "a.exe", 6))]);
        store.flush(&pending).unwrap();
        let got = store.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].keys, got[0].active_mask), (4, 7));
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        store.archive_one_day(1).unwrap();
        let mut replacement = row(0, "a.exe", 1);
        replacement.keys = 1;
        store.replace_import(&[replacement.clone()]).unwrap();
        store.replace_import(&[replacement]).unwrap();
        let got = store.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(got.len(), 1, "overwrite is date-level: stale b.exe row must go");
        assert_eq!(got[0].app, "a.exe");
        assert_eq!((got[0].keys, got[0].active_mask), (1, 1));
        store.archive_one_day(1).unwrap();
        assert_eq!(store.range("2026-11-28", "2026-11-28").unwrap()[0].keys, 1);
    }

    #[test]
    fn failed_write_after_rehydration_keeps_archive_and_retries_once() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        store.replace_import(&[row(0, "a.exe", 1)]).unwrap();
        store.archive_one_day(1).unwrap();
        store.conn.execute_batch(
            "CREATE TRIGGER reject_archived_update BEFORE UPDATE ON minute_activity BEGIN SELECT RAISE(ABORT,'injected update failure'); END;"
        ).unwrap();
        let pending = BTreeMap::from([((0, Arc::from("a.exe")), row(0, "a.exe", 2))]);
        assert!(store.flush(&pending).is_err());
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM minute_activity", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(store.range("2026-11-28", "2026-11-28").unwrap()[0].keys, 2);
        store
            .conn
            .execute_batch("DROP TRIGGER reject_archived_update")
            .unwrap();
        store.flush(&pending).unwrap();
        assert_eq!(store.range("2026-11-28", "2026-11-28").unwrap()[0].keys, 4);
        store.archive_one_day(1).unwrap();
        store
            .conn
            .execute(
                "UPDATE activity_archive SET payload=?1",
                [b"corrupt".as_slice()],
            )
            .unwrap();
        assert!(store
            .report("2026-11-28", "2026-11-28", &BTreeMap::new())
            .is_err());
        assert!(serde_json::to_string(&store.snapshot_rows(&BTreeMap::new())).is_err());
        assert!(store.flush(&pending).is_err());
        assert_eq!(
            store
                .conn
                .query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn streamed_report_merges_live_rows_and_preserves_app_names() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        store
            .flush(&BTreeMap::from([
                ((0, "a".into()), row(0, "a", 3)),
                ((60, "b".into()), row(60, "b", 1)),
                ((360, "a".into()), row(360, "a", 1)),
            ]))
            .unwrap();
        let mut outside = row(120, "outside", 1);
        outside.date = "2026-11-29".into();
        let pending = BTreeMap::from([
            ((0, "a".into()), row(0, "a", 6)),
            ((0, "b".into()), row(0, "b", 8)),
            ((120, "outside".into()), outside),
        ]);
        let report = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
        assert_eq!(report.active_seconds, 6);
        assert_eq!(report.active_minutes, 3);
        assert_eq!(report.keys_per_active_minute, 10.0 / 3.0);
        assert_eq!(report.session_count, 2);
        assert_eq!(report.longest_session_seconds, 5);
        assert_eq!(report.daily[0].keys, 10);
        assert_eq!(report.apps.len(), 2);
        assert_eq!(report.apps[0].app, "a");
        assert_eq!(report.apps[0].keys, 6);
        assert_eq!(report.apps[0].active_seconds, 4);
        assert_eq!(report.apps[1].app, "b");
        assert_eq!(report.apps[1].keys, 4);
        assert_eq!(report.apps[1].active_seconds, 2);
    }
    #[test]
    fn streamed_report_handles_pending_only_and_keeps_backup_names() {
        let store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        let pending = BTreeMap::from([
            ((60, "b".into()), row(60, "b", 1)),
            ((0, "a".into()), row(0, "a", 3)),
        ]);
        let report = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
        assert_eq!(report.active_minutes, 2);
        assert_eq!(report.active_seconds, 3);
        assert_eq!(report.coverage_start.as_deref(), Some("2026-11-28"));
        let snapshot = store.snapshot(&pending).unwrap();
        assert_eq!(
            snapshot.iter().map(|b| b.app.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert!(store
            .report("2026-11-29", "2026-11-29", &pending)
            .unwrap()
            .apps
            .is_empty());
        let streamed: Vec<Bucket> =
            serde_json::from_str(&serde_json::to_string(&store.snapshot_rows(&pending)).unwrap())
                .unwrap();
        assert_eq!(
            serde_json::to_value(&streamed).unwrap(),
            serde_json::to_value(&snapshot).unwrap()
        );
    }
    #[test]
    fn streaming_summary_keeps_only_recent_sessions_and_full_statistics() {
        let mut summary = ActivitySummary::new();
        // The oldest session is longest and must remain in aggregate stats
        // after it falls outside the 30 returned sessions.
        for minute in [0, 60, 120] {
            summary.push(row(minute, "a", 3));
        }
        for index in 1..=50 {
            summary.push(row(120 + index * 300, "a", 1));
            assert!(summary.sessions.len() <= 30);
        }
        let report = summary.finish(None);
        assert_eq!(report.session_count, 51);
        assert_eq!(report.sessions.len(), 30);
        assert_eq!(report.longest_session_seconds, 6);
        assert_eq!(report.active_minutes, 53);
        assert_eq!(report.active_seconds, 56);
        assert!(report.sessions[0].start > report.sessions[29].start);
    }
    #[test]
    fn streaming_report_rejects_corrupt_counts() {
        let store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO minute_activity VALUES(0,'2026-11-28','a',-1,0,0,0)",
                [],
            )
            .unwrap();
        assert!(store
            .report("2026-11-28", "2026-11-28", &BTreeMap::new())
            .is_err());
    }
    #[test]
    fn merged_segments_match_full_stream_summary() {
        let mut rows = Vec::new();
        for day in 0..3 {
            for session in 0..25 {
                let base = day * 86_400 + session * 600;
                for step in 0..3 {
                    let minute = base + step * 60;
                    let app = if (session + step) % 2 == 0 {
                        "a.exe"
                    } else {
                        "b.exe"
                    };
                    let mut bucket =
                        row(minute, app, 1_u64 << (step + (session % 20)));
                    bucket.date = format!("2026-11-{:02}", 27 + day);
                    bucket.keys = (session + step + 1) as u64;
                    bucket.clicks = step as u64;
                    rows.push(bucket);
                }
            }
        }
        let expected = summarize(&rows, None);
        let cuts = [0, 50, 101, rows.len()];
        let mut merged = ActivitySummary::new();
        for pair in cuts.windows(2) {
            let mut segment = ActivitySummary::new();
            for bucket in &rows[pair[0]..pair[1]] {
                segment.push(bucket.clone());
            }
            segment.close_minute();
            merged.merge_closed_from(&segment);
        }
        let actual = merged.finish(None);
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
    #[test]
    fn archived_day_rollups_are_composed_cached_and_overlaid() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        let earlier = row(0, "a.exe", 4);
        let before = row(86_160, "a.exe", 1);
        let after = row(86_400, "b.exe", 2);
        store
            .replace_import(&[earlier.clone(), before.clone(), after.clone()])
            .unwrap();
        store.archive_one_day(2).unwrap().unwrap();
        store.archive_one_day(2).unwrap().unwrap();
        let base = store.persisted_base("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(store.archive_decode_count_for_test(), 2);
        // Archived summaries are reused across any number of reports.
        let _ = store.persisted_base("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(store.archive_decode_count_for_test(), 2);

        let appended = row(86_460, "live.exe", 8);
        let report = store
            .report_with_base(
                &base,
                "2026-11-28",
                "2026-11-28",
                std::slice::from_ref(&appended),
            )
            .unwrap();
        let expected = summarize(&[earlier.clone(), before.clone(), after.clone(), appended.clone()], Some("2026-11-28".into()));
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::to_value(expected).unwrap()
        );

        let overlapping = row(86_400, "b.exe", 4);
        let report = store
            .report_with_base(
                &base,
                "2026-11-28",
                "2026-11-28",
                std::slice::from_ref(&overlapping),
            )
            .unwrap();
        let mut merged_overlap = after;
        merged_overlap.merge(&overlapping);
        let expected = summarize(
            &[earlier, before, merged_overlap],
            Some("2026-11-28".into()),
        );
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }

    #[test]
    fn replace_import_dates_overwrites_whole_dates_and_is_idempotent() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        let mut a = row(0, "a.exe", 1);
        a.keys = 5;
        let mut b = row(60, "b.exe", 2);
        b.keys = 20;
        let mut other_day = row(86_400, "keep.exe", 1);
        other_day.date = "2026-11-29".into();
        store
            .replace_import(&[a.clone(), b.clone(), other_day.clone()])
            .unwrap();
        let affected = BTreeSet::from(["2026-11-28".to_string()]);
        store
            .replace_import_dates(std::slice::from_ref(&a), &affected)
            .unwrap();
        let got = store.range("2026-11-28", "2026-11-29").unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0].app, "a.exe");
        assert_eq!(got[0].keys, 5);
        assert_eq!(got[1].app, "keep.exe");
        assert_eq!(got[1].date, "2026-11-29");
        let summary = store
            .report("2026-11-28", "2026-11-28", &BTreeMap::new())
            .unwrap();
        let apps: Vec<&str> = summary
            .apps
            .iter()
            .map(|app| app.app.as_str())
            .collect();
        assert_eq!(apps, vec!["a.exe"]);
        assert_eq!(summary.apps[0].keys, 5);
        // Repeating the same overwrite is idempotent.
        store
            .replace_import_dates(std::slice::from_ref(&a), &affected)
            .unwrap();
        let again = store.range("2026-11-28", "2026-11-29").unwrap();
        assert_eq!(again.len(), 2);
        assert_eq!(again[0].keys, 5);
    }

    #[test]
    fn additive_writes_overflowing_i64_are_rejected_without_partial_changes() {
        let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO minute_activity VALUES(0,'2026-11-28','a.exe',?1,0,0,1)",
                params![i64::MAX - 1],
            )
            .unwrap();
        let too_much = row(0, "a.exe", 2);
        assert!(store.merge_import(&[too_much.clone()]).is_err());
        let pending = BTreeMap::from([((0, Arc::from("a.exe")), too_much)]);
        assert!(store.flush(&pending).is_err());
        let got = store.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(
            got[0].keys,
            (i64::MAX - 1) as u64,
            "overflow must not turn the integer column into REAL"
        );
        let mut one = row(0, "a.exe", 2);
        one.keys = 1;
        store.merge_import(&[one]).unwrap();
        let got = store.range("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(got[0].keys, i64::MAX as u64);
        assert_eq!(got[0].active_mask, 3);
    }
}
