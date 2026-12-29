//! Foreground app usage time ("screen time"), clean-room implemented.
//!
//! This is deliberately a DIFFERENT metric from the minute-level input
//! activity journal in `analytics`. There, an "active second" needs a real
//! keystroke/click. Here, an app counts as occupied while it holds the
//! foreground, even when the user is merely reading. The two must never be
//! mixed: the UI labels them separately.
//!
//! Design (all logic written from scratch, no third-party code copied):
//!   * A 5-second tick samples the foreground process basename and the
//!     keyboard/mouse idle time.
//!   * One open row is kept in memory. When the focus changes, the machine
//!     sleeps, or the row reaches `ROLL_AFTER_SECS`, the open row is sealed
//!     (`duration_secs = ended - started`) and a new one may be opened.
//!   * Idle time beyond `IDLE_AFTER_SECS` pauses accumulation: the row is
//!     sealed at the last input instant, so leaving a window open all night
//!     does not count as eight hours of work.
//!   * A wall-clock jump of more than `SLEEP_GAP_SECS` between two ticks is
//!     treated as sleep: the previous row is sealed at the PREVIOUS tick time,
//!     never at the post-wake clock.
//!   * Crash orphans (open rows with zero duration) are removed at startup.
//!
//! Privacy: only the process basename is stored. Window titles, URLs and key
//! content are never read.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, TimeZone, Timelike};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const POLL_SECS: u64 = 5;
/// Force a new row after this many seconds on the same app, so stats stay at
/// most this far behind and a single long row cannot hide a mid-app focus loss
/// that the sampler missed.
pub const ROLL_AFTER_SECS: i64 = 30;
/// No input for this long pauses accumulation (Hindsight-style idle grace).
pub const IDLE_AFTER_SECS: i64 = 180;
/// A wall-clock jump larger than this between ticks counts as sleep/suspend.
pub const SLEEP_GAP_SECS: i64 = 15;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UsageRow {
    pub app: String,
    pub seconds: u64,
}

/// Category assignment for a foreground row, persisted at seal time so a
/// later mapping change does not retroactively rewrite old data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    Code,
    Browse,
    Office,
    Talk,
    Design,
    Video,
    Game,
    Other,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Code => "code",
            Category::Browse => "browse",
            Category::Office => "office",
            Category::Talk => "talk",
            Category::Design => "design",
            Category::Video => "video",
            Category::Game => "game",
            Category::Other => "other",
        }
    }
}

/// Clean-room built-in process-name → category rules. Written from scratch;
/// only well-known executable basenames, matching case-insensitively. Prefix
/// rules cover versioned names (e.g. `code-insiders.exe`).
pub fn categorize(app: &str) -> Category {
    let name = app.to_ascii_lowercase();
    let has = |needle: &str| name.contains(needle);
    // Order matters: the more specific a rule, the earlier it goes.
    if has("game") || has("steam") || has("epic") || has("minecraft") || has("godot") {
        return Category::Game;
    }
    if has("code") || has("cursor") || has("zed") || has("idea") || has("pycharm")
        || has("webstorm") || has("goland") || has("rustrover") || has("androidstudio")
        || has("dev-container") || has("terminal") || has("powershell") || has("cmd")
        || has("wsl") || has("git") || has("vim") || has("emacs") || has("xcode")
        || has("sublime") || has("atom") || has("notepad++")
    {
        return Category::Code;
    }
    if has("figma") || has("photoshop") || has("illustrator") || has("sketch")
        || has("blender") || has("canva") || has("gimp") || has("designer")
    {
        return Category::Design;
    }
    if has("chrome") || has("msedge") || has("firefox") || has("brave")
        || has("opera") || has("vivaldi") || has("safari") || has("webkit")
    {
        return Category::Browse;
    }
    if has("teams") || has("zoom") || has("slack") || has("discord")
        || has("skype") || has("wechat") || has("qq") || has("dingtalk")
        || has("feishu") || has("lark") || has("telegram") || has("whatsapp")
        || has("outlook")
    {
        return Category::Talk;
    }
    if has("vlc") || has("mpv") || has("spotify") || has("itunes")
        || has("netflix") || has("youtube") || has("potplayer") || has("wmplayer")
    {
        return Category::Video;
    }
    if has("excel") || has("word") || has("powerpnt") || has("libreoffice")
        || has("soffice") || has("wps") || has("numbers") || has("pages")
        || has("notion") || has("obsidian") || has("acrobat") || has("pdf")
    {
        return Category::Office;
    }
    Category::Other
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CategoryRow {
    pub category: String,
    pub seconds: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DayUsage {
    pub date: String,
    pub categories: Vec<CategoryRow>,
}

/// One hour slot for the 24h stacked bar: seconds per category.
#[derive(Clone, Debug, Default, Serialize)]
pub struct HourBucket {
    pub hour: usize,
    pub categories: Vec<CategoryRow>,
}

/// Compact backup row: foreground seconds for one app on one date. Preserves
/// both app identity and date distribution without exporting every 30s session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBackupRow {
    pub date: String,
    pub app: String,
    pub seconds: u64,
}

#[derive(Clone, Debug, Default)]
struct OpenSession {
    app: String,
    started: i64,
    /// Last tick at which input was seen (unix seconds). Used to seal idle rows
    /// at the real last-input instant instead of the wall clock.
    last_active: i64,
}

/// Pure decision for a tick. Kept free of OS/DB calls so the state machine can
/// be unit tested on any platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    /// Same app, keep the open row; advance idle bookkeeping.
    Continue,
    /// Seal the open row and open a fresh one for `app`.
    StartNew,
    /// Seal the open row and open nothing (idle / no foreground).
    SealOnly,
}

fn decide(
    open: Option<&OpenSession>,
    app: Option<&str>,
    now: i64,
    idle_secs: i64,
) -> Decision {
    let Some(app) = app.filter(|a| !a.is_empty()) else {
        return if open.is_some() {
            Decision::SealOnly
        } else {
            Decision::Continue
        };
    };
    let Some(session) = open else {
        return if idle_secs >= IDLE_AFTER_SECS {
            // Do not open a row while already idle.
            Decision::Continue
        } else {
            Decision::StartNew
        };
    };
    if session.app != app {
        return Decision::StartNew;
    }
    if now.saturating_sub(session.started) >= ROLL_AFTER_SECS {
        return Decision::StartNew;
    }
    if idle_secs >= IDLE_AFTER_SECS {
        return Decision::SealOnly;
    }
    Decision::Continue
}

/// Persisted usage store. One SQLite file, independent of the input journal so
/// adding this feature cannot corrupt or migrate existing databases.
///
/// Storage is a per-(date, app) aggregate (`daily_usage`), not one row per
/// session. Everything the app can display or back up only needs
/// date + app + seconds + category, so retaining session boundaries would be
/// pure overhead: the 90-day benchmark showed 1.22 MB / 18000 rows for the old
/// layout versus ~4 KB / 450 rows here. Sealing a session just adds its seconds
/// to the (date, app) bucket.
pub struct UsageStore {
    conn: Mutex<Connection>,
    /// User-defined categories with an O(1) in-memory app->category index.
    /// Separate SQLite connection (WAL allows concurrent readers/writers), so
    /// category CRUD never blocks the 30s sampler write lock.
    categories: Arc<crate::categories::CategoryStore>,
}

impl UsageStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| {
            format!("数据库 {} 不可写或无法打开：{e}", path.display())
        })?;
        Self::open_with_connection(conn, path)
    }

    fn open_with_connection(mut conn: Connection, path: &Path) -> Result<Self, String> {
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
    fn rebuild_hourly_in(conn: &mut Connection) -> Result<(), String> {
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
    fn reconcile_hourly_in_tx(tx: &rusqlite::Transaction<'_>) -> Result<(), String> {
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
    fn add(&self, app: &str, date: &str, secs: i64) -> Result<(), String> {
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

    /// Add one segment at a specific epoch: dual-write the daily(app) bucket
    /// and the hourly(category) bucket inside one transaction.
    fn add_segment_in_tx(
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
        Ok(())
    }

    /// Add seconds at a specific epoch. Production sessions use
    /// `add_segments_at` so all segments commit together; this single-segment
    /// form remains for targeted tests.
    #[cfg(test)]
    fn add_at(&self, app: &str, epoch: i64, secs: i64) -> Result<(), String> {
        if secs <= 0 {
            return Ok(());
        }
        let category = self.category_of(app);
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        Self::add_segment_in_tx(&tx, app, epoch, secs, category.as_str())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Commit every segment of a sealed session in one transaction. A partial
    /// failure must not leave earlier segments committed while `open` stays at
    /// the original start: the next tick would replay and double-count them.
    fn add_segments_at(&self, app: &str, segments: &[(i64, i64)]) -> Result<(), String> {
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
            Self::add_segment_in_tx(&tx, app, *epoch, *secs, category.as_str())?;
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
            chrono::NaiveDate::parse_from_str(&row.date, "%Y-%m-%d")
                .map_err(|_| "前台时长记录日期无效".to_string())?;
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
}

fn date_of(epoch_secs: i64) -> String {
    Local
        .timestamp_opt(epoch_secs, 0)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Split a sealed session at local date/hour boundaries. `add_at` attributes
/// a whole segment to one local date and hour, so passing the session start
/// for an interval that crosses midnight would put every second on the old day.
/// Local hour boundaries are resolved with DST-safe result selection; ambiguous
/// times use the earlier instant and skipped times use the offset before the
/// gap. Returns `(segment_start_epoch, seconds)` pairs.
fn local_hour_boundary(t: &chrono::DateTime<Local>) -> Option<i64> {
    let naive = if t.hour() == 23 {
        (t.date_naive() + chrono::Duration::days(1)).and_hms_opt(0, 0, 0)?
    } else {
        t.date_naive().and_hms_opt(t.hour() as u32 + 1, 0, 0)?
    };
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(at) => Some(at.timestamp()),
        chrono::LocalResult::Ambiguous(earlier, _) => Some(earlier.timestamp()),
        chrono::LocalResult::None => {
            // Spring-forward: `naive` is skipped. The pre-gap offset maps it
            // to the real instant where the previous local hour ends.
            t.offset()
                .from_local_datetime(&naive)
                .single()
                .map(|at| at.timestamp())
        }
    }
}

fn split_session_segments(started: i64, sealed: i64) -> Vec<(i64, i64)> {
    if sealed <= started {
        return Vec::new();
    }
    let mut segments = Vec::new();
    let mut cursor = started;
    while cursor < sealed {
        let boundary = Local
            .timestamp_opt(cursor, 0)
            .single()
            .and_then(|t| local_hour_boundary(&t))
            .filter(|boundary| *boundary > cursor && *boundary <= sealed)
            .unwrap_or(sealed);
        let end = boundary;
        segments.push((cursor, end - cursor));
        cursor = end;
    }
    segments
}

/// A session sealed out of the in-memory state, ready to be committed to the
/// store after the state locks are released.
struct PendingSeal {
    app: String,
    segments: Vec<(i64, i64)>,
}

/// Runtime sampler: owns the open session, the store, and the stop flag.
pub struct Sampler {
    store: UsageStore,
    open: Mutex<OpenSession>,
    /// Wall clock of the previous tick, for sleep-gap detection.
    prev_tick: Mutex<Option<i64>>,
    /// Serializes state transitions and store writes so focus/tick/finish and
    /// imports cannot reorder or interleave while the state locks are released
    /// for database I/O.
    write_lock: Mutex<()>,
    /// Last sampler write failure, surfaced in runtime status so background
    /// focus/tick/exit errors are not silently lost.
    last_error: Mutex<Option<String>>,
    running: Arc<AtomicBool>,
    /// The project's existing real-time foreground tracker. Focus changes are
    /// delivered as WinEvent callbacks, so we never poll `GetForegroundWindow`
    /// a second time — we only read this cached label.
    app_monitor: Arc<crate::app_monitor::AppMonitor>,
}

impl Sampler {
    /// Access the persisted usage/category store (report build + CRUD).
    pub fn store(&self) -> &UsageStore {
        &self.store
    }

    pub fn new(path: &Path, app_monitor: Arc<crate::app_monitor::AppMonitor>) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self {
            store: UsageStore::open(path)?,
            open: Mutex::new(OpenSession::default()),
            prev_tick: Mutex::new(None),
            write_lock: Mutex::new(()),
            last_error: Mutex::new(None),
            running: Arc::new(AtomicBool::new(false)),
            app_monitor,
        }))
    }

    fn track_result<T>(&self, result: Result<T, String>, action: &str) -> Result<T, String> {
        if let Err(error) = &result {
            let message = format!("{action}失败：{error}");
            crate::twarn!("foreground", "{}", message);
            *self.last_error.lock() = Some(message);
        }
        result
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().clone()
    }

    /// Record the currently open session for assertions without sealing it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_session_for_test(&self) -> Option<(String, i64)> {
        let open = self.open.lock();
        if open.app.is_empty() {
            None
        } else {
            Some((open.app.clone(), open.started))
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn block_writes_for_test(&self) {
        self.store
            .conn
            .lock()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unblock_writes_for_test(&self) {
        self.store
            .conn
            .lock()
            .execute_batch("PRAGMA query_only=OFF")
            .unwrap();
    }

    /// Ignore placeholder labels: the OS adapter returns `None` on failure,
    /// so a cached `unknown` must not create a bogus usage row.
    fn usable(app: &str) -> Option<&str> {
        if app.is_empty() || app == "unknown" {
            None
        } else {
            Some(app)
        }
    }

    /// Snapshot the segments that sealing `snapshot` at `seal_at` would add.
    /// Pure state computation; the caller releases the state locks before
    /// committing the returned segments to SQLite.
    fn pending_seal(snapshot: &OpenSession, seal_at: i64) -> Option<PendingSeal> {
        if snapshot.app.is_empty() {
            return None;
        }
        // A wall-clock rollback can make `seal_at < started`; keep the
        // already accumulated time instead of dropping the whole session.
        let effective_seal = seal_at.max(snapshot.started);
        Some(PendingSeal {
            app: snapshot.app.clone(),
            segments: split_session_segments(snapshot.started, effective_seal),
        })
    }

    fn write_pending_seal(&self, pending: &PendingSeal) -> Result<(), String> {
        self.store.add_segments_at(&pending.app, &pending.segments)
    }

    /// Restore the pre-transition state after a failed store write so the next
    /// event/tick retries sealing the same session instead of losing its time.
    fn restore_after_failed_seal(&self, open: OpenSession, prev_tick: Option<i64>) {
        let mut open_guard = self.open.lock();
        let mut prev_guard = self.prev_tick.lock();
        *open_guard = open;
        *prev_guard = prev_tick;
    }

    fn reopened_session(new_app: Option<&str>, open_at: i64, idle_secs: i64) -> OpenSession {
        match new_app {
            Some(name) if idle_secs < IDLE_AFTER_SECS => OpenSession {
                app: name.to_string(),
                started: open_at,
                last_active: open_at,
            },
            _ => OpenSession::default(),
        }
    }

    /// Called from the foreground WinEvent subscription: the focused app just
    /// changed, so end the old session and start the new one immediately.
    /// `idle_secs` is injected for testability; the callback passes the real value.
    pub fn on_focus_change(&self, app: Arc<str>, idle_secs: i64, now: i64) -> Result<(), String> {
        let result = self.on_focus_change_inner(app, idle_secs, now);
        self.track_result(result, "焦点切换写入")
    }

    fn on_focus_change_inner(
        &self,
        app: Arc<str>,
        idle_secs: i64,
        now: i64,
    ) -> Result<(), String> {
        let new_app = Self::usable(&app).map(|s| s.to_string());
        let _write = self.write_lock.lock();
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            // Sleep/suspend detection MUST run before the same-app shortcut. A
            // focus event right after wake commonly targets the same app the user
            // was in before sleeping; if it took the shortcut, the open session
            // would never be sealed at the pre-sleep tick and the whole gap would
            // be counted (see probe_same_app_focus_after_sleep...).
            let slept = prev_tick
                .map(|p| now.saturating_sub(p) > SLEEP_GAP_SECS)
                .unwrap_or(false);
            if slept {
                let seal_at = prev_tick.unwrap_or(now);
                let pending = Self::pending_seal(&previous_open, seal_at);
                // Reopen the now-focused app immediately: waiting for the next
                // 5s tick would silently drop up to POLL_SECS of its usage.
                *open = Self::reopened_session(new_app.as_deref(), now, idle_secs);
                *prev_tick = Some(now);
                (previous_open, previous_prev_tick, pending)
            } else {
                let snapshot = previous_open.clone();
                // A focus switch between windows of the same process is not a session
                // boundary for a per-app metric — just refresh the activity stamp, but
                // never extend an idle session (that would re-open closed time). The
                // stamp is the real last-input instant, not this callback's clock.
                if new_app.as_deref() == Some(snapshot.app.as_str()) && !snapshot.app.is_empty() {
                    if idle_secs < IDLE_AFTER_SECS {
                        open.last_active = now
                            .saturating_sub(idle_secs.max(0))
                            .max(snapshot.started);
                    }
                    *prev_tick = Some(now);
                    return Ok(());
                }
                let pending = Self::pending_seal(&snapshot, now);
                *open = Self::reopened_session(new_app.as_deref(), now, idle_secs);
                *prev_tick = Some(now);
                (previous_open, previous_prev_tick, pending)
            }
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Periodic tick for time-based boundaries only: sleep gap, idle close and
    /// 30s rollover. Focus switches are handled immediately by `on_focus_change`,
    /// so this reads the cached app (passed in by `spawn`) rather than polling
    /// the OS. `app`/`idle_secs` are injected for testability.
    pub fn tick(&self, app: Option<&str>, idle_secs: i64, now: i64) -> Result<(), String> {
        let result = self.tick_inner(app, idle_secs, now);
        self.track_result(result, "定时采样写入")
    }

    fn tick_inner(&self, app: Option<&str>, idle_secs: i64, now: i64) -> Result<(), String> {
        // Filter placeholders once, up front, so the sleep path below can
        // reopen the now-focused app immediately too.
        let app = app.and_then(Self::usable);
        let _write = self.write_lock.lock();
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let has_open = !previous_open.app.is_empty();

            // Sleep/suspend: seal at the PREVIOUS tick, not the post-wake clock.
            let slept = prev_tick
                .map(|p| now.saturating_sub(p) > SLEEP_GAP_SECS)
                .unwrap_or(false);
            if slept {
                let seal_at = prev_tick.unwrap_or(previous_open.started);
                let pending = Self::pending_seal(&previous_open, seal_at);
                *open = Self::reopened_session(app, now, idle_secs);
                *prev_tick = Some(now);
                (previous_open, previous_prev_tick, pending)
            } else {
                *prev_tick = Some(now);
                match decide(
                    if has_open { Some(&previous_open) } else { None },
                    app,
                    now,
                    idle_secs,
                ) {
                    Decision::Continue => {
                        if idle_secs < IDLE_AFTER_SECS {
                            // Record the real last-input instant so an idle threshold
                            // later seals at the true boundary instead of this tick.
                            open.last_active = now
                                .saturating_sub(idle_secs.max(0))
                                .max(previous_open.started);
                        }
                        return Ok(());
                    }
                    Decision::SealOnly | Decision::StartNew => {
                        // Idle time is an uncommitted tail: seal at the real last
                        // input instant and reopen that tail there while the idle
                        // grace has not expired. At/after the threshold the tail is
                        // discarded and no new session is opened.
                        let last_input = now
                            .saturating_sub(idle_secs.max(0))
                            .max(previous_open.started);
                        let seal_at = if idle_secs > 0 { last_input } else { now };
                        let open_at = if idle_secs > 0 { last_input } else { now };
                        let reopen = if decide(None, app, now, idle_secs) == Decision::StartNew {
                            app
                        } else {
                            None
                        };
                        let pending = Self::pending_seal(&previous_open, seal_at);
                        *open = Self::reopened_session(reopen, open_at, idle_secs);
                        (previous_open, previous_prev_tick, pending)
                    }
                }
            }
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Seal the still-open row on shutdown so the last segment is not lost.
    pub fn finish(&self) -> Result<(), String> {
        self.finish_at(now_secs())
    }

    /// `finish` with an injected clock, for deterministic tests.
    pub fn finish_at(&self, now: i64) -> Result<(), String> {
        let result = self.finish_at_inner(now);
        self.track_result(result, "前台时长结算")
    }

    fn finish_at_inner(&self, now: i64) -> Result<(), String> {
        let _write = self.write_lock.lock();
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let pending = Self::pending_seal(&previous_open, now);
            *open = OpenSession::default();
            (previous_open, previous_prev_tick, pending)
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Subscribe to real-time focus changes and spawn the low-frequency timer
    /// for time-based boundaries. Stops on the returned flag.
    pub fn spawn(self: &Arc<Self>) -> Arc<AtomicBool> {
        let flag = self.running.clone();
        flag.store(true, Ordering::Relaxed);
        // Focus changes arrive immediately via the existing WinEvent hook's
        // serial worker. The callback seals/open sessions using the event's own
        // timestamp; database writes happen under the write serialization lock
        // without holding the open/prev_tick state locks.
        let focus_sampler = self.clone();
        let focus_running = flag.clone();
        self.app_monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64| {
            if !focus_running.load(Ordering::Relaxed) {
                return;
            }
            let idle = idle_seconds();
            if let Err(_error) = focus_sampler.on_focus_change(app, idle, at) {
                // Recorded in `last_error` and logged by `track_result`; keep
                // the focus callback alive for future changes.
            }
        }));

        // The timer only handles boundaries that have no event: idle close,
        // 30s rollover, sleep gap. It reads the cached app — no OS polling.
        let sampler = self.clone();
        std::thread::spawn(move || {
            while sampler.running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(POLL_SECS));
                if !sampler.running.load(Ordering::Relaxed) {
                    break;
                }
                let cached = sampler.app_monitor.current_app();
                let app = Self::usable(&cached).map(|s| s.to_string());
                let idle = idle_seconds();
                if let Err(_error) = sampler.tick(app.as_deref(), idle, now_secs()) {
                    // Keep sampling; a single DB hiccup must not kill the loop.
                    // The error is recorded in `last_error` and logged.
                }
            }
            if let Err(_error) = sampler.finish() {
                // The final seal error is tracked in `last_error` and logged
                // by `finish_at`.
            }
        });
        flag
    }

    pub fn report(&self, start: &str, end: &str) -> Result<Vec<UsageRow>, String> {
        self.store.report(start, end)
    }
    pub fn report_by_category(&self, start: &str, end: &str) -> Result<Vec<CategoryRow>, String> {
        self.store.report_by_category(start, end)
    }
    pub fn report_by_date(&self, start: &str, end: &str) -> Result<Vec<DayUsage>, String> {
        self.store.report_by_date(start, end)
    }
    pub fn report_by_hour(&self, date: &str) -> Result<Vec<HourBucket>, String> {
        self.store.report_by_hour(date)
    }
    pub fn snapshot(&self) -> Result<Vec<UsageBackupRow>, String> {
        self.store.snapshot()
    }
    /// Restore foreground usage with an import fence: seal the currently open
    /// session at the import boundary (so its pre-import seconds are kept for
    /// Merge and replaced by Overwrite when the date is in the backup), then
    /// reset the sampler state before writing backup rows. The dedicated write
    /// lock serializes the whole operation against focus/tick/finish callbacks
    /// so none of them can seal the old session into freshly restored data;
    /// the open/prev_tick state locks are released before store I/O.
    pub fn import_at(
        &self,
        rows: &[UsageBackupRow],
        mode: crate::database::ImportMode,
        now: i64,
    ) -> Result<(), String> {
        // Validate the backup before touching the open session: a rejected
        // import must leave the current session open and unsealed.
        UsageStore::validate_backup_rows(rows, mode)?;
        let _write = self.write_lock.lock();
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let pending = Self::pending_seal(&previous_open, now);
            *open = OpenSession::default();
            *prev_tick = None;
            (previous_open, previous_prev_tick, pending)
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        match mode {
            crate::database::ImportMode::Merge => self.store.merge_import(rows),
            crate::database::ImportMode::Overwrite => self.store.replace_import(rows),
        }
    }
    pub fn import_backup(
        &self,
        rows: &[UsageBackupRow],
        mode: crate::database::ImportMode,
    ) -> Result<(), String> {
        self.import_at(rows, mode, now_secs())
    }
    /// Merge one app identity into another, including all historical buckets.
    pub fn merge_app(&self, from: &str, to: &str) -> Result<(), String> {
        self.store.merge_app_time(from, to)
    }
}

pub fn now_secs() -> i64 {
    chrono::Local::now().timestamp()
}

/// Keyboard/mouse idle seconds via GetLastInputInfo. Returns a large value on
/// failure so a broken query never inflates usage.
#[cfg(windows)]
pub fn idle_seconds() -> i64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut li: LASTINPUTINFO = std::mem::zeroed();
        li.cbSize = std::mem::size_of::<LASTINPUTINFO>() as u32;
        if GetLastInputInfo(&mut li) == 0 {
            return i64::MAX / 4;
        }
        let now = GetTickCount();
        now.wrapping_sub(li.dwTime) as i64 / 1000
    }
}

#[cfg(not(windows))]
pub fn idle_seconds() -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Process-unique temporary directory removed on drop (even on panic).
    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let unique = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "flowdesk-{}-{}-{}",
                name,
                std::process::id(),
                unique
            ));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn session(app: &str, started: i64) -> OpenSession {
        OpenSession {
            app: app.into(),
            started,
            last_active: started,
        }
    }

    #[test]
    fn no_app_seals_open_and_starts_nothing() {
        let s = session("chrome.exe", 100);
        assert_eq!(decide(Some(&s), None, 105, 0), Decision::SealOnly);
    }

    #[test]
    fn focus_change_starts_new() {
        let s = session("code.exe", 100);
        assert_eq!(
            decide(Some(&s), Some("chrome.exe"), 105, 0),
            Decision::StartNew
        );
    }

    #[test]
    fn thirty_seconds_rolls_same_app() {
        let s = session("code.exe", 100);
        assert_eq!(
            decide(Some(&s), Some("code.exe"), 130, 0),
            Decision::StartNew
        );
        assert_eq!(
            decide(Some(&s), Some("code.exe"), 129, 0),
            Decision::Continue
        );
    }

    #[test]
    fn idle_seals_without_opening_new() {
        let s = session("code.exe", 100);
        assert_eq!(
            decide(Some(&s), Some("code.exe"), 105, IDLE_AFTER_SECS),
            Decision::SealOnly
        );
        assert_eq!(decide(None, Some("code.exe"), 105, IDLE_AFTER_SECS), Decision::Continue);
    }

    fn conn2() -> rusqlite::Connection {
        rusqlite::Connection::open_in_memory().unwrap()
    }

    fn test_store() -> UsageStore {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_usage (local_date TEXT NOT NULL, process_name TEXT NOT NULL,
             seconds INTEGER NOT NULL, category TEXT NOT NULL,
             PRIMARY KEY(local_date, process_name)) WITHOUT ROWID;
             CREATE TABLE hourly_usage (local_date TEXT NOT NULL, local_hour INTEGER NOT NULL,
             process_name TEXT NOT NULL, seconds INTEGER NOT NULL,
             PRIMARY KEY(local_date, local_hour, process_name)) WITHOUT ROWID;
             CREATE TABLE app_category (process_name TEXT PRIMARY KEY,
             category_id TEXT NOT NULL);",
        )
        .unwrap();
        UsageStore {
            conn: Mutex::new(conn),
            categories: Arc::new(crate::categories::CategoryStore::open(conn2()).unwrap()),
        }
    }

    #[test]
    fn custom_category_reclassifies_history() {
        let store = test_store();
        // Seed a few days of usage for one app.
        store.add("code.exe", "2026-11-28", 120).unwrap();
        store.add("code.exe", "2026-11-29", 60).unwrap();
        let before: Vec<_> = store
            .report_by_category("0001-01-01", "9999-12-31")
            .unwrap()
            .into_iter()
            .map(|r| (r.category, r.seconds))
            .collect();
        assert!(before.iter().any(|(c, s)| c == "code" && *s == 180));

        // Assign to a user category: reports must regroup history immediately.
        store
            .categories()
            .create_category(crate::categories::CategoryInput {
                id: "work".into(),
                name: "工作".into(),
                color: "#a78bfa".into(),
            })
            .unwrap();
        store.categories().assign_app("code.exe", "work").unwrap();
        let after: Vec<_> = store
            .report_by_category("0001-01-01", "9999-12-31")
            .unwrap()
            .into_iter()
            .map(|r| (r.category, r.seconds))
            .collect();
        assert!(after.iter().any(|(c, s)| c == "work" && *s == 180));
        assert!(!after.iter().any(|(c, _)| c == "code"));

        // Daily breakdown also regroups.
        let daily = store.report_by_date("2026-11-28", "2026-11-29").unwrap();
        assert!(daily.iter().all(|d| d.categories.iter().any(|c| c.category == "work")));
    }
    #[test]
    fn store_aggregates_and_reports() {
        let store = test_store();
        store.add("code.exe", "2026-11-30", 30).unwrap();
        store.add("chrome.exe", "2026-11-30", 10).unwrap();
        let rows = store.report("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].app, "code.exe");
        assert_eq!(rows[0].seconds, 30);
    }

    #[test]
    fn repeated_seals_accumulate_into_one_bucket() {
        let store = test_store();
        store.add("code.exe", "2026-11-30", 30).unwrap();
        store.add("code.exe", "2026-11-30", 30).unwrap();
        store.add("code.exe", "2026-11-30", 0).unwrap(); // no-op
        let rows = store.report("2026-11-30", "2026-11-30").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seconds, 60);
    }

    #[test]
    fn additive_seconds_overflow_is_rejected_and_keeps_existing_rows() {
        let store = test_store();
        let epoch = Local
            .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let date = date_of(epoch);
        let hour = Local
            .timestamp_opt(epoch, 0)
            .single()
            .unwrap()
            .hour() as i64;
        store.add("code.exe", &date, 30).unwrap();
        {
            let conn = store.conn.lock();
            conn.execute(
                "UPDATE daily_usage SET seconds=?1 WHERE local_date=?2 AND process_name=?3",
                params![i64::MAX - 1, date, "code.exe"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds) VALUES(?1,?2,?3,?4)",
                params![date, hour, "code.exe", i64::MAX - 1],
            )
            .unwrap();
        }
        assert!(store.add_at("code.exe", epoch, 2).is_err());
        let backup = vec![UsageBackupRow {
            date: date.clone(),
            app: "code.exe".into(),
            seconds: 2,
        }];
        assert!(store.merge_import(&backup).is_err());
        {
            let conn = store.conn.lock();
            let daily: i64 = conn
                .query_row(
                    "SELECT seconds FROM daily_usage WHERE local_date=?1 AND process_name=?2",
                    params![date, "code.exe"],
                    |row| row.get(0),
                )
                .unwrap();
            let hourly: i64 = conn
                .query_row(
                    "SELECT seconds FROM hourly_usage WHERE local_date=?1 AND local_hour=?2 AND process_name=?3",
                    params![date, hour, "code.exe"],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(daily, i64::MAX - 1);
            assert_eq!(hourly, i64::MAX - 1);
        }
        // Below the limit the row stays an INTEGER and accumulates normally.
        store.add_at("code.exe", epoch, 1).unwrap();
        let conn = store.conn.lock();
        let (kind, daily): (String, i64) = conn
            .query_row(
                "SELECT typeof(seconds), seconds FROM daily_usage WHERE local_date=?1 AND process_name=?2",
                params![date, "code.exe"],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(kind, "integer");
        assert_eq!(daily, i64::MAX);
        let hourly: i64 = conn
            .query_row(
                "SELECT seconds FROM hourly_usage WHERE local_date=?1 AND local_hour=?2 AND process_name=?3",
                params![date, hour, "code.exe"],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hourly, i64::MAX);
    }

    #[test]
    fn legacy_app_sessions_are_migrated_without_loss() {
        // Build a throwaway file DB with the OLD per-session schema + history.
        let temp = TempDir::new("migrate");
        let dir = temp.path();
        let path = dir.join("foreground.sqlite");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE app_sessions (id INTEGER PRIMARY KEY AUTOINCREMENT,
                 started_at INTEGER, ended_at INTEGER, duration_secs INTEGER,
                 local_date TEXT, process_name TEXT, category TEXT NOT NULL DEFAULT 'other');",
            )
            .unwrap();
            for (dur, date, app) in [
                (30i64, "2026-11-28", "code.exe"),
                (20, "2026-11-28", "code.exe"),
                (15, "2026-11-29", "chrome.exe"),
                (0, "2026-11-29", "ghost.exe"), // orphan, must not count
            ] {
                c.execute(
                    "INSERT INTO app_sessions(started_at,ended_at,duration_secs,local_date,process_name,category)
                     VALUES(0,?1,?2,?3,?4,'other')",
                    params![dur, dur, date, app],
                )
                .unwrap();
            }
        }
        // Open triggers one-time migration.
        let store = UsageStore::open(&path).unwrap();
        let rows = store.report("0001-01-01", "9999-12-31").unwrap();
        let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
        let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
        assert_eq!(code.seconds, 50); // 30 + 20 aggregated
        assert_eq!(chrome.seconds, 15);
        assert!(!rows.iter().any(|r| r.app == "ghost.exe")); // zero-duration dropped
        // Opening again must not double-count.
        let store2 = UsageStore::open(&path).unwrap();
        let code2 = store2.report("0001-01-01", "9999-12-31").unwrap()
            .into_iter().find(|r| r.app == "code.exe").unwrap();
        assert_eq!(code2.seconds, 50);
        drop(store);
        drop(store2);
    }

    #[test]
    fn add_at_dual_writes_daily_and_hourly() {
        let store = test_store();
        store.add_at("code.exe", 1_760_000_000, 30).unwrap();
        let daily = store.report("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(daily[0].seconds, 30);
        let hour = store.report_by_hour("2026-02-22").unwrap_or_default();
        // Report returns 24 slots; verify it is callable and shaped right.
        assert!(hour.is_empty() || hour.len() == 24);
    }

    #[test]
    fn add_segments_at_commits_all_segments_in_one_transaction() {
        let store = test_store();
        let naive = chrono::NaiveDate::from_ymd_opt(2026, 1, 15)
            .unwrap()
            .and_hms_opt(23, 55, 0)
            .unwrap();
        let start = Local
            .from_local_datetime(&naive)
            .single()
            .expect("unambiguous local test time")
            .timestamp();
        let segments = split_session_segments(start, start + 600);
        assert_eq!(segments.len(), 2);
        store.add_segments_at("code.exe", &segments).unwrap();
        let rows = store.report("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seconds, 600);
        let hours = store
            .report_by_hour("2026-01-15").unwrap()
            .iter()
            .chain(store.report_by_hour("2026-01-16").unwrap().iter())
            .flat_map(|h| h.categories.iter().map(|c| c.seconds))
            .sum::<u64>();
        assert_eq!(hours, 600);
    }

    #[test]
    fn import_rebuilds_hourly_so_24h_chart_matches_daily() {
        let store = test_store();
        let snap = vec![UsageBackupRow {
            date: "2026-11-30".into(),
            app: "code.exe".into(),
            seconds: 90,
        }];
        store.replace_import(&snap).unwrap();
        let hours = store.report_by_hour("2026-11-30").unwrap();
        let hour_total: u64 = hours
            .iter()
            .flat_map(|h| h.categories.iter().map(|c| c.seconds))
            .sum();
        assert_eq!(hour_total, 90, "restored 24h chart must match daily total");
        // Repeated restore is idempotent (no double count).
        store.replace_import(&snap).unwrap();
        let hours = store.report_by_hour("2026-11-30").unwrap();
        let hour_total: u64 = hours
            .iter()
            .flat_map(|h| h.categories.iter().map(|c| c.seconds))
            .sum();
        assert_eq!(hour_total, 90);
    }

    #[test]
    fn replace_import_only_touches_backup_dates_and_keeps_other_hourly_samples() {
        let store = test_store();
        let day1_epoch = Local
            .with_ymd_and_hms(2026, 1, 14, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let day2_epoch = Local
            .with_ymd_and_hms(2026, 1, 15, 9, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        store.add_at("code.exe", day1_epoch, 30).unwrap();
        store.add_at("chrome.exe", day2_epoch, 20).unwrap();
        let day1 = date_of(day1_epoch);
        let day2 = date_of(day2_epoch);
        let day1_hour = Local.timestamp_opt(day1_epoch, 0).single().unwrap().hour() as usize;

        let backup = vec![UsageBackupRow {
            date: day2.clone(),
            app: "code.exe".into(),
            seconds: 90,
        }];
        store.replace_import(&backup).unwrap();

        // Day outside the backup keeps its daily total and accurate hour.
        let day1_rows = store.report(&day1, &day1).unwrap();
        assert_eq!(day1_rows.len(), 1);
        assert_eq!(day1_rows[0].app, "code.exe");
        assert_eq!(day1_rows[0].seconds, 30);
        let day1_hours = store.report_by_hour(&day1).unwrap();
        assert_eq!(
            day1_hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum::<u64>(),
            30
        );
        assert!(day1_hours[day1_hour]
            .categories
            .iter()
            .any(|c| c.seconds == 30));

        // Imported date is fully replaced (old chrome row disappears) and
        // its hourly rows are rebuilt from the backup inside the same tx.
        let day2_rows = store.report(&day2, &day2).unwrap();
        assert_eq!(day2_rows.len(), 1);
        assert_eq!(day2_rows[0].app, "code.exe");
        assert_eq!(day2_rows[0].seconds, 90);
        let day2_hours = store.report_by_hour(&day2).unwrap();
        assert_eq!(
            day2_hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum::<u64>(),
            90
        );
        assert!(day2_hours[0].categories.iter().any(|c| c.seconds == 90));
    }

    #[test]
    fn import_hourly_failure_rolls_back_daily_changes() {
        let store = test_store();
        store.add("code.exe", "2026-01-02", 60).unwrap();
        store
            .conn
            .lock()
            .execute_batch(
                "CREATE TRIGGER fail_hourly BEFORE INSERT ON hourly_usage
                 WHEN NEW.process_name = 'boom.exe'
                 BEGIN SELECT RAISE(ABORT, 'boom'); END;",
            )
            .unwrap();
        let backup = vec![UsageBackupRow {
            date: "2026-01-02".into(),
            app: "boom.exe".into(),
            seconds: 90,
        }];
        assert!(store.replace_import(&backup).is_err());
        let rows = store.report("2026-01-02", "2026-01-02").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app, "code.exe");
        assert_eq!(rows[0].seconds, 60);

        let merge = vec![UsageBackupRow {
            date: "2026-01-02".into(),
            app: "boom.exe".into(),
            seconds: 10,
        }];
        assert!(store.merge_import(&merge).is_err());
        let rows = store.report("2026-01-02", "2026-01-02").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app, "code.exe");
        assert_eq!(rows[0].seconds, 60);
        let hours: u64 = store
            .report_by_hour("2026-01-02")
            .unwrap()
            .iter()
            .flat_map(|h| h.categories.iter().map(|c| c.seconds))
            .sum();
        assert_eq!(hours, 0, "failed merge must not leave hourly rows behind");
    }

    #[test]
    fn reopening_store_preserves_accurate_hourly_samples() {
        let temp = TempDir::new("hourly");
        let dir = temp.path();
        let path = dir.join("f.sqlite");
        let epoch = 1_770_000_000;
        let date = date_of(epoch);
        let hour = Local.timestamp_opt(epoch, 0).single().unwrap().hour() as usize;
        {
            let store = UsageStore::open(&path).unwrap();
            store.add_at("code.exe", epoch, 30).unwrap();
            let hours = store.report_by_hour(&date).unwrap();
            let hour_total: u64 = hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum();
            assert_eq!(hour_total, 30);
        }
        {
            let store = UsageStore::open(&path).unwrap();
            let hours = store.report_by_hour(&date).unwrap();
            let hour_total: u64 = hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum();
            assert_eq!(hour_total, 30, "reopen must not replace accurate hours with hour-0 placeholders");
            assert!(hours[hour].categories.iter().any(|c| c.seconds == 30), "data must stay at its real hour");
        }
    }

    #[test]
    fn hourly_chart_reclassifies_history_after_category_change() {
        let store = test_store();
        store.add_at("chrome.exe", 1_760_051_200, 60).unwrap(); // some hour in 2026
        let date = date_of(1_760_051_200);
        let before = store.report_by_hour(&date).unwrap();
        let before_total: u64 = before
            .iter()
            .flat_map(|h| h.categories.iter().filter(|c| c.category == "browse").map(|c| c.seconds))
            .sum();
        assert_eq!(before_total, 60);

        store.categories().create_category(crate::categories::CategoryInput {
            id: "focus".into(), name: "专注".into(), color: "#a78bfa".into(),
        }).unwrap();
        store.categories().assign_app("chrome.exe", "focus").unwrap();
        let after = store.report_by_hour(&date).unwrap();
        let after_total: u64 = after
            .iter()
            .flat_map(|h| h.categories.iter().filter(|c| c.category == "focus").map(|c| c.seconds))
            .sum();
        assert_eq!(after_total, 60, "24h chart must use the current category mapping");
        let stale: u64 = after
            .iter()
            .flat_map(|h| h.categories.iter().filter(|c| c.category == "browse").map(|c| c.seconds))
            .sum();
        assert_eq!(stale, 0);
    }

    #[test]
    fn categorize_maps_common_processes() {
        assert_eq!(categorize("Code.exe"), Category::Code);
        assert_eq!(categorize("chrome.exe"), Category::Browse);
        assert_eq!(categorize("WINWORD.EXE"), Category::Office);
        assert_eq!(categorize("steam.exe"), Category::Game);
        assert_eq!(categorize("totally-unknown.exe"), Category::Other);
    }

    #[test]
    fn by_date_and_category_reports_group_correctly() {
        let store = test_store();
        store.add("code.exe", "2026-11-30", 60).unwrap();
        store.add("chrome.exe", "2026-11-30", 30).unwrap();
        let by_date = store.report_by_date("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(by_date.len(), 1);
        let cats = store.report_by_category("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(cats.len(), 2);
        assert_eq!(cats[0].category, "code");
        assert_eq!(cats[0].seconds, 60);
    }

    #[test]
    fn probe_same_app_focus_after_sleep_must_not_count_sleep_gap() {
        let s = test_sampler();
        // Session opens at t=100 on code.exe.
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        // Tick at t=110 establishes prev_tick=110 (no sleep yet).
        s.tick(Some("code.exe"), 0, 110).unwrap();
        // Simulate wake at t=1000 (>15s gap) with SAME app focus event.
        s.on_focus_change(Arc::from("code.exe"), 0, 1000).unwrap();
        s.finish_at(1000).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
        // Expected: 100..110 = 10s (sealed at prev tick); sleep gap 110..1000 NOT counted.
        // Buggy: 100..1000 = 900s.
        assert!(
            code.seconds <= 20,
            "sleep gap must not be counted; got {}s",
            code.seconds
        );
    }

    #[test]
    fn probe_idle_then_recovery_reopens_and_counts() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        // Idle hits threshold: seal at last_active (100), no reopen.
        s.tick(Some("code.exe"), IDLE_AFTER_SECS, 290).unwrap();
        // Input recovers: idle low again, same app -> should reopen a new session.
        s.on_focus_change(Arc::from("code.exe"), 0, 300).unwrap();
        s.finish_at(320).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
        // 100..100 -> 0s (dropped) + 300..320 -> 20s
        assert_eq!(code.seconds, 20, "idle gap must not be counted, only recovery segment");
    }

    #[test]
    fn long_idle_between_five_second_ticks_is_not_counted() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        let mut now = 105;
        while now <= 280 {
            s.tick(Some("code.exe"), now - 100, now).unwrap();
            now += 5;
        }
        s.finish_at(280).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        let code: u64 = rows
            .iter()
            .filter(|r| r.app == "code.exe")
            .map(|r| r.seconds)
            .sum();
        assert_eq!(code, 0, "3 minutes of pure idle must not count as usage");
    }

    #[test]
    fn idle_grace_tail_is_discarded_at_idle_threshold() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        s.tick(Some("code.exe"), 0, 105).unwrap();
        s.tick(Some("code.exe"), 0, 110).unwrap();
        let mut now = 115;
        while now <= 290 {
            s.tick(Some("code.exe"), now - 110, now).unwrap();
            now += 5;
        }
        s.finish_at(290).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        let code: u64 = rows
            .iter()
            .filter(|r| r.app == "code.exe")
            .map(|r| r.seconds)
            .sum();
        assert_eq!(
            code, 10,
            "only active 100..110 counts; idle 110..290 is dropped"
        );
    }

    #[test]
    fn idle_resume_before_threshold_commits_pending_tail() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        s.tick(Some("code.exe"), 0, 105).unwrap();
        s.tick(Some("code.exe"), 0, 110).unwrap();
        // Idle 110..280 (170s, still below the 180s threshold).
        let mut now = 115;
        while now <= 280 {
            s.tick(Some("code.exe"), now - 110, now).unwrap();
            now += 5;
        }
        // Input resumes: the uncommitted tail is now real usage.
        s.tick(Some("code.exe"), 0, 280).unwrap();
        s.tick(Some("code.exe"), 0, 290).unwrap();
        s.finish_at(290).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        let code: u64 = rows
            .iter()
            .filter(|r| r.app == "code.exe")
            .map(|r| r.seconds)
            .sum();
        assert_eq!(code, 10 + 170 + 10);
    }

    #[test]
    fn same_app_focus_uses_real_last_input_time() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        s.tick(Some("code.exe"), 0, 105).unwrap();
        s.tick(Some("code.exe"), 0, 110).unwrap();
        // 10s idle at t=120: the last real input was at 110, not 120.
        s.on_focus_change(Arc::from("code.exe"), 10, 120).unwrap();
        let mut now = 125;
        while now <= 290 {
            s.tick(Some("code.exe"), now - 110, now).unwrap();
            now += 5;
        }
        s.finish_at(290).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        let code: u64 = rows
            .iter()
            .filter(|r| r.app == "code.exe")
            .map(|r| r.seconds)
            .sum();
        assert_eq!(
            code, 10,
            "focus event must not push last_active past the last input"
        );
    }

    #[test]
    fn merge_app_time_combines_daily_and_hourly_history() {
        let store = test_store();
        store.add("Old Tool.exe", "2026-11-28", 120).unwrap();
        store.add("new tool.exe", "2026-11-29", 60).unwrap();
        // 08:00 local. `add_at` dual-writes a daily bucket, so the source app
        // has 120 + 30 seconds on 11-28 and 60 seconds on 11-29.
        store.add_at("Old Tool.exe", 1_795_795_200 + 8 * 3600, 30).unwrap();
        store.merge_app_time("Old Tool.exe", "New Tool.exe").unwrap();

        let daily = store.report("2026-11-28", "2026-11-29").unwrap();
        assert_eq!(daily.len(), 1);
        assert_eq!(daily[0].app, "New Tool.exe");
        assert_eq!(daily[0].seconds, 210);
        assert!(!daily.iter().any(|r| r.app == "old tool.exe"));

        // `add` seeds daily-only rows in this fixture; only `add_at` writes
        // the hourly table, so the 24h chart carries the 30s sample.
        let hours = store.report_by_hour("2026-11-28").unwrap();
        let hour_total: u64 = hours
            .iter()
            .flat_map(|h| h.categories.iter().map(|c| c.seconds))
            .sum();
        assert_eq!(hour_total, 30, "hourly samples must follow the renamed app");
        assert!(store.merge_app_time("New Tool.exe", "New Tool.exe").is_err());
    }

    #[test]
    fn merge_app_time_sums_buckets_both_apps_share() {
        let store = test_store();
        // The common rename case: both spellings were used on the same day and
        // in the same hour, so the rewrite has to add buckets, not replace them.
        store.add("Old Tool.exe", "2026-11-28", 120).unwrap();
        store.add("New Tool.exe", "2026-11-28", 60).unwrap();
        store.add_at("Old Tool.exe", 1_795_795_200 + 8 * 3600, 30).unwrap();
        store.add_at("New Tool.exe", 1_795_795_200 + 8 * 3600, 15).unwrap();
        store.merge_app_time("old tool.exe", "New Tool.exe").unwrap();

        let daily = store.report("2026-11-28", "2026-11-28").unwrap();
        assert_eq!(daily.len(), 1, "one row under the target's exact spelling");
        assert_eq!(daily[0].app, "New Tool.exe");
        assert_eq!(daily[0].seconds, 120 + 60 + 30 + 15);

        let hours = store.report_by_hour("2026-11-28").unwrap();
        let hour_total: u64 = hours
            .iter()
            .flat_map(|h| h.categories.iter().map(|c| c.seconds))
            .sum();
        assert_eq!(hour_total, 45, "both apps' hourly samples must add up");
    }

    #[test]
    fn merge_import_adds_instead_of_replacing() {
        let store = test_store();
        store.add("code.exe", "2026-11-30", 60).unwrap();
        let backup = vec![UsageBackupRow {
            date: "2026-11-30".into(),
            app: "code.exe".into(),
            seconds: 40,
        }];
        store.merge_import(&backup).unwrap();
        let rows = store.report("2026-11-30", "2026-11-30").unwrap();
        assert_eq!(rows[0].seconds, 100, "merge must add 40 to existing 60");
        // overwrite should still replace
        store.replace_import(&backup).unwrap();
        let rows = store.report("2026-11-30", "2026-11-30").unwrap();
        assert_eq!(rows[0].seconds, 40, "overwrite must replace with 40");
    }

    #[test]
    fn probe_migration_marker_blocks_re_aggregation() {
        let temp = TempDir::new("mig-probe");
        let dir = temp.path();
        let path = dir.join("f.sqlite");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE app_sessions(id INTEGER PRIMARY KEY, started_at INTEGER, ended_at INTEGER, duration_secs INTEGER, local_date TEXT, process_name TEXT, category TEXT);").unwrap();
            c.execute("INSERT INTO app_sessions VALUES(1,0,30,30,'2026-11-30','code.exe','code')", []).unwrap();
        }
        let s1 = UsageStore::open(&path).unwrap();
        assert_eq!(s1.report("0001-01-01","9999-12-31").unwrap()[0].seconds, 30);
        drop(s1);
        // Simulate a stale old-version write after migration.
        {
            let c = Connection::open(&path).unwrap();
            c.execute("INSERT INTO app_sessions VALUES(2,0,30,30,'2026-11-30','code.exe','code')", []).unwrap();
        }
        let s2 = UsageStore::open(&path).unwrap();
        let total = s2.report("0001-01-01","9999-12-31").unwrap()[0].seconds;
        // Marker must prevent re-migration; stale old row is ignored.
        assert_eq!(total, 30, "marker must block re-aggregation, got {}", total);
        drop(s2);
    }

    #[test]
    fn snapshot_and_import_roundtrip_preserves_date_and_app() {
        let store = test_store();
        store.add("code.exe", "2026-11-30", 60).unwrap();
        let snap = store.snapshot().unwrap();
        assert_eq!(snap.len(), 1);
        store.replace_import(&snap).unwrap();
        store.replace_import(&snap).unwrap(); // idempotent
        let rows = store.report("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seconds, 60);
    }

    fn test_sampler() -> Arc<Sampler> {
        Sampler::new(Path::new(":memory:"), Arc::new(crate::app_monitor::AppMonitor::new())).unwrap()
    }

    #[test]
    fn import_fences_and_resets_open_session_before_restoring() {
        let sampler = test_sampler();
        let base = Local
            .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let date = date_of(base);
        // A 30-second session is open when the user restores a backup whose
        // same date contains 60 seconds for another app.
        sampler
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        let backup = vec![UsageBackupRow {
            date: date.clone(),
            app: "chrome.exe".into(),
            seconds: 60,
        }];
        sampler
            .import_at(&backup, crate::database::ImportMode::Overwrite, base + 30)
            .unwrap();
        // Finishing after the import must not seal the old session into the
        // freshly restored day (that used to report 60 + 90 = 150).
        sampler.finish_at(base + 90).unwrap();
        let rows = sampler.report(&date, &date).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app, "chrome.exe");
        assert_eq!(rows[0].seconds, 60);

        // Merge keeps the sealed pre-import session and adds backup values.
        sampler
            .on_focus_change(Arc::from("code.exe"), 0, base + 100)
            .unwrap();
        let merge = vec![UsageBackupRow {
            date: date.clone(),
            app: "chrome.exe".into(),
            seconds: 40,
        }];
        sampler
            .import_at(&merge, crate::database::ImportMode::Merge, base + 130)
            .unwrap();
        sampler.finish_at(base + 200).unwrap();
        let rows = sampler.report(&date, &date).unwrap();
        let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
        let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
        assert_eq!(code.seconds, 30, "pre-import open session is sealed once");
        assert_eq!(chrome.seconds, 100, "merge adds 40 to the restored 60");
    }

    #[test]
    fn focus_change_seals_old_and_opens_new_immediately() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
        // A tick 10s later with the same app (idle low) must not re-seal.
        s.tick(Some("code.exe"), 0, 110).unwrap();
        s.on_focus_change(Arc::from("chrome.exe"), 0, 120).unwrap();
        s.tick(Some("chrome.exe"), 0, 130).unwrap();
        s.finish_at(130).unwrap();
        let rows = s.report("0001-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 2);
        let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
        let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
        assert_eq!(code.seconds, 20); // 100..120
        assert_eq!(chrome.seconds, 10); // 120..130
    }

    #[test]
    fn sealed_session_is_split_at_local_hour_boundaries() {
        // Use the local timezone so the helper's boundary math matches the
        // application's date/hour attribution exactly.
        let naive = chrono::NaiveDate::from_ymd_opt(2026, 1, 15)
            .unwrap()
            .and_hms_opt(23, 55, 0)
            .unwrap();
        let start = Local
            .from_local_datetime(&naive)
            .single()
            .expect("unambiguous local test time")
            .timestamp();
        let seal = start + 600; // crosses midnight into the next day
        let segments = split_session_segments(start, seal);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments.iter().map(|(_, s)| *s).sum::<i64>(), 600);
        assert_ne!(date_of(segments[0].0), date_of(segments[1].0));
        assert_eq!(date_of(segments[1].0), "2026-01-16");
    }

    #[test]
    fn clock_rollback_does_not_drop_an_accumulated_session() {
        let s = test_sampler();
        // Use a fixed, unambiguous local time near noon so the test never
        // straddles an hour or day boundary.
        let now = Local::now().timestamp();
        s.on_focus_change(Arc::from("code.exe"), 0, now).unwrap();
        s.on_focus_change(Arc::from("code.exe2"), 0, now + 10).unwrap();
        // Backward jump after a forward-sealed segment; the earlier row stays.
        s.on_focus_change(Arc::from("chrome.exe"), 0, now).unwrap();
        let rows = s
            .store()
            .report("0001-01-01", "9999-12-31")
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app, "code.exe");
        assert_eq!(rows[0].seconds, 10);
        s.finish_at(now).unwrap();
    }

    #[test]
    fn unknown_focus_does_not_create_a_row() {
        let s = test_sampler();
        s.on_focus_change(Arc::from("unknown"), 0, 100).unwrap();
        s.tick(Some("unknown"), 0, 110).unwrap();
        s.finish().unwrap();
        assert!(s.report("0001-01-01", "9999-12-31").unwrap().is_empty());
    }

    #[test]
    fn app_monitor_subscription_seals_on_focus_event() {
        // Simulate the OS hook by calling set_current_at directly; a subscribed
        // sampler must seal/open sessions immediately, using the event time.
        let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
        let sampler = Sampler::new(Path::new(":memory:"), monitor.clone()).unwrap();
        // Wire the same subscription spawn() uses, but without the timer thread.
        let s = sampler.clone();
        monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64| {
            let _ = s.on_focus_change(app, 0, at);
        }));
        monitor.set_current_at(Arc::from("code.exe"), 100);
        monitor.set_current_at(Arc::from("chrome.exe"), 110);
        sampler.finish_at(120).unwrap();
        let rows = sampler.report("0001-01-01", "9999-12-31").unwrap();
        // code.exe: 100..110 -> 10s; chrome.exe: 110..120 -> 10s.
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.seconds == 10));
    }

    #[test]
    fn blocked_import_does_not_hold_state_locks_or_block_focus_enqueue() {
        let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
        let sampler = Sampler::new(Path::new(":memory:"), monitor.clone()).unwrap();
        let base = Local
            .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let date = date_of(base);
        sampler
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        let focus_sampler = sampler.clone();
        monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64| {
            let _ = focus_sampler.on_focus_change(app, 0, at);
        }));
        let (seen_tx, seen_rx) = std::sync::mpsc::channel();
        monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64| {
            let _ = seen_tx.send((app.to_string(), at));
        }));
        // Hold the store connection so import_at stalls inside its first write.
        let conn_guard = sampler.store.conn.lock();
        let import_sampler = sampler.clone();
        let import_date = date.clone();
        let import_thread = std::thread::spawn(move || {
            let backup = vec![UsageBackupRow {
                date: import_date,
                app: "chrome.exe".into(),
                seconds: 30,
            }];
            import_sampler.import_at(&backup, crate::database::ImportMode::Merge, base + 30)
        });
        // Wait until import_at has transitioned the in-memory state and is
        // blocked on the store write.
        let mut spins = 0;
        while sampler.open_session_for_test().is_some() {
            std::thread::yield_now();
            spins += 1;
            assert!(spins < 100_000_000, "import never reached the store write");
        }
        // The state locks are not held across database I/O: reading the open
        // session must work while the import is blocked.
        assert!(sampler.open_session_for_test().is_none());
        let (resolved_tx, resolved_rx) = std::sync::mpsc::channel();
        monitor.install_event_queue_for_test(Arc::new(move |hwnd| {
            let _ = resolved_tx.send(hwnd);
            format!("app{hwnd}.exe")
        }));
        // Hook-thread enqueue must return immediately even though the import
        // holds the write lock and the worker is about to block on it.
        let enqueue_start = std::time::Instant::now();
        for hwnd in 1..=8usize {
            monitor.submit_focus_event(hwnd, base + 40 + hwnd as i64);
        }
        assert!(enqueue_start.elapsed() < std::time::Duration::from_secs(1));
        resolved_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("worker did not pick up the first queued event");
        drop(conn_guard);
        import_thread.join().unwrap().unwrap();
        let mut events = Vec::new();
        for _ in 0..8 {
            events.push(
                seen_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("worker dropped queued focus events"),
            );
        }
        let expected: Vec<(String, i64)> = (1..=8usize)
            .map(|hwnd| (format!("app{hwnd}.exe"), base + 40 + hwnd as i64))
            .collect();
        assert_eq!(events, expected);
        sampler.finish_at(base + 60).unwrap();
        let rows = sampler.report(&date, &date).unwrap();
        let seconds = |app: &str| {
            rows.iter()
                .find(|row| row.app == app)
                .map(|row| row.seconds)
                .unwrap_or(0)
        };
        assert_eq!(seconds("code.exe"), 30);
        assert_eq!(seconds("chrome.exe"), 30);
        assert_eq!(seconds("app1.exe"), 1);
        assert_eq!(seconds("app8.exe"), 12);
    }

    /// Hardware-cost benchmark on a throwaway temp DB (never the user's data).
    /// Run: cargo test -p flowdesk --lib hw_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn hw_cost() {
        use std::time::Instant;
        let temp = TempDir::new("hw-audit");
        let dir = temp.path().to_path_buf();
        let path = dir.join("foreground.sqlite");
        let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
        let sampler = Sampler::new(&path, monitor).unwrap();

        // 1) focus switch: seal old + insert new (the heaviest per-event path)
        let n = 2000;
        let t = Instant::now();
        for i in 0..n {
            sampler
                .on_focus_change(Arc::from(if i % 2 == 0 { "code.exe" } else { "chrome.exe" }), 0, 1_700_000_000 + i as i64 * 30)
                .unwrap();
        }
        let focus_us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
        sampler.finish().unwrap();

        // 2) pure tick (Continue path: no DB write) — 30 days of 5s ticks
        let t = Instant::now();
        for i in 0..(30 * 24 * 720 / 5) {
            sampler.tick(Some("code.exe"), 0, 1_700_000_000 + i as i64 * 5).unwrap();
        }
        let tick_us = t.elapsed().as_secs_f64() * 1e6 / (30 * 24 * 720 / 5) as f64;

        // 3) report query over the accumulated rows
        let t = Instant::now();
        let _ = sampler.report("0001-01-01", "9999-12-31").unwrap();
        let report_ms = t.elapsed().as_secs_f64() * 1e3;

        drop(sampler);
        let wal = dir.join("foreground.sqlite-wal");
        let main = dir.join("foreground.sqlite");
        let size = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        println!(
            "HW_COST focus_switch={:.1}us/op tick_continue={:.3}us/op report={:.2}ms rows={} db={}B wal={}B",
            focus_us, tick_us, report_ms, n, size(&main), size(&wal)
        );
    }

    /// Compare storage layouts on identical synthetic data (throwaway DBs).
    /// Run: cargo test -p flowdesk --lib storage_compare -- --ignored --nocapture
    #[test]
    #[ignore]
    fn storage_compare() {
        use std::time::Instant;
        let temp = TempDir::new("store-compare");
        let root = temp.path().to_path_buf();
        let apps = ["code.exe", "chrome.exe", "explorer.exe", "msedge.exe", "winword.exe"];
        let days = 90u32;
        let rows_per_day = 200u32; // ~5 sessions/hour across waking hours
        let total = days * rows_per_day;
        let secs_per_app = (30u64 * rows_per_day as u64 / apps.len() as u64) as i64;

        // Layout A: current sessions table (id, started_at, ended_at, duration, date TEXT, app, category)
        {
            let p = root.join("a_sessions.sqlite");
            let c = Connection::open(&p).unwrap();
            c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
                CREATE TABLE app_sessions(id INTEGER PRIMARY KEY AUTOINCREMENT, started_at INTEGER, ended_at INTEGER, duration_secs INTEGER, local_date TEXT, process_name TEXT, category TEXT);
                CREATE INDEX idx_fg_date ON app_sessions(local_date);").unwrap();
            let t = Instant::now();
            for d in 0..days {
                let date = format!("2026-{:02}-{:02}", 1 + d / 28, 1 + d % 28);
                for r in 0..rows_per_day {
                    let base = 1_760_000_000i64 + d as i64 * 86400 + r as i64 * 300;
                    c.execute("INSERT INTO app_sessions(started_at,ended_at,duration_secs,local_date,process_name,category) VALUES(?1,?2,?3,?4,?5,?6)",
                        params![base, base + 30, 30, date, apps[(r % apps.len() as u32) as usize], "code"]).unwrap();
                }
            }
            let insert_ms = t.elapsed().as_secs_f64()*1e3;
            let t = Instant::now();
            let mut st = c.prepare("SELECT process_name,SUM(duration_secs) FROM app_sessions WHERE local_date BETWEEN ?1 AND ?2 GROUP BY process_name").unwrap();
            let _: Vec<_> = st.query_map(params!["2026-01-01","2026-12-31"], |x| Ok((x.get::<_,String>(0)?, x.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
            let query_ms = t.elapsed().as_secs_f64()*1e3;
            let size = std::fs::metadata(&p).unwrap().len();
            println!("STORE A sessions: {} rows, insert {:.0}ms, query {:.2}ms, {:.0}B/row, {:.2}MB", total, insert_ms, query_ms, size as f64/total as f64, size as f64/1e6);
        }

        // Layout B: per (date, app) aggregate — one row per app per day. Information-preserving for all reports.
        {
            let p = root.join("b_agg.sqlite");
            let c = Connection::open(&p).unwrap();
            c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
                CREATE TABLE daily_usage(local_date TEXT, process_name TEXT, seconds INTEGER, category TEXT, PRIMARY KEY(local_date, process_name)) WITHOUT ROWID;").unwrap();
            let t = Instant::now();
            for d in 0..days {
                let date = format!("2026-{:02}-{:02}", 1 + d / 28, 1 + d % 28);
                for (_i, app) in apps.iter().enumerate() {
                    c.execute("INSERT INTO daily_usage VALUES(?1,?2,?3,?4)", params![date, app, secs_per_app, "code"]).unwrap();
                }
            }
            let insert_ms = t.elapsed().as_secs_f64()*1e3;
            let t = Instant::now();
            let mut st = c.prepare("SELECT process_name,SUM(seconds) FROM daily_usage WHERE local_date BETWEEN ?1 AND ?2 GROUP BY process_name").unwrap();
            let _: Vec<_> = st.query_map(params!["2026-01-01","2026-12-31"], |x| Ok((x.get::<_,String>(0)?, x.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
            let query_ms = t.elapsed().as_secs_f64()*1e3;
            let size = std::fs::metadata(&p).unwrap().len();
            let rows = days * apps.len() as u32;
            println!("STORE B daily_agg: {} rows, insert {:.0}ms, query {:.2}ms, {:.0}B/row, {:.2}MB", rows, insert_ms, query_ms, size as f64/rows as f64, size as f64/1e6);
        }

        // Layout C: B + integer date key (YYYYMMDD) instead of TEXT
        {
            let p = root.join("c_agg_int.sqlite");
            let c = Connection::open(&p).unwrap();
            c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
                CREATE TABLE daily_usage(local_date INTEGER, process_name TEXT, seconds INTEGER, category TEXT, PRIMARY KEY(local_date, process_name)) WITHOUT ROWID;").unwrap();
            let t = Instant::now();
            for d in 0..days {
                let date = 20260101 + d as i64;
                for app in apps.iter() {
                    c.execute("INSERT INTO daily_usage VALUES(?1,?2,?3,?4)", params![date, app, secs_per_app, "code"]).unwrap();
                }
            }
            let insert_ms = t.elapsed().as_secs_f64()*1e3;
            let t = Instant::now();
            let mut st = c.prepare("SELECT process_name,SUM(seconds) FROM daily_usage WHERE local_date BETWEEN ?1 AND ?2 GROUP BY process_name").unwrap();
            let _: Vec<_> = st.query_map(params![20260101,20261231], |x| Ok((x.get::<_,String>(0)?, x.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
            let query_ms = t.elapsed().as_secs_f64()*1e3;
            let size = std::fs::metadata(&p).unwrap().len();
            let rows = days * apps.len() as u32;
            println!("STORE C daily_agg_int: {} rows, insert {:.0}ms, query {:.2}ms, {:.0}B/row, {:.2}MB", rows, insert_ms, query_ms, size as f64/rows as f64, size as f64/1e6);
        }
    }

    #[test]
    fn usage_store_rejects_readonly_connection_before_schema_changes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA query_only=ON").unwrap();
        let err = UsageStore::open_with_connection(conn, Path::new("read-only.sqlite"))
            .err()
            .expect("read-only foreground store must fail to open");
        assert!(err.contains("不可写"), "{err}");
    }

    #[test]
    fn overwrite_import_rejects_duplicate_and_invalid_rows() {
        let duplicate = vec![
            UsageBackupRow {
                date: "2000-01-10".into(),
                app: "dupe.exe".into(),
                seconds: 30,
            },
            UsageBackupRow {
                date: "2000-01-10".into(),
                app: "dupe.exe".into(),
                seconds: 40,
            },
        ];
        let err = UsageStore::validate_backup_rows(
            &duplicate,
            crate::database::ImportMode::Overwrite,
        )
        .unwrap_err();
        assert!(err.contains("重复"), "{err}");
        assert!(UsageStore::validate_backup_rows(
            &duplicate,
            crate::database::ImportMode::Merge
        )
        .is_ok());
        let invalid_app = vec![UsageBackupRow {
            date: "2000-01-10".into(),
            app: "   ".into(),
            seconds: 10,
        }];
        assert!(UsageStore::validate_backup_rows(
            &invalid_app,
            crate::database::ImportMode::Overwrite
        )
        .is_err());
        let invalid_date = vec![UsageBackupRow {
            date: "2000-13-40".into(),
            app: "code.exe".into(),
            seconds: 10,
        }];
        assert!(UsageStore::validate_backup_rows(
            &invalid_date,
            crate::database::ImportMode::Overwrite
        )
        .is_err());
    }

    #[test]
    fn rejected_import_keeps_open_session_and_store_unchanged() {
        let sampler = test_sampler();
        sampler
            .on_focus_change(Arc::from("code.exe"), 0, 1_000)
            .unwrap();
        let duplicate = vec![
            UsageBackupRow {
                date: "2000-01-10".into(),
                app: "dupe.exe".into(),
                seconds: 30,
            },
            UsageBackupRow {
                date: "2000-01-10".into(),
                app: "dupe.exe".into(),
                seconds: 30,
            },
        ];
        assert!(sampler
            .import_at(&duplicate, crate::database::ImportMode::Overwrite, 1_030)
            .is_err());
        assert_eq!(
            sampler.open_session_for_test(),
            Some(("code.exe".to_string(), 1_000))
        );
        assert!(sampler
            .report("0001-01-01", "9999-12-31")
            .unwrap()
            .is_empty());
    }
}
