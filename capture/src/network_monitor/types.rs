use super::*;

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
pub(super) const MIN_RATE_ELAPSED_MS: u64 = 50;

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

/// Preview/result of importing TrafficMonitor's `history_traffic.dat`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TrafficMonitorImportSummary {
    pub days: usize,
    pub first_date: String,
    pub last_date: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
    /// Dates that already had a stored row and are replaced by the import.
    pub existing_days: usize,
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

pub(super) fn local_today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

pub(super) fn now_epoch_ms() -> i64 {
    Utc::now().timestamp_millis()
}
