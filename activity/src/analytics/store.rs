use super::*;

pub struct ActivityStore {
    pub(super) conn: Connection,
    /// Decoded per-local-date summaries of archived UTC days. Keyed by UTC day
    /// with a header/payload-size fingerprint; store mutations invalidate the
    /// affected days explicitly.
    pub(super) archive_cache: std::sync::Mutex<HashMap<i64, CachedArchiveDay>>,
    /// Closed per-local-date rollups of raw minute rows. Keyed by local date
    /// and invalidated only when that date is flushed/rehydrated, so a save
    /// only rescans the day that actually changed instead of the whole range.
    pub(super) raw_day_cache: std::sync::Mutex<HashMap<String, Arc<CachedRawDay>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) archive_decode_count: std::sync::atomic::AtomicU64,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) persisted_base_calls: std::sync::atomic::AtomicU64,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) persisted_base_hook: std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

pub(super) struct CachedArchiveDay {
    pub(super) fingerprint: u64,
    pub(super) fragments: Vec<(String, Arc<ActivitySummary>)>,
}

/// A local day of raw minute rows. All minutes except the newest are closed
/// in `closed`; the newest minute's per-app rows stay separate so a range
/// rebuild can leave that minute open for the in-memory live overlay, just
/// like streaming the raw SQL cursor directly did.
pub(super) struct CachedRawDay {
    pub(super) closed: ActivitySummary,
    pub(super) last_rows: Vec<Bucket>,
    pub(super) first_minute: Option<i64>,
    pub(super) last_minute: Option<i64>,
}

impl CachedRawDay {
    fn from_rows(rows: Vec<Bucket>) -> Self {
        let last_minute = rows.last().map(|row| row.minute);
        let mut closed = ActivitySummary::new();
        let mut last_rows = Vec::new();
        for row in rows {
            if Some(row.minute) == last_minute {
                last_rows.push(row);
            } else {
                closed.push(row);
            }
        }
        closed.close_minute();
        let first_minute = closed
            .first_minute
            .or_else(|| last_rows.first().map(|row| row.minute));
        let last_minute = last_rows
            .last()
            .map(|row| row.minute)
            .or(closed.last_minute);
        Self {
            closed,
            last_rows,
            first_minute,
            last_minute,
        }
    }

    fn full_closed(&self) -> ActivitySummary {
        let mut summary = self.closed.clone();
        for row in &self.last_rows {
            summary.push_ref(row);
        }
        summary.finish_minute();
        summary
    }
}

pub struct ActivitySnapshot<'a> {
    pub(super) store: &'a ActivityStore,
    pub(super) pending: &'a BTreeMap<(i64, Arc<str>), Bucket>,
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
pub(super) fn add_bucket_in_tx(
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

enum PersistedFragmentKind {
    Archive(Arc<ActivitySummary>),
    Raw(Arc<CachedRawDay>),
}

struct PersistedDayFragment {
    first: i64,
    last: i64,
    kind: PersistedFragmentKind,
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
            raw_day_cache: std::sync::Mutex::new(HashMap::new()),
            #[cfg(any(test, feature = "test-support"))]
            archive_decode_count: std::sync::atomic::AtomicU64::new(0),
            #[cfg(any(test, feature = "test-support"))]
            persisted_base_calls: std::sync::atomic::AtomicU64::new(0),
            #[cfg(any(test, feature = "test-support"))]
            persisted_base_hook: std::sync::Mutex::new(None),
        })
    }
    /// Commit the entire pending delta atomically. Caller only clears it on success.
    pub fn flush(&mut self, rows: &BTreeMap<(i64, Arc<str>), Bucket>) -> Result<(), String> {
        let days: BTreeSet<i64> = rows
            .values()
            .map(|row| crate::activity_archive::utc_day(row.minute))
            .collect();
        let local_dates: BTreeSet<String> = rows
            .values()
            .map(|row| row.date.clone())
            .collect();
        let rehydrates_archive = if days.is_empty()
            || !crate::activity_archive::table_exists(&self.conn)?
        {
            false
        } else {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM activity_archive WHERE utc_day=?1)")
                .map_err(|e| e.to_string())?;
            let mut found = false;
            for day in &days {
                let exists: bool = stmt
                    .query_row(params![day], |row| row.get(0))
                    .map_err(|e| e.to_string())?;
                if exists {
                    found = true;
                    break;
                }
            }
            found
        };
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        crate::activity_archive::rehydrate_days(&tx, days.iter().copied())?;
        for b in rows.values() {
            add_bucket_in_tx(&tx, b, false)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.invalidate_archive_days(days);
        if rehydrates_archive {
            // Rehydrated rows can belong to a neighboring local date (UTC
            // day split by timezone); rebuild that date on demand too.
            self.raw_day_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clear();
        } else {
            self.invalidate_raw_days(local_dates);
        }
        Ok(())
    }
    pub fn archive_one_day(
        &mut self,
        cutoff_utc_day: i64,
    ) -> Result<Option<crate::activity_archive::ArchiveOutcome>, String> {
        let outcome = crate::activity_archive::archive_one_day(&mut self.conn, cutoff_utc_day)?;
        if let Some(outcome) = &outcome {
            self.invalidate_archive_days([outcome.utc_day]);
            // Rows moved out of minute_activity into the archive; local dates
            // covered by that UTC day are cheaper to rebuild than to map here.
            self.raw_day_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clear();
        }
        Ok(outcome)
    }

    /// Validated metadata for the optional `activity_archive` table. A missing
    /// table is reported as zero archived days; malformed headers/versions fail
    /// closed here so read-only consumers never trust a damaged archive.
    pub fn archive_summary(&self) -> Result<ActivityArchiveSummary, String> {
        if !crate::activity_archive::table_exists(&self.conn)? {
            return Ok(ActivityArchiveSummary::default());
        }
        let (_, headers) = crate::activity_archive::validate_archive_headers(&self.conn)?;
        let mut summary = ActivityArchiveSummary {
            archived_days: headers.len(),
            min_date: None,
            max_date: None,
        };
        for header in &headers {
            if summary
                .min_date
                .as_ref()
                .is_none_or(|date| header.min_date < *date)
            {
                summary.min_date = Some(header.min_date.clone());
            }
            if summary
                .max_date
                .as_ref()
                .is_none_or(|date| header.max_date > *date)
            {
                summary.max_date = Some(header.max_date.clone());
            }
        }
        Ok(summary)
    }

    pub fn range(&self, start: &str, end: &str) -> Result<Vec<Bucket>, String> {
        let mut rows = Vec::new();
        self.visit_range(start, end, &BTreeMap::new(), |row| {
            rows.push(row);
            Ok(())
        })?;
        Ok(rows)
    }
    /// Drop decoded archive-day and raw-day summaries retained for report
    /// caching. Called when all UI windows close so idle tray memory stays
    /// bounded.
    pub fn clear_archive_cache(&self) {
        self.archive_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        self.raw_day_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }
pub(super)     fn invalidate_archive_days(&self, days: impl IntoIterator<Item = i64>) {
        let mut cache = self
            .archive_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for day in days {
            cache.remove(&day);
        }
    }
pub(super)     fn invalidate_raw_days(&self, dates: impl IntoIterator<Item = String>) {
        let mut cache = self
            .raw_day_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for date in dates {
            cache.remove(&date);
        }
    }
pub(super)     fn raw_day(&self, date: &str) -> Result<Arc<CachedRawDay>, String> {
        {
            let cache = self
                .raw_day_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(day) = cache.get(date) {
                return Ok(Arc::clone(day));
            }
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT minute,date,app,keys,clicks,scrolls,active_mask
                 FROM minute_activity WHERE date=?1 ORDER BY minute,app",
            )
            .map_err(|e| e.to_string())?;
        let rows: Vec<Bucket> = stmt
            .query_map(params![date], crate::activity_archive::read_bucket)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let day = Arc::new(CachedRawDay::from_rows(rows));
        let mut cache = self
            .raw_day_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.insert(date.to_string(), Arc::clone(&day));
        Ok(day)
    }
pub(super)     fn archive_fragments(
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
    /// Earliest local date with persisted activity inside `[start, end]`.
    /// Archive headers are inspected without decoding payloads unless the
    /// range starts in the middle of an archived UTC day.
    pub fn earliest_date(&self, start: &str, end: &str) -> Result<Option<String>, String> {
        let mut earliest: Option<String> = self
            .conn
            .query_row(
                "SELECT MIN(date) FROM minute_activity WHERE date BETWEEN ?1 AND ?2",
                params![start, end],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !crate::activity_archive::table_exists(&self.conn)? {
            return Ok(earliest);
        }
        let (_, headers) = crate::activity_archive::validate_archive_headers(&self.conn)?;
        for header in headers.iter().filter(|header| {
            header.min_date.as_str() <= end && header.max_date.as_str() >= start
        }) {
            let candidate = if header.min_date.as_str() >= start {
                Some(header.min_date.clone())
            } else {
                self.archive_fragments(header)?
                    .into_iter()
                    .map(|(date, _)| date)
                    .filter(|date| date.as_str() >= start && date.as_str() <= end)
                    .min()
            };
            if let Some(date) = candidate {
                earliest = Some(match earliest {
                    Some(current) => current.min(date),
                    None => date,
                });
            }
        }
        Ok(earliest)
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
        {
            self.persisted_base_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let hook = self
                .persisted_base_hook
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            if let Some(hook) = hook {
                hook();
            }
        }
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
        let summary = match self.summarize_persisted(start, end, fragments)? {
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
    /// Rebuild the range from cached per-day fragments instead of rescanning
    /// every raw row. Returns None when raw and archived fragments overlap by
    /// minute, so the caller can fall back to the strict streaming merge.
    pub(super) fn summarize_persisted(
        &self,
        start: &str,
        end: &str,
        archive_fragments: Vec<Arc<ActivitySummary>>,
    ) -> Result<Option<ActivitySummary>, String> {
        let mut fragments: Vec<PersistedDayFragment> = Vec::new();
        for summary in archive_fragments {
            let Some(first) = summary.first_minute else {
                continue;
            };
            let last = summary.last_minute.unwrap_or(first);
            fragments.push(PersistedDayFragment {
                first,
                last,
                kind: PersistedFragmentKind::Archive(summary),
            });
        }
        let mut raw_query = self
            .conn
            .prepare(
                "SELECT DISTINCT date FROM minute_activity
                 WHERE date BETWEEN ?1 AND ?2 ORDER BY date",
            )
            .map_err(|e| e.to_string())?;
        let raw_dates: Vec<String> = raw_query
            .query_map(params![start, end], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for date in raw_dates {
            let day = self.raw_day(&date)?;
            let Some(first) = day.first_minute else {
                continue;
            };
            let last = day.last_minute.unwrap_or(first);
            fragments.push(PersistedDayFragment {
                first,
                last,
                kind: PersistedFragmentKind::Raw(day),
            });
        }
        fragments.sort_by_key(|fragment| (fragment.first, fragment.last));
        for pair in fragments.windows(2) {
            if pair[0].last >= pair[1].first {
                return Ok(None);
            }
        }
        let mut summary = ActivitySummary::new();
        let total = fragments.len();
        for (index, fragment) in fragments.into_iter().enumerate() {
            let is_last = index + 1 == total;
            match fragment.kind {
                PersistedFragmentKind::Archive(fragment) => {
                    summary.close_minute();
                    summary.merge_closed_from(&fragment);
                }
                PersistedFragmentKind::Raw(day) => {
                    summary.close_minute();
                    if is_last {
                        summary.merge_closed_from(&day.closed);
                        for row in &day.last_rows {
                            summary.push_ref(row);
                        }
                    } else {
                        let full = day.full_closed();
                        summary.merge_closed_from(&full);
                    }
                }
            }
        }
        Ok(Some(summary))
    }
pub(super)     fn append_pending(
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
pub(super)     fn visit_range(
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_persisted_base_hook_for_test(
        &self,
        hook: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        *self
            .persisted_base_hook
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = hook;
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
        self.raw_day_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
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
        self.raw_day_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        Ok(())
    }
    pub fn coverage_start(&self) -> Option<String> {
        crate::activity_archive::coverage_start(&self.conn)
            .ok()
            .flatten()
    }
}
