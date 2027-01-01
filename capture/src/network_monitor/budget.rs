use std::collections::BTreeMap;

use chrono::{Datelike, Duration as ChronoDuration, NaiveDate};
use serde::{Deserialize, Serialize};

use super::*;

/// Allowed billing-cycle start days. Limiting the start to 1–28 avoids
/// month-end clamping ambiguity: every calendar month has these days.
pub const BUDGET_MIN_CYCLE_START_DAY: u8 = 1;
pub const BUDGET_MAX_CYCLE_START_DAY: u8 = 28;
/// Upper bound for a monthly budget (1024 TB), keeping conversions well
/// inside JavaScript's safe integer range.
pub const BUDGET_MAX_LIMIT_BYTES: u64 = 1024 * 1024 * 1024 * 1024 * 1024;
pub const BUDGET_WARN_PERCENT: u32 = 80;
pub const BUDGET_LIMIT_PERCENT: u32 = 100;
pub const BUDGET_TRIGGER_WARN: &str = "80";
pub const BUDGET_TRIGGER_LIMIT: &str = "100";
pub const BUDGET_TRIGGER_FORECAST: &str = "forecast";
const MAX_ALERT_CYCLES: usize = 24;
const FORECAST_MIN_ACTIVE_DAYS: u32 = 2;
const FORECAST_ROLLING_DAYS: i64 = 7;
const FORECAST_REASON_DISABLED: &str = "disabled";
const FORECAST_REASON_OFF: &str = "off";
const FORECAST_REASON_INSUFFICIENT: &str = "insufficient_data";

/// Which traffic direction counts toward the monthly budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetBasis {
    #[default]
    Total,
    Download,
    Upload,
}

impl BudgetBasis {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "total" => Ok(Self::Total),
            "download" => Ok(Self::Download),
            "upload" => Ok(Self::Upload),
            _ => Err(format!("未知的预算统计口径：{value}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Total => "total",
            Self::Download => "download",
            Self::Upload => "upload",
        }
    }

    pub(super) fn amount(self, up_bytes: u64, down_bytes: u64) -> u64 {
        match self {
            Self::Total => up_bytes.saturating_add(down_bytes),
            Self::Download => down_bytes,
            Self::Upload => up_bytes,
        }
    }
}

/// Optional end-of-cycle overrun forecast mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForecastMode {
    #[default]
    Off,
    Rolling7,
    CurrentRate,
}

impl ForecastMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "rolling7" => Ok(Self::Rolling7),
            "current_rate" => Ok(Self::CurrentRate),
            _ => Err(format!("未知的预算预测方式：{value}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Rolling7 => "rolling7",
            Self::CurrentRate => "current_rate",
        }
    }
}

/// Persisted monthly budget configuration. `serde(default)` keeps older
/// `network-settings.json` files readable after the fields were added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkBudgetSettings {
    pub enabled: bool,
    pub limit_bytes: u64,
    pub cycle_start_day: u8,
    pub basis: BudgetBasis,
    pub forecast_mode: ForecastMode,
}

impl Default for NetworkBudgetSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            limit_bytes: 0,
            cycle_start_day: BUDGET_MIN_CYCLE_START_DAY,
            basis: BudgetBasis::Total,
            forecast_mode: ForecastMode::Off,
        }
    }
}

impl NetworkBudgetSettings {
    /// Strict validation for user input: invalid values are rejected instead
    /// of silently changed.
    pub fn validate(self) -> Result<Self, String> {
        if !(BUDGET_MIN_CYCLE_START_DAY..=BUDGET_MAX_CYCLE_START_DAY)
            .contains(&self.cycle_start_day)
        {
            return Err(format!(
                "计费周期起始日必须在 {}–{} 之间",
                BUDGET_MIN_CYCLE_START_DAY, BUDGET_MAX_CYCLE_START_DAY
            ));
        }
        if self.limit_bytes > BUDGET_MAX_LIMIT_BYTES {
            return Err("月度预算不能超过 1024 TB".into());
        }
        if self.enabled && self.limit_bytes == 0 {
            return Err("启用月度预算时必须设置大于 0 的额度".into());
        }
        Ok(self)
    }

    /// Mutable-input validation for command parameters.
    pub fn from_parts(
        enabled: bool,
        limit_bytes: u64,
        cycle_start_day: u8,
        basis: &str,
        forecast_mode: &str,
    ) -> Result<Self, String> {
        Self {
            enabled,
            limit_bytes,
            cycle_start_day,
            basis: BudgetBasis::parse(basis)?,
            forecast_mode: ForecastMode::parse(forecast_mode)?,
        }
        .validate()
    }

    /// Fail-safe normalization when reading a settings file from disk: clamp
    /// the cycle day and disable an enabled budget with a zero limit instead
    /// of refusing to start the sampler.
    pub fn sanitized(self) -> Self {
        let cycle_start_day = self
            .cycle_start_day
            .clamp(BUDGET_MIN_CYCLE_START_DAY, BUDGET_MAX_CYCLE_START_DAY);
        let limit_bytes = self.limit_bytes.min(BUDGET_MAX_LIMIT_BYTES);
        Self {
            enabled: self.enabled && limit_bytes > 0,
            limit_bytes,
            cycle_start_day,
            ..self
        }
    }
}

/// Persisted record of thresholds already delivered, keyed by the cycle's
/// local start date (`YYYY-MM-DD`). Keying by cycle date makes clock rollback
/// and forward jumps safe: returning to an earlier date in the same cycle
/// finds the existing entry and never re-fires; a different cycle has its own
/// entry. Only the most recent cycles are retained.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BudgetAlertState {
    cycles: BTreeMap<String, Vec<String>>,
}

impl BudgetAlertState {
    pub fn clear(&mut self) {
        self.cycles.clear();
    }

    pub fn reset_cycle(&mut self, cycle_start: &str) {
        self.cycles.remove(cycle_start);
    }

    pub fn triggered(&self, cycle_start: &str) -> Vec<String> {
        let Some(keys) = self.cycles.get(cycle_start) else {
            return Vec::new();
        };
        [
            BUDGET_TRIGGER_WARN,
            BUDGET_TRIGGER_LIMIT,
            BUDGET_TRIGGER_FORECAST,
        ]
        .into_iter()
        .filter(|key| keys.iter().any(|stored| stored == key))
        .map(str::to_string)
        .collect()
    }

    fn mark(&mut self, cycle_start: &str, key: &str) {
        let keys = self.cycles.entry(cycle_start.to_string()).or_default();
        if !keys.iter().any(|stored| stored == key) {
            keys.push(key.to_string());
        }
    }

    fn prune(&mut self, current_cycle_start: &str) {
        let limit = if self.cycles.contains_key(current_cycle_start) {
            MAX_ALERT_CYCLES
        } else {
            MAX_ALERT_CYCLES.saturating_sub(1)
        };
        while self.cycles.len() > limit {
            let oldest = self
                .cycles
                .keys()
                .find(|key| key.as_str() != current_cycle_start)
                .cloned();
            match oldest {
                Some(key) => {
                    self.cycles.remove(&key);
                }
                None => break,
            }
        }
    }

    /// Drop unknown keys and keep the newest cycles when reading hand-edited
    /// or older files.
    pub fn sanitized(mut self) -> Self {
        for keys in self.cycles.values_mut() {
            keys.retain(|key| {
                matches!(
                    key.as_str(),
                    BUDGET_TRIGGER_WARN | BUDGET_TRIGGER_LIMIT | BUDGET_TRIGGER_FORECAST
                )
            });
        }
        self.cycles.retain(|_, keys| !keys.is_empty());
        while self.cycles.len() > MAX_ALERT_CYCLES {
            if let Some(oldest) = self.cycles.keys().next().cloned() {
                self.cycles.remove(&oldest);
            } else {
                break;
            }
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkBudgetForecast {
    pub mode: ForecastMode,
    pub available: bool,
    /// Projected usage at the end of the current cycle, when available.
    pub projected_bytes: Option<u64>,
    pub over_limit: bool,
    /// `disabled`, `off`, `insufficient_data`, or omitted when available.
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkBudgetStatus {
    pub enabled: bool,
    pub limit_bytes: u64,
    pub cycle_start_day: u8,
    pub basis: BudgetBasis,
    pub forecast_mode: ForecastMode,
    pub cycle_start: String,
    pub cycle_end: String,
    pub days_in_cycle: u32,
    pub elapsed_days: u32,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub used_bytes: u64,
    pub remaining_bytes: u64,
    pub used_percent: u32,
    /// Threshold keys already delivered in this cycle: `80`, `100`,
    /// `forecast`.
    pub triggered: Vec<String>,
    pub forecast: NetworkBudgetForecast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetAlertKind {
    Threshold,
    Forecast,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkBudgetAlert {
    pub key: String,
    pub kind: BudgetAlertKind,
    pub threshold_percent: Option<u8>,
    pub cycle_start: String,
    pub cycle_end: String,
    pub basis: BudgetBasis,
    pub used_bytes: u64,
    pub limit_bytes: u64,
    pub projected_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkBudgetEvent {
    pub status: NetworkBudgetStatus,
    pub alerts: Vec<NetworkBudgetAlert>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetEvaluation {
    pub status: NetworkBudgetStatus,
    pub alerts: Vec<NetworkBudgetAlert>,
    pub state_changed: bool,
}

struct BudgetSnapshot {
    cycle_start_date: NaiveDate,
    cycle_end_date: NaiveDate,
    days_in_cycle: u32,
    elapsed_days: u32,
    up_bytes: u64,
    down_bytes: u64,
    used_bytes: u64,
    remaining_bytes: u64,
    used_percent: u32,
    forecast: NetworkBudgetForecast,
}

fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + delta;
    (
        total.div_euclid(12),
        total.rem_euclid(12) as u32 + 1,
    )
}

/// Inclusive billing-cycle bounds for a cycle starting on `cycle_start_day`
/// (1–28) containing `today`. Out-of-range start days are clamped rather than
/// failing so read-only status/report calls never error on older files.
pub fn budget_cycle_bounds(cycle_start_day: u8, today: NaiveDate) -> (NaiveDate, NaiveDate, u32) {
    let start_day = cycle_start_day.clamp(
        BUDGET_MIN_CYCLE_START_DAY,
        BUDGET_MAX_CYCLE_START_DAY,
    ) as u32;
    let (start_year, start_month) = if today.day() >= start_day {
        (today.year(), today.month())
    } else {
        shift_month(today.year(), today.month(), -1)
    };
    let start = NaiveDate::from_ymd_opt(start_year, start_month, start_day)
        .expect("cycle start day is at most 28");
    let (next_year, next_month) = shift_month(start_year, start_month, 1);
    let next_start = NaiveDate::from_ymd_opt(next_year, next_month, start_day)
        .expect("cycle start day is at most 28");
    let end = next_start - ChronoDuration::days(1);
    let days = ((end - start).num_days() + 1).max(1) as u32;
    (start, end, days)
}

fn rounded_projection(sum: u64, total_days: u32, elapsed_days: u32) -> u64 {
    if elapsed_days == 0 {
        return 0;
    }
    let numerator = sum as u128 * total_days as u128;
    let rounding = elapsed_days as u128 / 2;
    ((numerator + rounding) / elapsed_days as u128).min(u64::MAX as u128) as u64
}

fn unavailable_forecast(mode: ForecastMode, reason: &str) -> NetworkBudgetForecast {
    NetworkBudgetForecast {
        mode,
        available: false,
        projected_bytes: None,
        over_limit: false,
        reason: Some(reason.to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_forecast(
    settings: &NetworkBudgetSettings,
    used_to_date: u64,
    active_days_to_date: u32,
    rolling7_sum: u64,
    rolling7_active_days: u32,
    rolling7_window_days: u32,
    days_in_cycle: u32,
    elapsed_days: u32,
) -> NetworkBudgetForecast {
    let mode = settings.forecast_mode;
    if !settings.enabled {
        return unavailable_forecast(mode, FORECAST_REASON_DISABLED);
    }
    if mode == ForecastMode::Off {
        return unavailable_forecast(mode, FORECAST_REASON_OFF);
    }
    let (sum, window_days, active_days) = match mode {
        ForecastMode::Off => unreachable!("handled above"),
        ForecastMode::Rolling7 => (rolling7_sum, rolling7_window_days, rolling7_active_days),
        ForecastMode::CurrentRate => (used_to_date, elapsed_days, active_days_to_date),
    };
    // Sparse data (fewer than two active days in the window) is fail-closed:
    // never extrapolate one burst across the whole cycle and raise a false
    // overrun warning.
    if window_days < FORECAST_MIN_ACTIVE_DAYS || active_days < FORECAST_MIN_ACTIVE_DAYS {
        return unavailable_forecast(mode, FORECAST_REASON_INSUFFICIENT);
    }
    let projected = rounded_projection(sum, days_in_cycle, window_days);
    let over_limit = settings.limit_bytes > 0 && projected > settings.limit_bytes;
    NetworkBudgetForecast {
        mode,
        available: true,
        projected_bytes: Some(projected),
        over_limit,
        reason: None,
    }
}

fn budget_snapshot(
    settings: &NetworkBudgetSettings,
    days: &BTreeMap<String, DailyTraffic>,
    today: NaiveDate,
) -> BudgetSnapshot {
    let cycle_start_day = settings
        .cycle_start_day
        .clamp(BUDGET_MIN_CYCLE_START_DAY, BUDGET_MAX_CYCLE_START_DAY);
    let (cycle_start_date, cycle_end_date, days_in_cycle) =
        budget_cycle_bounds(cycle_start_day, today);
    let cycle_start_key = cycle_start_date.format("%Y-%m-%d").to_string();
    let cycle_end_key = cycle_end_date.format("%Y-%m-%d").to_string();
    let today_key = today.format("%Y-%m-%d").to_string();
    let elapsed_days = ((today - cycle_start_date).num_days().max(0) + 1) as u32;
    let rolling_start_date = {
        let candidate = today - ChronoDuration::days(FORECAST_ROLLING_DAYS - 1);
        if candidate < cycle_start_date {
            cycle_start_date
        } else {
            candidate
        }
    };
    let rolling_start_key = rolling_start_date.format("%Y-%m-%d").to_string();
    let rolling7_window_days = ((today - rolling_start_date).num_days().max(0) + 1) as u32;

    let mut up_bytes = 0u64;
    let mut down_bytes = 0u64;
    let mut used_bytes = 0u64;
    let mut used_to_date = 0u64;
    let mut active_days_to_date = 0u32;
    let mut rolling7_sum = 0u64;
    let mut rolling7_active_days = 0u32;
    for row in days.values() {
        if row.date.as_str() < cycle_start_key.as_str()
            || row.date.as_str() > cycle_end_key.as_str()
        {
            continue;
        }
        up_bytes = up_bytes.saturating_add(row.up_bytes);
        down_bytes = down_bytes.saturating_add(row.down_bytes);
        let amount = settings.basis.amount(row.up_bytes, row.down_bytes);
        used_bytes = used_bytes.saturating_add(amount);
        if row.date.as_str() <= today_key.as_str() {
            used_to_date = used_to_date.saturating_add(amount);
            if amount > 0 {
                active_days_to_date = active_days_to_date.saturating_add(1);
            }
            if row.date.as_str() >= rolling_start_key.as_str() {
                rolling7_sum = rolling7_sum.saturating_add(amount);
                if amount > 0 {
                    rolling7_active_days = rolling7_active_days.saturating_add(1);
                }
            }
        }
    }
    let remaining_bytes = settings.limit_bytes.saturating_sub(used_bytes);
    let used_percent = if settings.limit_bytes > 0 {
        ((used_bytes as u128 * 100) / settings.limit_bytes as u128).min(u32::MAX as u128) as u32
    } else {
        0
    };
    let forecast = build_forecast(
        settings,
        used_to_date,
        active_days_to_date,
        rolling7_sum,
        rolling7_active_days,
        rolling7_window_days,
        days_in_cycle,
        elapsed_days,
    );
    BudgetSnapshot {
        cycle_start_date,
        cycle_end_date,
        days_in_cycle,
        elapsed_days,
        up_bytes,
        down_bytes,
        used_bytes,
        remaining_bytes,
        used_percent,
        forecast,
    }
}

fn status_from_snapshot(
    settings: &NetworkBudgetSettings,
    snapshot: &BudgetSnapshot,
    triggered: Vec<String>,
) -> NetworkBudgetStatus {
    NetworkBudgetStatus {
        enabled: settings.enabled,
        limit_bytes: settings.limit_bytes,
        cycle_start_day: settings
            .cycle_start_day
            .clamp(BUDGET_MIN_CYCLE_START_DAY, BUDGET_MAX_CYCLE_START_DAY),
        basis: settings.basis,
        forecast_mode: settings.forecast_mode,
        cycle_start: snapshot.cycle_start_date.format("%Y-%m-%d").to_string(),
        cycle_end: snapshot.cycle_end_date.format("%Y-%m-%d").to_string(),
        days_in_cycle: snapshot.days_in_cycle,
        elapsed_days: snapshot.elapsed_days,
        up_bytes: snapshot.up_bytes,
        down_bytes: snapshot.down_bytes,
        used_bytes: snapshot.used_bytes,
        remaining_bytes: snapshot.remaining_bytes,
        used_percent: snapshot.used_percent,
        triggered,
        forecast: snapshot.forecast.clone(),
    }
}

fn threshold_reached(used_bytes: u64, limit_bytes: u64, percent: u32) -> bool {
    limit_bytes > 0 && used_bytes as u128 * 100 >= limit_bytes as u128 * percent as u128
}

fn alert_for_key(key: &str, snapshot: &BudgetSnapshot, settings: &NetworkBudgetSettings) -> NetworkBudgetAlert {
    let cycle_start = snapshot.cycle_start_date.format("%Y-%m-%d").to_string();
    let cycle_end = snapshot.cycle_end_date.format("%Y-%m-%d").to_string();
    match key {
        BUDGET_TRIGGER_WARN | BUDGET_TRIGGER_LIMIT => {
            let percent = if key == BUDGET_TRIGGER_WARN {
                BUDGET_WARN_PERCENT
            } else {
                BUDGET_LIMIT_PERCENT
            };
            NetworkBudgetAlert {
                key: key.to_string(),
                kind: BudgetAlertKind::Threshold,
                threshold_percent: Some(percent as u8),
                cycle_start,
                cycle_end,
                basis: settings.basis,
                used_bytes: snapshot.used_bytes,
                limit_bytes: settings.limit_bytes,
                projected_bytes: None,
            }
        }
        _ => NetworkBudgetAlert {
            key: BUDGET_TRIGGER_FORECAST.to_string(),
            kind: BudgetAlertKind::Forecast,
            threshold_percent: None,
            cycle_start,
            cycle_end,
            basis: settings.basis,
            used_bytes: snapshot.used_bytes,
            limit_bytes: settings.limit_bytes,
            projected_bytes: snapshot.forecast.projected_bytes,
        },
    }
}

/// Current budget status without mutating the persisted alert state.
pub fn budget_status(
    settings: &NetworkBudgetSettings,
    state: &BudgetAlertState,
    days: &BTreeMap<String, DailyTraffic>,
    today: NaiveDate,
) -> NetworkBudgetStatus {
    let snapshot = budget_snapshot(settings, days, today);
    let cycle_start = snapshot.cycle_start_date.format("%Y-%m-%d").to_string();
    let triggered = state.triggered(&cycle_start);
    status_from_snapshot(settings, &snapshot, triggered)
}

/// Evaluate thresholds for the current cycle. Each of `80`, `100` and
/// `forecast` is returned at most once per billing cycle; the caller persists
/// the mutated state and delivers the returned alerts.
pub fn evaluate_budget(
    settings: &NetworkBudgetSettings,
    state: &mut BudgetAlertState,
    days: &BTreeMap<String, DailyTraffic>,
    today: NaiveDate,
) -> BudgetEvaluation {
    let snapshot = budget_snapshot(settings, days, today);
    let cycle_start = snapshot.cycle_start_date.format("%Y-%m-%d").to_string();
    let mut status = status_from_snapshot(settings, &snapshot, state.triggered(&cycle_start));
    let before = state.clone();
    let mut alerts = Vec::new();
    if settings.enabled && settings.limit_bytes > 0 {
        let mut new_keys: Vec<&'static str> = Vec::new();
        if threshold_reached(status.used_bytes, status.limit_bytes, BUDGET_WARN_PERCENT)
            && !status.triggered.iter().any(|key| key == BUDGET_TRIGGER_WARN)
        {
            new_keys.push(BUDGET_TRIGGER_WARN);
        }
        if threshold_reached(status.used_bytes, status.limit_bytes, BUDGET_LIMIT_PERCENT)
            && !status.triggered.iter().any(|key| key == BUDGET_TRIGGER_LIMIT)
        {
            new_keys.push(BUDGET_TRIGGER_LIMIT);
        }
        // A forecast alert is redundant once the actual limit has already
        // been reached; 80%/100% are delivered instead.
        let forecast_due = status.forecast.available
            && status.forecast.over_limit
            && status.used_bytes < status.limit_bytes
            && !status
                .triggered
                .iter()
                .any(|key| key == BUDGET_TRIGGER_FORECAST);
        if forecast_due {
            new_keys.push(BUDGET_TRIGGER_FORECAST);
        }
        for key in new_keys {
            state.mark(&cycle_start, key);
            alerts.push(alert_for_key(key, &snapshot, settings));
        }
        state.prune(&cycle_start);
        if !alerts.is_empty() {
            status.triggered = state.triggered(&cycle_start);
        }
    }
    BudgetEvaluation {
        status,
        alerts,
        state_changed: *state != before,
    }
}

/// Whether a sampler tick may evaluate budget thresholds. Paused ticks, the
/// pause transition tick, ticks without newly selected traffic, disabled
/// budgets and disabled network collection never raise alerts. Failed
/// interface reads never reach this check.
pub(super) fn budget_tick_triggered(
    network_enabled: bool,
    budget_enabled: bool,
    paused: bool,
    going_to_pause: bool,
    tick_up_bytes: u64,
    tick_down_bytes: u64,
) -> bool {
    network_enabled
        && budget_enabled
        && !paused
        && !going_to_pause
        && (tick_up_bytes > 0 || tick_down_bytes > 0)
}

/// Binary (1024-based) byte formatting shared with desktop notifications and
/// the tray menu, matching the UI's display units.
pub fn format_budget_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes == 0 {
        return "0 B".into();
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    let digits = if value >= 100.0 {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };
    format!("{:.*} {}", digits, value, UNITS[unit])
}
