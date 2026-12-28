//! Network traffic statistics (upload/download), inspired by TrafficMonitor's
//! approach but written from scratch for FlowDesk.
//!
//! Windows does not expose a per-byte event for network traffic, so the only
//! way to measure it is to poll the OS interface counters (64-bit cumulative
//! octet counts) and integrate the deltas. This module:
//!
//!   * reads cumulative counters via the IP Helper API (`GetIfTable2` /
//!     `MIB_IF_ROW2`), skipping NDIS filter rows that mirror another
//!     adapter's counters and the software loopback;
//!   * samples every 5 s while no window is visible (one low-frequency
//!     sampler thread, matching the foreground-time sampler), and every 1 s
//!     only while a visible UI is subscribed to live speeds;
//!   * keeps an in-memory today total and writes one aggregate row per local
//!     date (upload/download bytes) into `network.sqlite` every 30 s when
//!     dirty, on pause, and on exit;
//!   * never stores URLs, domains, packet contents, addresses, or per-process
//!     traffic. The adapter picker only sees interface names held in memory;
//!     the chosen adapter is remembered by its GUID in `network-settings.json`.
//!
//! The selected adapter is one of:
//!   * `auto` — the hardware adapter with the largest cumulative traffic,
//!     re-evaluated when the current adapter stays idle for 30 s and another
//!     adapter has moved more bytes;
//!   * `all` — every connected (operational) adapter, excluding filter rows
//!     and loopback. VPN/tunnel adapters can overlap physical counters, so
//!     this mode may double-count tunnelled bytes;
//!   * `specific` — one adapter identified by its stable interface GUID.
//!
//! The pure `TrafficEngine` has no OS or clock dependencies, so accumulation,
//! counter-reset handling, auto-selection and day rollover are unit tested
//! without touching real network traffic.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use parking_lot::{Condvar, Mutex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// Tray-mode cadence: one counter read every 5 s.
pub const SLOW_SAMPLE_MS: u64 = 5_000;
/// Live cadence while a visible window is subscribed to network speeds.
pub const FAST_SAMPLE_MS: u64 = 1_000;
/// Periodic persistence interval while new traffic has not been flushed.
pub const FLUSH_INTERVAL_MS: u64 = 30_000;
/// Gaps longer than this are treated as sleep/resume: deltas still count
/// toward the day total, but the instantaneous rate is reported as zero.
pub const MAX_RATE_GAP_MS: u64 = 60_000;
/// Auto-selection re-evaluates an idle adapter after this long.
pub const AUTO_RESELECT_MS: u64 = 30_000;
/// Ignore rate spikes from near-simultaneous samples (e.g. a manual flush
/// immediately followed by a tick).
const MIN_RATE_ELAPSED_MS: u64 = 50;

/// One local day's aggregate upload/download bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyTraffic {
    pub date: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
}

/// Wire/storage form of the adapter selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSelection {
    /// `auto`, `all`, or `specific`.
    pub mode: String,
    /// Interface GUID when `mode` is `specific`.
    #[serde(default)]
    pub adapter: Option<String>,
}
impl Default for NetworkSelection {
    fn default() -> Self {
        Self {
            mode: "auto".into(),
            adapter: None,
        }
    }
}

/// Validated adapter selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    Auto,
    All,
    Specific(String),
}

impl SelectionMode {
    pub fn parse(mode: &str, adapter: Option<&str>) -> Result<Self, String> {
        match mode.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "all" => Ok(Self::All),
            "specific" => match adapter.map(str::trim).filter(|s| !s.is_empty()) {
                Some(id) if id.len() <= 128 => Ok(Self::Specific(id.to_string())),
                Some(_) => Err("网卡标识过长".into()),
                None => Err("选择指定网卡时必须提供网卡标识".into()),
            },
            _ => Err(format!("未知的网络接口选择模式：{mode}")),
        }
    }

    pub fn to_selection(&self) -> NetworkSelection {
        match self {
            Self::Auto => NetworkSelection {
                mode: "auto".into(),
                adapter: None,
            },
            Self::All => NetworkSelection {
                mode: "all".into(),
                adapter: None,
            },
            Self::Specific(id) => NetworkSelection {
                mode: "specific".into(),
                adapter: Some(id.clone()),
            },
        }
    }
}

/// One raw counter reading per interface. `in_octets` is received (download),
/// `out_octets` is sent (upload).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InterfaceSample {
    pub id: String,
    pub name: String,
    pub description: String,
    pub if_type: u32,
    pub is_up: bool,
    pub is_hardware: bool,
    pub link_speed_bps: u64,
    pub in_octets: u64,
    pub out_octets: u64,
}

/// Interface reading plus the rate derived from the previous tick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkInterface {
    pub id: String,
    pub name: String,
    pub description: String,
    pub if_type: u32,
    pub is_up: bool,
    pub is_hardware: bool,
    pub link_speed_bps: u64,
    pub in_octets: u64,
    pub out_octets: u64,
    pub down_bytes_per_sec: u64,
    pub up_bytes_per_sec: u64,
}

/// Live speed snapshot pushed to visible windows (`network-live` event).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkLive {
    pub up_bytes_per_sec: u64,
    pub down_bytes_per_sec: u64,
    pub today_date: String,
    pub today_up_bytes: u64,
    pub today_down_bytes: u64,
    pub at_ms: i64,
    pub paused: bool,
    pub enabled: bool,
    pub sampling: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MonthTraffic {
    pub month: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrafficTotals {
    pub up_bytes: u64,
    pub down_bytes: u64,
}

/// Report sent to the UI and (optionally) the local HTTP API.
#[derive(Clone, Debug, Serialize)]
pub struct NetworkReport {
    pub start: String,
    pub end: String,
    pub days: Vec<DailyTraffic>,
    pub range_up_bytes: u64,
    pub range_down_bytes: u64,
    pub today: DailyTraffic,
    pub month: MonthTraffic,
    pub total: TrafficTotals,
    pub interfaces: Vec<NetworkInterface>,
    pub selection: NetworkSelection,
    pub live: NetworkLive,
    pub enabled: bool,
    pub sampling: bool,
    pub paused: bool,
}

/// Validate backup/import rows before any write happens.
pub fn validate_backup_rows(rows: &[DailyTraffic]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        chrono::NaiveDate::parse_from_str(&row.date, "%Y-%m-%d")
            .map_err(|_| format!("网络流量记录日期无效：{}", row.date))?;
        if row.date.len() != 10 {
            return Err(format!("网络流量记录日期无效：{}", row.date));
        }
        if row.up_bytes > i64::MAX as u64 || row.down_bytes > i64::MAX as u64 {
            return Err("网络流量记录数值过大".into());
        }
        if !seen.insert(row.date.as_str()) {
            return Err(format!("网络流量记录日期重复：{}", row.date));
        }
    }
    Ok(())
}

fn local_today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn now_epoch_ms() -> i64 {
    Utc::now().timestamp_millis()
}

#[derive(Clone, Debug)]
struct CounterSnapshot {
    in_octets: u64,
    out_octets: u64,
    at_ms: u64,
}

/// Result of one `TrafficEngine::observe` call.
#[derive(Clone, Debug, Default)]
pub struct TickOutcome {
    pub live_up_bytes_per_sec: u64,
    pub live_down_bytes_per_sec: u64,
    pub interfaces: Vec<NetworkInterface>,
}

fn cumulative(row: &InterfaceSample) -> u64 {
    row.in_octets.saturating_add(row.out_octets)
}

fn pick_best<'a>(rows: impl Iterator<Item = &'a InterfaceSample>) -> Option<&'a InterfaceSample> {
    rows.max_by(|a, b| {
        cumulative(a)
            .cmp(&cumulative(b))
            .then_with(|| b.id.cmp(&a.id))
    })
}

/// Pure accumulation state: per-interface baselines, today totals, auto
/// selection and unflushed rolled-over days. No OS or wall-clock access.
pub struct TrafficEngine {
    prev: HashMap<String, CounterSnapshot>,
    last_tick_ms: Option<u64>,
    auto_target: Option<String>,
    auto_zero_ms: u64,
    today: DailyTraffic,
    rolled: Vec<DailyTraffic>,
    dirty: bool,
}

impl TrafficEngine {
    pub fn new(today: DailyTraffic) -> Self {
        Self {
            prev: HashMap::new(),
            last_tick_ms: None,
            auto_target: None,
            auto_zero_ms: 0,
            today,
            rolled: Vec::new(),
            dirty: false,
        }
    }

    pub fn today(&self) -> &DailyTraffic {
        &self.today
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Forget the current automatic choice so the next tick re-evaluates.
    pub fn reset_auto(&mut self) {
        self.auto_target = None;
        self.auto_zero_ms = 0;
    }

    /// Drop counter baselines: the next tick only records a new baseline, so
    /// traffic during a paused/import gap is never attributed to the totals.
    pub fn clear_baselines(&mut self) {
        self.prev.clear();
        self.last_tick_ms = None;
        self.auto_zero_ms = 0;
    }

    /// Replace today's row (used after importing a backup) and clear any
    /// pending rolled days, which the caller has already flushed.
    pub fn set_today(&mut self, today: DailyTraffic) {
        self.today = today;
        self.rolled.clear();
        self.dirty = false;
        self.clear_baselines();
    }

    /// Rows that must be written to bring the store up to date. Includes days
    /// rolled over since the last successful flush and today when non-zero.
    pub fn pending_rows(&self) -> Vec<DailyTraffic> {
        let mut rows = self.rolled.clone();
        if !self.today.date.is_empty() && (self.today.up_bytes > 0 || self.today.down_bytes > 0) {
            rows.push(self.today.clone());
        }
        rows
    }

    pub fn mark_flushed(&mut self) {
        self.rolled.clear();
        self.dirty = false;
    }

    pub fn observe(
        &mut self,
        now_mono_ms: u64,
        now_wall_ms: i64,
        today_date: &str,
        rows: &[InterfaceSample],
        selection: &SelectionMode,
    ) -> TickOutcome {
        // Day rollover: park the finished day in `rolled` so the next flush
        // writes it before today's row replaces it.
        if self.today.date.is_empty() {
            self.today.date = today_date.to_string();
        } else if self.today.date != today_date {
            let old = std::mem::replace(
                &mut self.today,
                DailyTraffic {
                    date: today_date.to_string(),
                    up_bytes: 0,
                    down_bytes: 0,
                },
            );
            if old.up_bytes > 0 || old.down_bytes > 0 {
                self.rolled.push(old);
                self.dirty = true;
            }
        }

        let had_prev = !self.prev.is_empty();
        let tick_elapsed = self
            .last_tick_ms
            .map(|previous| now_mono_ms.saturating_sub(previous))
            .unwrap_or(0);

        // Per-row deltas keyed by id. A row without a previous baseline only
        // records one: the counters' lifetime total must never be counted as
        // today's traffic.
        let mut deltas: HashMap<&str, (u64, u64)> = HashMap::with_capacity(rows.len());
        let mut rates: HashMap<&str, (u64, u64)> = HashMap::with_capacity(rows.len());
        let mut next_prev = HashMap::with_capacity(rows.len());
        for row in rows {
            let mut down_delta = 0u64;
            let mut up_delta = 0u64;
            let mut down_rate = 0u64;
            let mut up_rate = 0u64;
            if let Some(prev) = self.prev.get(&row.id) {
                // A decreased counter means a reset or adapter restart; treat
                // the drop as zero instead of an enormous wrapped delta.
                let received = row.in_octets.checked_sub(prev.in_octets).unwrap_or(0);
                let sent = row.out_octets.checked_sub(prev.out_octets).unwrap_or(0);
                down_delta = received;
                up_delta = sent;
                let elapsed = now_mono_ms.saturating_sub(prev.at_ms);
                if elapsed >= MIN_RATE_ELAPSED_MS && elapsed <= MAX_RATE_GAP_MS {
                    down_rate = received.saturating_mul(1000) / elapsed;
                    up_rate = sent.saturating_mul(1000) / elapsed;
                }
            }
            deltas.insert(row.id.as_str(), (down_delta, up_delta));
            rates.insert(row.id.as_str(), (down_rate, up_rate));
            next_prev.insert(
                row.id.clone(),
                CounterSnapshot {
                    in_octets: row.in_octets,
                    out_octets: row.out_octets,
                    at_ms: now_mono_ms,
                },
            );
        }
        self.prev = next_prev;

        let selected: Vec<String> = match selection {
            SelectionMode::Auto => {
                let up: Vec<&InterfaceSample> = rows.iter().filter(|r| r.is_up).collect();
                let hardware: Vec<&InterfaceSample> =
                    up.iter().copied().filter(|r| r.is_hardware).collect();
                let mut target = self
                    .auto_target
                    .clone()
                    .filter(|id| up.iter().any(|r| &r.id == id));
                if target.is_none() {
                    // Prefer a physical adapter (so a VPN/tunnel does not
                    // shadow Wi-Fi/Ethernet on the very first sample), but
                    // fall back to any connected adapter when none is up.
                    target = if hardware.is_empty() {
                        pick_best(up.iter().copied())
                    } else {
                        pick_best(hardware.iter().copied())
                    }
                    .map(|r| r.id.clone());
                    self.auto_zero_ms = 0;
                }
                let mut zero_ms = self.auto_zero_ms;
                if let Some(current) = target.as_deref() {
                    if had_prev {
                        let moved = deltas
                            .get(current)
                            .map(|(down, up)| down.saturating_add(*up))
                            .unwrap_or(0);
                        if moved == 0 {
                            zero_ms = zero_ms.saturating_add(tick_elapsed);
                        } else {
                            zero_ms = 0;
                        }
                    }
                    if zero_ms >= AUTO_RESELECT_MS {
                        // Idle for 30 s: hand over to the connected adapter
                        // with the largest cumulative traffic, even a virtual
                        // one, if it has moved more bytes than the current.
                        if let Some(best) = pick_best(up.iter().copied()) {
                            if best.id.as_str() != current {
                                let current_total = up
                                    .iter()
                                    .find(|r| r.id == current)
                                    .map(|r| cumulative(r))
                                    .unwrap_or(0);
                                if cumulative(best) > current_total {
                                    target = Some(best.id.clone());
                                }
                            }
                        }
                        zero_ms = 0;
                    }
                }
                self.auto_zero_ms = zero_ms;
                self.auto_target = target.clone();
                target.into_iter().collect()
            }
            SelectionMode::All => rows
                .iter()
                .filter(|r| r.is_up)
                .map(|r| r.id.clone())
                .collect(),
            SelectionMode::Specific(id) => {
                if rows.iter().any(|r| &r.id == id) {
                    vec![id.clone()]
                } else {
                    Vec::new()
                }
            }
        };

        let mut tick_down = 0u64;
        let mut tick_up = 0u64;
        let mut live_down_rate = 0u64;
        let mut live_up_rate = 0u64;
        for id in &selected {
            if let Some((down, up)) = deltas.get(id.as_str()) {
                tick_down = tick_down.saturating_add(*down);
                tick_up = tick_up.saturating_add(*up);
            }
            if let Some((down_rate, up_rate)) = rates.get(id.as_str()) {
                live_down_rate = live_down_rate.saturating_add(*down_rate);
                live_up_rate = live_up_rate.saturating_add(*up_rate);
            }
        }
        if tick_down > 0 || tick_up > 0 {
            self.today.down_bytes = self.today.down_bytes.saturating_add(tick_down);
            self.today.up_bytes = self.today.up_bytes.saturating_add(tick_up);
            self.dirty = true;
        }

        let mut interfaces: Vec<NetworkInterface> = rows
            .iter()
            .map(|row| {
                let (down_rate, up_rate) = rates.get(row.id.as_str()).copied().unwrap_or((0, 0));
                NetworkInterface {
                    id: row.id.clone(),
                    name: row.name.clone(),
                    description: row.description.clone(),
                    if_type: row.if_type,
                    is_up: row.is_up,
                    is_hardware: row.is_hardware,
                    link_speed_bps: row.link_speed_bps,
                    in_octets: row.in_octets,
                    out_octets: row.out_octets,
                    down_bytes_per_sec: down_rate,
                    up_bytes_per_sec: up_rate,
                }
            })
            .collect();
        interfaces.sort_by(|a, b| {
            b.is_hardware
                .cmp(&a.is_hardware)
                .then_with(|| b.is_up.cmp(&a.is_up))
                .then_with(|| {
                    b.in_octets
                        .saturating_add(b.out_octets)
                        .cmp(&a.in_octets.saturating_add(a.out_octets))
                })
                .then_with(|| a.name.cmp(&b.name))
        });

        self.last_tick_ms = Some(now_mono_ms);
        let _ = now_wall_ms; // wall time is stamped by the monitor, not the engine
        TickOutcome {
            live_up_bytes_per_sec: live_up_rate,
            live_down_bytes_per_sec: live_down_rate,
            interfaces,
        }
    }
}

/// SQLite store for daily aggregate rows (`network.sqlite`, WAL mode).
pub struct NetworkStore {
    conn: Mutex<Connection>,
}

impl NetworkStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        let label = path.display().to_string();
        let conn = Connection::open(path)
            .map_err(|e| format!("无法打开网络流量数据库 {label}：{e}"))?;
        crate::storage::verify_writable(&conn, &label)?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS daily_traffic (
                 date TEXT PRIMARY KEY,
                 up_bytes INTEGER NOT NULL DEFAULT 0,
                 down_bytes INTEGER NOT NULL DEFAULT 0,
                 updated_at INTEGER NOT NULL DEFAULT 0
             ) WITHOUT ROWID;",
        )
        .map_err(|e| format!("初始化网络流量数据库失败：{e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn upsert_days(&self, rows: &[DailyTraffic], updated_at: i64) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for row in rows {
            tx.execute(
                "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
                 VALUES(?1,?2,?3,?4)
                 ON CONFLICT(date) DO UPDATE SET
                   up_bytes=excluded.up_bytes,
                   down_bytes=excluded.down_bytes,
                   updated_at=excluded.updated_at",
                params![
                    row.date,
                    row.up_bytes.min(i64::MAX as u64) as i64,
                    row.down_bytes.min(i64::MAX as u64) as i64,
                    updated_at
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn day(&self, date: &str) -> Result<Option<DailyTraffic>, String> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT date, up_bytes, down_bytes FROM daily_traffic WHERE date=?1",
            [date],
            |r| {
                Ok(DailyTraffic {
                    date: r.get(0)?,
                    up_bytes: r.get::<_, i64>(1)?.max(0) as u64,
                    down_bytes: r.get::<_, i64>(2)?.max(0) as u64,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn all_days(&self) -> Result<Vec<DailyTraffic>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT date, up_bytes, down_bytes FROM daily_traffic ORDER BY date")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(DailyTraffic {
                    date: r.get(0)?,
                    up_bytes: r.get::<_, i64>(1)?.max(0) as u64,
                    down_bytes: r.get::<_, i64>(2)?.max(0) as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Merge import: add backup bytes into existing days.
    pub fn merge_import(&self, rows: &[DailyTraffic]) -> Result<(), String> {
        validate_backup_rows(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let now = now_epoch_ms();
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for row in rows {
            let existing: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT up_bytes, down_bytes FROM daily_traffic WHERE date=?1",
                    [&row.date],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let (up, down) = existing.unwrap_or((0, 0));
            let up = (up.max(0) as u64)
                .saturating_add(row.up_bytes)
                .min(i64::MAX as u64) as i64;
            let down = (down.max(0) as u64)
                .saturating_add(row.down_bytes)
                .min(i64::MAX as u64) as i64;
            tx.execute(
                "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
                 VALUES(?1,?2,?3,?4)
                 ON CONFLICT(date) DO UPDATE SET
                   up_bytes=excluded.up_bytes,
                   down_bytes=excluded.down_bytes,
                   updated_at=excluded.updated_at",
                params![row.date, up, down, now],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Idempotent restore scoped to the dates present in the backup; other
    /// dates are left untouched.
    pub fn replace_import(&self, rows: &[DailyTraffic]) -> Result<(), String> {
        validate_backup_rows(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let now = now_epoch_ms();
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for row in rows {
            tx.execute("DELETE FROM daily_traffic WHERE date=?1", [&row.date])
                .map_err(|e| e.to_string())?;
            if row.up_bytes > 0 || row.down_bytes > 0 {
                tx.execute(
                    "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
                     VALUES(?1,?2,?3,?4)",
                    params![row.date, row.up_bytes as i64, row.down_bytes as i64, now],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct NetworkSettings {
    #[serde(default)]
    selection: NetworkSelection,
}

fn load_selection(path: &Path) -> SelectionMode {
    let Ok(text) = std::fs::read_to_string(path) else {
        return SelectionMode::Auto;
    };
    let Ok(settings) = serde_json::from_str::<NetworkSettings>(&text) else {
        return SelectionMode::Auto;
    };
    SelectionMode::parse(&settings.selection.mode, settings.selection.adapter.as_deref())
        .unwrap_or(SelectionMode::Auto)
}

fn save_selection(path: &Path, selection: &NetworkSelection) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建网络流量设置目录：{e}"))?;
        }
    }
    let text = serde_json::to_string_pretty(&NetworkSettings {
        selection: selection.clone(),
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("无法保存网络流量设置：{e}"))
}

/// Read cumulative octet counters from the OS.
///
/// NDIS filter interfaces (`NIIF_FILTER_INTERFACE`) mirror the counters of
/// the adapter they are attached to; including them would double-count every
/// byte. The software loopback is excluded as well.
#[cfg(windows)]
pub fn read_interfaces() -> Result<Vec<InterfaceSample>, String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::{
        IfOperStatusUp, NIIF_FILTER_INTERFACE, NIIF_HARDWARE_INTERFACE,
    };
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;

    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: GetIfTable2 writes a valid table pointer on success. The rows
    // are copied out immediately and the table is always released below.
    let status = unsafe { GetIfTable2(&mut table) };
    if status != 0 {
        return Err(format!("读取网络接口计数器失败（错误码 {status}）"));
    }
    if table.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: a non-null table from GetIfTable2 has NumEntries valid rows.
    let rows: Vec<MIB_IF_ROW2> = unsafe {
        let table_ref = &*table;
        let count = table_ref.NumEntries as usize;
        std::slice::from_raw_parts(table_ref.Table.as_ptr(), count).to_vec()
    };
    // SAFETY: the pointer came from GetIfTable2 and is freed exactly once.
    unsafe { FreeMibTable(table as *const core::ffi::c_void) };

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        if flags & (NIIF_FILTER_INTERFACE as u8) != 0 {
            continue;
        }
        if row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
            continue;
        }
        // SAFETY: the union's Value field is a plain u64.
        let luid = unsafe { row.InterfaceLuid.Value };
        let id = guid_id(&row.InterfaceGuid, luid);
        let alias = utf16z(&row.Alias);
        let description = utf16z(&row.Description);
        let name = if alias.is_empty() {
            if description.is_empty() {
                id.clone()
            } else {
                description.clone()
            }
        } else {
            alias
        };
        let description = if description.is_empty() {
            name.clone()
        } else {
            description
        };
        out.push(InterfaceSample {
            id,
            name,
            description,
            if_type: row.Type,
            is_up: row.OperStatus == IfOperStatusUp,
            is_hardware: flags & (NIIF_HARDWARE_INTERFACE as u8) != 0,
            link_speed_bps: row.TransmitLinkSpeed.max(row.ReceiveLinkSpeed),
            in_octets: row.InOctets,
            out_octets: row.OutOctets,
        });
    }
    Ok(out)
}

#[cfg(windows)]
fn guid_id(g: &windows_sys::core::GUID, luid: u64) -> String {
    if g.data1 == 0 && g.data2 == 0 && g.data3 == 0 && g.data4 == [0; 8] {
        return format!("luid:{luid:016X}");
    }
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

#[cfg(windows)]
fn utf16z(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(not(windows))]
pub fn read_interfaces() -> Result<Vec<InterfaceSample>, String> {
    Ok(Vec::new())
}

struct Inner {
    engine: TrafficEngine,
    selection: SelectionMode,
    interfaces: Vec<NetworkInterface>,
    enabled: bool,
    sampling: bool,
    finished: bool,
    was_paused: bool,
    live: NetworkLive,
    last_flush_mono_ms: u64,
}

/// Owns the daily traffic store, the adapter selection and the low-frequency
/// sampler thread. Cloned as `Arc` inside `Runtime`.
pub struct NetworkMonitor {
    store: Arc<NetworkStore>,
    settings_path: PathBuf,
    started: Instant,
    inner: Mutex<Inner>,
    live_tx: watch::Sender<NetworkLive>,
    paused: Arc<dyn Fn() -> bool + Send + Sync>,
    running: Arc<AtomicBool>,
    wake_flag: AtomicBool,
    wake_lock: Mutex<()>,
    wake_cv: Condvar,
    finish_lock: Mutex<()>,
}

impl NetworkMonitor {
    pub fn new(
        store_path: &Path,
        settings_path: &Path,
        enabled: bool,
        paused: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Arc<Self>, String> {
        let store = Arc::new(NetworkStore::open(store_path)?);
        let today_date = local_today();
        let loaded = store.day(&today_date)?.unwrap_or(DailyTraffic {
            date: today_date.clone(),
            up_bytes: 0,
            down_bytes: 0,
        });
        let selection = load_selection(settings_path);
        let live = NetworkLive {
            today_date: today_date.clone(),
            today_up_bytes: loaded.up_bytes,
            today_down_bytes: loaded.down_bytes,
            paused: paused(),
            enabled,
            ..Default::default()
        };
        let (live_tx, _) = watch::channel(live.clone());
        let inner = Inner {
            engine: TrafficEngine::new(loaded),
            selection,
            interfaces: Vec::new(),
            enabled,
            sampling: false,
            finished: false,
            was_paused: false,
            live,
            last_flush_mono_ms: 0,
        };
        Ok(Arc::new(Self {
            store,
            settings_path: settings_path.to_path_buf(),
            started: Instant::now(),
            inner: Mutex::new(inner),
            live_tx,
            paused,
            running: Arc::new(AtomicBool::new(false)),
            wake_flag: AtomicBool::new(false),
            wake_lock: Mutex::new(()),
            wake_cv: Condvar::new(),
            finish_lock: Mutex::new(()),
        }))
    }

    fn mono_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    pub fn enabled(&self) -> bool {
        self.inner.lock().enabled
    }

    /// True when in-memory totals have unflushed changes.
    pub fn has_pending(&self) -> bool {
        self.inner.lock().engine.is_dirty()
    }

    pub fn selection(&self) -> NetworkSelection {
        self.inner.lock().selection.to_selection()
    }

    pub fn subscribe_live(&self) -> watch::Receiver<NetworkLive> {
        self.live_tx.subscribe()
    }

    pub fn live(&self) -> NetworkLive {
        self.inner.lock().live.clone()
    }

    /// Wake the sampler so a changed selection, pause state or subscriber is
    /// picked up without waiting for the current sleep to expire.
    pub fn wake(&self) {
        self.wake_flag.store(true, Ordering::Release);
        let _guard = self.wake_lock.lock();
        self.wake_cv.notify_all();
    }

    fn wait(&self, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if !self.running.load(Ordering::Relaxed)
                || self.wake_flag.swap(false, Ordering::AcqRel)
            {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let mut guard = self.wake_lock.lock();
            if !self.running.load(Ordering::Relaxed)
                || self.wake_flag.swap(false, Ordering::AcqRel)
            {
                return;
            }
            let _ = self
                .wake_cv
                .wait_for(&mut guard, deadline.saturating_duration_since(now));
        }
    }

    fn current_interval_ms(&self) -> u64 {
        if self.live_tx.receiver_count() > 0 {
            FAST_SAMPLE_MS
        } else {
            SLOW_SAMPLE_MS
        }
    }

    /// Start the sampler thread. Returns the running flag (mirrors the
    /// foreground sampler) so callers may stop it directly.
    pub fn spawn(self: &Arc<Self>) -> Arc<AtomicBool> {
        self.running.store(true, Ordering::Relaxed);
        {
            let mut inner = self.inner.lock();
            inner.sampling = true;
            inner.finished = false;
            inner.live.sampling = true;
            inner.live.enabled = inner.enabled;
            inner.live.paused = (self.paused)();
            self.live_tx.send_replace(inner.live.clone());
        }
        let me = self.clone();
        std::thread::spawn(move || me.run_loop());
        self.running.clone()
    }

    fn run_loop(self: Arc<Self>) {
        while self.running.load(Ordering::Relaxed) {
            let paused = (self.paused)();
            let enter_pause = {
                let mut inner = self.inner.lock();
                if inner.finished {
                    return;
                }
                if paused && !inner.was_paused {
                    inner.was_paused = true;
                    true
                } else if !paused && inner.was_paused {
                    inner.was_paused = false;
                    inner.engine.clear_baselines();
                    false
                } else {
                    false
                }
            };
            if paused {
                if enter_pause {
                    // Final sample before pausing, then flush so the last
                    // interval is not lost while the collector is paused.
                    self.sample_tick(true);
                    self.wait(1_000);
                } else {
                    self.wait(SLOW_SAMPLE_MS);
                }
                continue;
            }
            self.sample_tick(false);
            if !self.running.load(Ordering::Relaxed) {
                break;
            }
            self.wait(self.current_interval_ms());
        }
    }

    fn sample_tick(&self, going_to_pause: bool) {
        let rows = read_interfaces();
        let now_mono = self.mono_ms();
        let now_wall = now_epoch_ms();
        let today = local_today();
        let paused_now = (self.paused)() || going_to_pause;
        let mut inner = self.inner.lock();
        if inner.finished {
            return;
        }
        match rows {
            Ok(rows) => {
                let selection = inner.selection.clone();
                let outcome = inner
                    .engine
                    .observe(now_mono, now_wall, &today, &rows, &selection);
                inner.interfaces = outcome.interfaces;
                if going_to_pause {
                    inner.engine.clear_baselines();
                }
                let mut live = inner.live.clone();
                live.up_bytes_per_sec = if going_to_pause {
                    0
                } else {
                    outcome.live_up_bytes_per_sec
                };
                live.down_bytes_per_sec = if going_to_pause {
                    0
                } else {
                    outcome.live_down_bytes_per_sec
                };
                live.today_date = inner.engine.today().date.clone();
                live.today_up_bytes = inner.engine.today().up_bytes;
                live.today_down_bytes = inner.engine.today().down_bytes;
                live.at_ms = now_wall;
                live.paused = paused_now;
                live.enabled = inner.enabled;
                live.sampling = inner.sampling;
                live.error = None;
                inner.live = live.clone();
                self.live_tx.send_replace(live);
                if going_to_pause
                    || now_mono.saturating_sub(inner.last_flush_mono_ms) >= FLUSH_INTERVAL_MS
                {
                    if let Err(err) = Self::flush_locked(&self.store, &mut inner, now_mono) {
                        inner.live.error = Some(err);
                        self.live_tx.send_replace(inner.live.clone());
                    }
                }
            }
            Err(err) => {
                if going_to_pause {
                    inner.engine.clear_baselines();
                }
                let mut live = inner.live.clone();
                live.up_bytes_per_sec = 0;
                live.down_bytes_per_sec = 0;
                live.at_ms = now_wall;
                live.paused = paused_now;
                live.enabled = inner.enabled;
                live.sampling = inner.sampling;
                live.error = Some(err);
                inner.live = live.clone();
                self.live_tx.send_replace(live);
            }
        }
    }

    fn flush_locked(store: &NetworkStore, inner: &mut Inner, now_mono: u64) -> Result<(), String> {
        if !inner.engine.is_dirty() {
            inner.last_flush_mono_ms = now_mono;
            return Ok(());
        }
        let rows = inner.engine.pending_rows();
        if !rows.is_empty() {
            store.upsert_days(&rows, now_epoch_ms())?;
        }
        inner.engine.mark_flushed();
        inner.last_flush_mono_ms = now_mono;
        Ok(())
    }

    /// Persist pending totals immediately (used by `Runtime::flush`).
    pub fn flush(&self) -> Result<(), String> {
        let mut inner = self.inner.lock();
        let mono = self.mono_ms();
        Self::flush_locked(&self.store, &mut inner, mono)
    }

    /// Stop the sampler, take one last (unpaused) sample, and flush. Safe to
    /// call when the sampler was never started and idempotent on repeat calls.
    pub fn finish(&self) -> Result<(), String> {
        let _finish = self.finish_lock.lock();
        self.running.store(false, Ordering::Relaxed);
        self.wake();
        let already = { self.inner.lock().finished };
        if already {
            return self.flush();
        }
        let sampling = { self.inner.lock().sampling };
        let paused = (self.paused)();
        if sampling {
            // Capture the final interval up to the exit instant. When the
            // sampler already handled the pause transition, baselines are
            // empty and this tick only records new baselines (zero delta), so
            // traffic from an earlier paused period is never counted.
            self.sample_tick(paused);
        }
        let mut inner = self.inner.lock();
        if inner.finished {
            return Ok(());
        }
        inner.sampling = false;
        inner.finished = true;
        inner.was_paused = false;
        inner.engine.clear_baselines();
        inner.live.sampling = false;
        inner.live.up_bytes_per_sec = 0;
        inner.live.down_bytes_per_sec = 0;
        inner.live.paused = paused;
        inner.live.today_date = inner.engine.today().date.clone();
        inner.live.today_up_bytes = inner.engine.today().up_bytes;
        inner.live.today_down_bytes = inner.engine.today().down_bytes;
        self.live_tx.send_replace(inner.live.clone());
        let mono = self.mono_ms();
        Self::flush_locked(&self.store, &mut inner, mono)
    }

    /// Validate and persist a new adapter selection. Invalid input leaves the
    /// previous selection and settings file untouched.
    pub fn set_selection(&self, selection: &NetworkSelection) -> Result<NetworkSelection, String> {
        let mode = SelectionMode::parse(&selection.mode, selection.adapter.as_deref())?;
        let normalized = mode.to_selection();
        save_selection(&self.settings_path, &normalized)?;
        {
            let mut inner = self.inner.lock();
            if inner.selection != mode {
                inner.selection = mode.clone();
                if matches!(mode, SelectionMode::Auto) {
                    inner.engine.reset_auto();
                }
                inner.live.up_bytes_per_sec = 0;
                inner.live.down_bytes_per_sec = 0;
                self.live_tx.send_replace(inner.live.clone());
            }
        }
        self.wake();
        Ok(normalized)
    }

    fn merged_days_locked(&self, inner: &Inner) -> Result<BTreeMap<String, DailyTraffic>, String> {
        let mut map = BTreeMap::new();
        for row in self.store.all_days()? {
            map.insert(row.date.clone(), row);
        }
        // In-memory rows (including rolled-over days not yet flushed) win
        // over the stored partial values.
        for row in inner.engine.pending_rows() {
            map.insert(row.date.clone(), row);
        }
        Ok(map)
    }

    /// Read-only backup snapshot including unflushed traffic.
    pub fn snapshot(&self) -> Result<Vec<DailyTraffic>, String> {
        let inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        Ok(map
            .into_values()
            .filter(|row| row.up_bytes > 0 || row.down_bytes > 0)
            .collect())
    }

    /// Import a backup's optional `network` field (`merge` adds, `overwrite`
    /// replaces only the dates present in the backup) and re-read today's row
    /// so the sampler continues from the imported totals with a fresh
    /// baseline.
    pub fn import_backup(
        &self,
        rows: &[DailyTraffic],
        mode: crate::database::ImportMode,
    ) -> Result<(), String> {
        validate_backup_rows(rows)?;
        let mut inner = self.inner.lock();
        match mode {
            crate::database::ImportMode::Merge => self.store.merge_import(rows)?,
            crate::database::ImportMode::Overwrite => self.store.replace_import(rows)?,
        }
        let today_date = local_today();
        let today = self.store.day(&today_date)?.unwrap_or(DailyTraffic {
            date: today_date.clone(),
            up_bytes: 0,
            down_bytes: 0,
        });
        inner.engine.set_today(today);
        inner.last_flush_mono_ms = self.mono_ms();
        inner.live.today_date = inner.engine.today().date.clone();
        inner.live.today_up_bytes = inner.engine.today().up_bytes;
        inner.live.today_down_bytes = inner.engine.today().down_bytes;
        inner.live.up_bytes_per_sec = 0;
        inner.live.down_bytes_per_sec = 0;
        self.live_tx.send_replace(inner.live.clone());
        Ok(())
    }

    pub fn report(&self, start: &str, end: &str) -> Result<NetworkReport, String> {
        crate::analytics::validate_range(start, end)?;
        let paused = (self.paused)();
        let today_date = local_today();
        let month_prefix: String = today_date.chars().take(7).collect();
        let inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        let mut days = Vec::new();
        let mut range_up = 0u64;
        let mut range_down = 0u64;
        let mut total_up = 0u64;
        let mut total_down = 0u64;
        let mut month_up = 0u64;
        let mut month_down = 0u64;
        for row in map.values() {
            total_up = total_up.saturating_add(row.up_bytes);
            total_down = total_down.saturating_add(row.down_bytes);
            if row.date.starts_with(&month_prefix) {
                month_up = month_up.saturating_add(row.up_bytes);
                month_down = month_down.saturating_add(row.down_bytes);
            }
            if row.date.as_str() >= start
                && row.date.as_str() <= end
                && (row.up_bytes > 0 || row.down_bytes > 0)
            {
                range_up = range_up.saturating_add(row.up_bytes);
                range_down = range_down.saturating_add(row.down_bytes);
                days.push(row.clone());
            }
        }
        let today = map.get(&today_date).cloned().unwrap_or(DailyTraffic {
            date: today_date.clone(),
            up_bytes: 0,
            down_bytes: 0,
        });
        let mut live = inner.live.clone();
        live.paused = paused;
        live.enabled = inner.enabled;
        live.sampling = inner.sampling;
        live.today_date = today.date.clone();
        live.today_up_bytes = today.up_bytes;
        live.today_down_bytes = today.down_bytes;
        Ok(NetworkReport {
            start: start.to_string(),
            end: end.to_string(),
            days,
            range_up_bytes: range_up,
            range_down_bytes: range_down,
            today,
            month: MonthTraffic {
                month: month_prefix,
                up_bytes: month_up,
                down_bytes: month_down,
            },
            total: TrafficTotals {
                up_bytes: total_up,
                down_bytes: total_down,
            },
            interfaces: inner.interfaces.clone(),
            selection: inner.selection.to_selection(),
            live,
            enabled: inner.enabled,
            sampling: inner.sampling,
            paused,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "flowdesk-net-{name}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample(id: &str, in_octets: u64, out_octets: u64) -> InterfaceSample {
        InterfaceSample {
            id: id.into(),
            name: id.into(),
            description: format!("{id} adapter"),
            if_type: 71,
            is_up: true,
            is_hardware: true,
            link_speed_bps: 1_000_000_000,
            in_octets,
            out_octets,
        }
    }

    fn virtual_sample(id: &str, in_octets: u64, out_octets: u64) -> InterfaceSample {
        InterfaceSample {
            if_type: 53,
            is_hardware: false,
            ..sample(id, in_octets, out_octets)
        }
    }

    fn engine() -> TrafficEngine {
        TrafficEngine::new(DailyTraffic {
            date: "2026-12-28".into(),
            up_bytes: 0,
            down_bytes: 0,
        })
    }

    #[test]
    fn first_tick_is_baseline_and_auto_prefers_hardware() {
        let mut engine = engine();
        let rows = vec![
            sample("wlan", 1_000, 2_000),
            virtual_sample("tunnel", 9_000_000, 9_000_000),
        ];
        let first = engine.observe(
            0,
            1_000,
            "2026-12-28",
            &rows,
            &SelectionMode::Auto,
        );
        assert_eq!(engine.today().down_bytes, 0);
        assert_eq!(engine.today().up_bytes, 0);
        assert_eq!(first.live_down_bytes_per_sec, 0);
        assert!(!engine.is_dirty());

        let rows = vec![
            sample("wlan", 2_500, 2_500),
            virtual_sample("tunnel", 9_005_000, 9_005_000),
        ];
        let second = engine.observe(
            1_000,
            2_000,
            "2026-12-28",
            &rows,
            &SelectionMode::Auto,
        );
        // WLAN: +1500 received, +500 sent. Tunnel traffic is ignored.
        assert_eq!(engine.today().down_bytes, 1_500);
        assert_eq!(engine.today().up_bytes, 500);
        assert_eq!(second.live_down_bytes_per_sec, 1_500);
        assert_eq!(second.live_up_bytes_per_sec, 500);
        assert!(engine.is_dirty());
        let wlan = second.interfaces.iter().find(|i| i.id == "wlan").unwrap();
        assert_eq!(wlan.down_bytes_per_sec, 1_500);
        assert_eq!(wlan.up_bytes_per_sec, 500);
        let tunnel = second
            .interfaces
            .iter()
            .find(|i| i.id == "tunnel")
            .unwrap();
        assert_eq!(tunnel.down_bytes_per_sec, 5_000);
    }

    #[test]
    fn counter_reset_short_and_stale_gaps_zero_rates_without_losing_bytes() {
        let mut engine = engine();
        let selection = SelectionMode::Specific("wlan".into());
        let tick = |engine: &mut TrafficEngine, t: u64, in_octets: u64, out_octets: u64| {
            engine.observe(
                t,
                t as i64,
                "2026-12-28",
                &[sample("wlan", in_octets, out_octets)],
                &selection,
            )
        };
        tick(&mut engine, 0, 10_000, 10_000);
        let normal = tick(&mut engine, 2_000, 13_000, 10_200);
        assert_eq!(normal.live_down_bytes_per_sec, 1_500);
        assert_eq!(normal.live_up_bytes_per_sec, 100);

        // Counters dropped (reset/restart): no wrapped delta, no rate.
        let reset = tick(&mut engine, 3_000, 100, 50);
        assert_eq!(reset.live_down_bytes_per_sec, 0);
        assert_eq!(reset.live_up_bytes_per_sec, 0);
        assert_eq!(engine.today().down_bytes, 3_000);
        assert_eq!(engine.today().up_bytes, 200);

        // Short interval (<50 ms): bytes still count, rate is suppressed.
        let short = tick(&mut engine, 3_040, 200, 150);
        assert_eq!(short.live_down_bytes_per_sec, 0);
        assert_eq!(engine.today().down_bytes, 3_100);
        assert_eq!(engine.today().up_bytes, 300);

        // Long gap (>60 s, e.g. sleep): bytes still count, rate is zero.
        let stale = tick(&mut engine, 70_000, 1_200, 150);
        assert_eq!(stale.live_down_bytes_per_sec, 0);
        assert_eq!(engine.today().down_bytes, 4_100);
        assert_eq!(engine.today().up_bytes, 300);
    }

    #[test]
    fn all_mode_sums_connected_adapters_and_skips_disconnected() {
        let mut engine = engine();
        let rows = vec![
            sample("wlan", 1_000, 1_000),
            virtual_sample("tunnel", 500, 500),
            InterfaceSample {
                is_up: false,
                ..sample("eth-down", 9_000, 9_000)
            },
        ];
        engine.observe(0, 0, "2026-12-28", &rows, &SelectionMode::All);
        let rows = vec![
            sample("wlan", 1_100, 1_050),
            virtual_sample("tunnel", 600, 700),
            InterfaceSample {
                is_up: false,
                ..sample("eth-down", 99_000, 99_000)
            },
        ];
        let outcome = engine.observe(1_000, 1_000, "2026-12-28", &rows, &SelectionMode::All);
        assert_eq!(engine.today().down_bytes, 200); // 100 + 100
        assert_eq!(engine.today().up_bytes, 250); // 50 + 200
        assert_eq!(outcome.live_down_bytes_per_sec, 200);
        assert_eq!(outcome.live_up_bytes_per_sec, 250);
    }

    #[test]
    fn specific_mode_counts_only_the_selected_adapter_and_tolerates_missing() {
        let mut engine = engine();
        let rows = vec![sample("wlan", 0, 0), virtual_sample("tunnel", 0, 0)];
        let selection = SelectionMode::Specific("tunnel".into());
        engine.observe(0, 0, "2026-12-28", &rows, &selection);
        let rows = vec![sample("wlan", 500, 500), virtual_sample("tunnel", 100, 200)];
        let outcome = engine.observe(1_000, 1_000, "2026-12-28", &rows, &selection);
        assert_eq!(engine.today().down_bytes, 100);
        assert_eq!(engine.today().up_bytes, 200);
        assert_eq!(outcome.live_down_bytes_per_sec, 100);

        // Missing adapter: nothing counted, but rows are still reported.
        let missing = SelectionMode::Specific("{missing}".into());
        let outcome = engine.observe(2_000, 2_000, "2026-12-28", &rows, &missing);
        assert_eq!(outcome.live_down_bytes_per_sec, 0);
        assert_eq!(engine.today().down_bytes, 100);
        assert_eq!(outcome.interfaces.len(), 2);
    }

    #[test]
    fn auto_reselects_to_active_adapter_after_thirty_seconds_idle() {
        let mut engine = engine();
        let selection = SelectionMode::Auto;
        // Initial choice prefers hardware WLAN even though the tunnel already
        // carries a larger lifetime total.
        let tick0 = vec![sample("wlan", 100, 0), virtual_sample("tunnel", 5_000, 0)];
        engine.observe(0, 0, "2026-12-28", &tick0, &selection);
        let mut t = 0;
        for step in 1..=3 {
            t += 10_000;
            let rows = vec![
                sample("wlan", 100, 0),
                virtual_sample("tunnel", 5_000 + step * 1_000, 0),
            ];
            let outcome = engine.observe(t, t as i64, "2026-12-28", &rows, &selection);
            if step < 3 {
                assert_eq!(engine.today().down_bytes, 0);
                assert_eq!(outcome.live_down_bytes_per_sec, 0);
            } else {
                // At 30 s idle, tunnel's cumulative 8000 > wlan's 100, so the
                // auto target switches and this tick's tunnel bytes count.
                assert_eq!(engine.today().down_bytes, 1_000);
                assert_eq!(outcome.live_down_bytes_per_sec, 100);
            }
        }
    }

    #[test]
    fn rollover_parks_previous_day_and_pending_rows_include_both() {
        let mut engine = TrafficEngine::new(DailyTraffic {
            date: "2026-12-28".into(),
            up_bytes: 40,
            down_bytes: 60,
        });
        let selection = SelectionMode::Specific("wlan".into());
        engine.observe(0, 0, "2026-12-28", &[sample("wlan", 1_000, 1_000)], &selection);
        engine.observe(
            1_000,
            1_000,
            "2026-12-28",
            &[sample("wlan", 1_500, 1_200)],
            &selection,
        );
        assert_eq!(engine.today().down_bytes, 560);
        assert_eq!(engine.today().up_bytes, 240);

        let rolled = engine.observe(
            2_000,
            2_000,
            "2026-12-29",
            &[sample("wlan", 2_000, 1_500)],
            &selection,
        );
        // The first tick after midnight counts the interval since the last
        // tick into the new day; the finished day stays parked at its totals.
        assert_eq!(rolled.live_down_bytes_per_sec, 500);
        assert_eq!(engine.today().date, "2026-12-29");
        assert_eq!(engine.today().down_bytes, 500);
        assert_eq!(engine.today().up_bytes, 300);
        let pending = engine.pending_rows();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].date, "2026-12-28");
        assert_eq!(pending[0].down_bytes, 560);
        assert_eq!(pending[0].up_bytes, 240);
        engine.mark_flushed();
        assert!(!engine.is_dirty());
        // Today's absolute row is still the authoritative overlay over store.
        let pending = engine.pending_rows();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].date, "2026-12-29");

        engine.observe(
            3_000,
            3_000,
            "2026-12-29",
            &[sample("wlan", 2_500, 1_700)],
            &selection,
        );
        let pending = engine.pending_rows();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].date, "2026-12-29");
        assert_eq!(pending[0].down_bytes, 1_000);
        assert_eq!(pending[0].up_bytes, 500);
    }

    #[test]
    fn backup_rows_are_validated() {
        assert!(validate_backup_rows(&[DailyTraffic {
            date: "2026-12-28".into(),
            up_bytes: 1,
            down_bytes: 2,
        }])
        .is_ok());
        assert!(validate_backup_rows(&[DailyTraffic {
            date: "2026-13-01".into(),
            up_bytes: 0,
            down_bytes: 0,
        }])
        .is_err());
        assert!(validate_backup_rows(&[
            DailyTraffic {
                date: "2026-12-28".into(),
                up_bytes: 1,
                down_bytes: 0,
            },
            DailyTraffic {
                date: "2026-12-28".into(),
                up_bytes: 2,
                down_bytes: 0,
            },
        ])
        .is_err());
        assert!(validate_backup_rows(&[DailyTraffic {
            date: "2026-12-28".into(),
            up_bytes: i64::MAX as u64 + 1,
            down_bytes: 0,
        }])
        .is_err());
    }

    #[test]
    fn store_roundtrip_merge_and_scoped_replace() {
        let dir = TempDir::new("store");
        let store = NetworkStore::open(&dir.join("network.sqlite")).unwrap();
        let rows = vec![
            DailyTraffic {
                date: "2026-12-01".into(),
                up_bytes: 10,
                down_bytes: 20,
            },
            DailyTraffic {
                date: "2026-12-02".into(),
                up_bytes: 30,
                down_bytes: 40,
            },
        ];
        store.upsert_days(&rows, 1).unwrap();
        assert_eq!(store.all_days().unwrap(), rows);
        assert_eq!(store.day("2026-12-02").unwrap(), Some(rows[1].clone()));

        store
            .merge_import(&[DailyTraffic {
                date: "2026-12-02".into(),
                up_bytes: 1,
                down_bytes: 2,
            }])
            .unwrap();
        assert_eq!(
            store.day("2026-12-02").unwrap().unwrap(),
            DailyTraffic {
                date: "2026-12-02".into(),
                up_bytes: 31,
                down_bytes: 42,
            }
        );

        // Overwrite only touches dates present in the backup.
        store
            .replace_import(&[
                DailyTraffic {
                    date: "2026-12-01".into(),
                    up_bytes: 7,
                    down_bytes: 8,
                },
                DailyTraffic {
                    date: "2026-12-03".into(),
                    up_bytes: 0,
                    down_bytes: 0,
                },
            ])
            .unwrap();
        let days = store.all_days().unwrap();
        assert_eq!(
            days,
            vec![
                DailyTraffic {
                    date: "2026-12-01".into(),
                    up_bytes: 7,
                    down_bytes: 8,
                },
                DailyTraffic {
                    date: "2026-12-02".into(),
                    up_bytes: 31,
                    down_bytes: 42,
                },
            ],
            "zero rows are not stored and untouched dates survive"
        );
        assert!(store
            .merge_import(&[DailyTraffic {
                date: "bad-date".into(),
                up_bytes: 1,
                down_bytes: 1,
            }])
            .is_err());
        assert_eq!(store.all_days().unwrap(), days);
    }

    #[test]
    fn settings_roundtrip_and_monitor_selection_validation() {
        let dir = TempDir::new("settings");
        let store_path = dir.join("network.sqlite");
        let settings_path = dir.join("network-settings.json");
        let paused: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
        let monitor = NetworkMonitor::new(&store_path, &settings_path, true, paused.clone()).unwrap();
        assert_eq!(monitor.selection(), NetworkSelection::default());

        let selected = monitor
            .set_selection(&NetworkSelection {
                mode: "specific".into(),
                adapter: Some(" {ABC-123} ".into()),
            })
            .unwrap();
        assert_eq!(
            selected,
            NetworkSelection {
                mode: "specific".into(),
                adapter: Some("{ABC-123}".into()),
            }
        );
        assert!(monitor
            .set_selection(&NetworkSelection {
                mode: "specific".into(),
                adapter: None,
            })
            .is_err());
        assert!(monitor
            .set_selection(&NetworkSelection {
                mode: "bogus".into(),
                adapter: None,
            })
            .is_err());
        assert_eq!(monitor.selection(), selected);

        let reopened = NetworkMonitor::new(&store_path, &settings_path, true, paused).unwrap();
        assert_eq!(reopened.selection(), selected);

        let stored = std::fs::read_to_string(&settings_path).unwrap();
        assert!(stored.contains("{ABC-123}"));
        assert!(stored.contains("\"specific\""));
    }

    #[test]
    fn monitor_report_merges_range_month_total_and_imports() {
        let dir = TempDir::new("report");
        let store_path = dir.join("network.sqlite");
        let settings_path = dir.join("network-settings.json");
        let paused: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
        let monitor = NetworkMonitor::new(&store_path, &settings_path, true, paused).unwrap();
        assert!(!monitor.has_pending());

        let today = local_today();
        let yesterday = (Local::now().date_naive() - chrono::Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        let month_prefix: String = today.chars().take(7).collect();
        let rows = vec![
            DailyTraffic {
                date: "2020-01-02".into(),
                up_bytes: 1_000,
                down_bytes: 2_000,
            },
            DailyTraffic {
                date: yesterday.clone(),
                up_bytes: 10,
                down_bytes: 20,
            },
            DailyTraffic {
                date: today.clone(),
                up_bytes: 30,
                down_bytes: 40,
            },
        ];
        monitor
            .import_backup(&rows, crate::database::ImportMode::Overwrite)
            .unwrap();
        assert_eq!(monitor.snapshot().unwrap(), {
            let mut sorted = rows.clone();
            sorted.sort_by(|a, b| a.date.cmp(&b.date));
            sorted
        });

        let report = monitor.report(&yesterday, &today).unwrap();
        assert_eq!(report.days.len(), 2);
        assert_eq!(report.range_up_bytes, 40);
        assert_eq!(report.range_down_bytes, 60);
        assert_eq!(report.today.date, today);
        assert_eq!(report.today.up_bytes, 30);
        assert_eq!(report.today.down_bytes, 40);
        let month_up: u64 = rows
            .iter()
            .filter(|r| r.date.starts_with(&month_prefix))
            .map(|r| r.up_bytes)
            .sum();
        let month_down: u64 = rows
            .iter()
            .filter(|r| r.date.starts_with(&month_prefix))
            .map(|r| r.down_bytes)
            .sum();
        assert_eq!(report.month.month, month_prefix);
        assert_eq!(report.month.up_bytes, month_up);
        assert_eq!(report.month.down_bytes, month_down);
        assert_eq!(report.total.up_bytes, 1_040);
        assert_eq!(report.total.down_bytes, 2_060);
        assert_eq!(report.selection, NetworkSelection::default());
        assert!(report.enabled);
        assert!(!report.sampling);
        assert!(!report.paused);

        // Merge adds to the existing day and keeps other days intact.
        monitor
            .import_backup(
                &[DailyTraffic {
                    date: today.clone(),
                    up_bytes: 5,
                    down_bytes: 6,
                }],
                crate::database::ImportMode::Merge,
            )
            .unwrap();
        let merged = monitor.report(&today, &today).unwrap();
        assert_eq!(merged.today.up_bytes, 35);
        assert_eq!(merged.today.down_bytes, 46);
        assert_eq!(merged.total.up_bytes, 1_045);

        assert!(monitor
            .import_backup(
                &[DailyTraffic {
                    date: "not-a-date".into(),
                    up_bytes: 1,
                    down_bytes: 1,
                }],
                crate::database::ImportMode::Overwrite,
            )
            .is_err());
        assert!(monitor.report("2026-12-28", "2026-12-01").is_err());
    }

    #[test]
    fn finish_is_idempotent_without_a_running_sampler() {
        let dir = TempDir::new("finish");
        let paused: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
        let monitor = NetworkMonitor::new(
            &dir.join("network.sqlite"),
            &dir.join("network-settings.json"),
            true,
            paused,
        )
        .unwrap();
        monitor.finish().unwrap();
        monitor.finish().unwrap();
        let live = monitor.live();
        assert!(!live.sampling);
        assert_eq!(live.up_bytes_per_sec, 0);
        assert_eq!(live.down_bytes_per_sec, 0);
        assert!(monitor.snapshot().unwrap().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_interfaces_are_unique_and_skip_loopback() {
        let rows = read_interfaces().expect("GetIfTable2 must succeed");
        let mut ids = std::collections::HashSet::new();
        for row in &rows {
            assert!(!row.id.is_empty());
            assert!(ids.insert(row.id.clone()), "duplicate adapter id {}", row.id);
            assert!(!row.name.is_empty());
            assert_ne!(row.if_type, 24, "loopback must be excluded");
        }
    }
}
