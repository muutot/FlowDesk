use crate::reminders::{deliver_toast, ReminderState};
use crate::state::ToastStatus;
use flowdesk::network_monitor::{
    format_budget_bytes, BudgetAlertKind, BudgetBasis, NetworkBudgetAlert, NetworkBudgetEvent,
};
use tauri::Manager;

fn basis_label(basis: BudgetBasis) -> &'static str {
    match basis {
        BudgetBasis::Total => "合计",
        BudgetBasis::Download => "下载",
        BudgetBasis::Upload => "上传",
    }
}

/// Notification title/body for one budget alert. Threshold and forecast
/// alerts share the existing FlowDesk toast identity and reminder switch.
pub(crate) fn alert_notification(alert: &NetworkBudgetAlert) -> (String, String) {
    let used = format_budget_bytes(alert.used_bytes);
    let limit = format_budget_bytes(alert.limit_bytes);
    let basis = basis_label(alert.basis);
    let cycle = format!("{} 至 {}", alert.cycle_start, alert.cycle_end);
    let percent = if alert.limit_bytes > 0 {
        ((alert.used_bytes as u128 * 100) / alert.limit_bytes as u128).min(u32::MAX as u128)
    } else {
        0
    };
    match alert.kind {
        BudgetAlertKind::Threshold => {
            let threshold = alert.threshold_percent.unwrap_or(100);
            if threshold >= 100 {
                let over = alert.used_bytes.saturating_sub(alert.limit_bytes);
                let tail = if over > 0 {
                    format!("已超出 {}", format_budget_bytes(over))
                } else {
                    "已达到月度预算额度".to_string()
                };
                (
                    "FlowDesk · 网络流量已达月度预算".into(),
                    format!(
                        "本周期（{cycle}）{basis}流量 {used} / {limit}（{percent}%），{tail}。"
                    ),
                )
            } else {
                (
                    format!("FlowDesk · 网络流量已用 {threshold}%"),
                    format!(
                        "本周期（{cycle}）{basis}流量已用 {used} / {limit}（{percent}%），达到 {threshold}% 提醒阈值。"
                    ),
                )
            }
        }
        BudgetAlertKind::Forecast => {
            let projected = alert.projected_bytes.unwrap_or(0);
            let over = projected.saturating_sub(alert.limit_bytes);
            (
                "FlowDesk · 预计超出月度预算".into(),
                format!(
                    "按当前趋势预测本周期（{cycle}）{basis}流量约 {}，预算 {limit}（已用 {used}），预计超出 {}。",
                    format_budget_bytes(projected),
                    format_budget_bytes(over)
                ),
            )
        }
    }
}

/// Pure dispatch decision: alerts are persisted regardless of the reminder
/// switch, but toasts are only produced when desktop reminders are enabled.
pub(crate) fn notifications_for_event(
    reminder_enabled: bool,
    event: &NetworkBudgetEvent,
) -> Vec<(String, String)> {
    if !reminder_enabled {
        return Vec::new();
    }
    event.alerts.iter().map(alert_notification).collect()
}

/// Deliver budget notifications using the existing toast helper. Returns the
/// number of notifications attempted.
pub(crate) fn deliver_event_notifications(
    app: &tauri::AppHandle,
    event: &NetworkBudgetEvent,
) -> usize {
    let reminder_enabled = app
        .try_state::<ReminderState>()
        .map(|state| state.get().enabled)
        .unwrap_or(false);
    let notifications = notifications_for_event(reminder_enabled, event);
    let count = notifications.len();
    for (title, body) in notifications {
        if let Err(error) = deliver_toast(app, &title, &body) {
            let message = format!("发送网络流量预算提醒失败：{error}");
            flowdesk::log::log_error("toast", &message);
            if let Some(status) = app.try_state::<ToastStatus>() {
                status.record_error(message);
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk::network_monitor::{
        ForecastMode, NetworkBudgetForecast, NetworkBudgetStatus,
    };

    fn sample_event() -> NetworkBudgetEvent {
        let limit = 1_000 * 1024u64.pow(3);
        let used = 850 * 1024u64.pow(3);
        let status = NetworkBudgetStatus {
            enabled: true,
            limit_bytes: limit,
            cycle_start_day: 1,
            basis: BudgetBasis::Total,
            forecast_mode: ForecastMode::Off,
            cycle_start: "2026-12-01".into(),
            cycle_end: "2026-12-31".into(),
            days_in_cycle: 31,
            elapsed_days: 10,
            up_bytes: 100 * 1024u64.pow(3),
            down_bytes: 750 * 1024u64.pow(3),
            used_bytes: used,
            remaining_bytes: limit - used,
            used_percent: 85,
            triggered: vec!["80".into()],
            forecast: NetworkBudgetForecast {
                mode: ForecastMode::Off,
                available: false,
                projected_bytes: None,
                over_limit: false,
                reason: Some("off".into()),
            },
        };
        let alert = NetworkBudgetAlert {
            key: "80".into(),
            kind: BudgetAlertKind::Threshold,
            threshold_percent: Some(80),
            cycle_start: "2026-12-01".into(),
            cycle_end: "2026-12-31".into(),
            basis: BudgetBasis::Total,
            used_bytes: used,
            limit_bytes: limit,
            projected_bytes: None,
        };
        NetworkBudgetEvent {
            status,
            alerts: vec![alert],
        }
    }

    #[test]
    fn threshold_alerts_include_cycle_basis_usage_and_remaining_context() {
        let event = sample_event();
        assert_eq!(event.alerts.len(), 1);
        let (title, body) = alert_notification(&event.alerts[0]);
        assert_eq!(title, "FlowDesk · 网络流量已用 80%");
        assert!(body.contains("2026-12-01 至 2026-12-31"), "{body}");
        assert!(body.contains("合计流量"), "{body}");
        assert!(body.contains("850 GB / 1000 GB"), "{body}");
        assert!(body.contains("85%"), "{body}");
        assert!(body.contains("达到 80% 提醒阈值"), "{body}");

        let limit_alert = NetworkBudgetAlert {
            key: "100".into(),
            kind: BudgetAlertKind::Threshold,
            threshold_percent: Some(100),
            cycle_start: "2026-12-01".into(),
            cycle_end: "2026-12-31".into(),
            basis: BudgetBasis::Download,
            used_bytes: 1_200 * 1024u64.pow(3),
            limit_bytes: 1_000 * 1024u64.pow(3),
            projected_bytes: None,
        };
        let (title, body) = alert_notification(&limit_alert);
        assert_eq!(title, "FlowDesk · 网络流量已达月度预算");
        assert!(body.contains("下载流量"), "{body}");
        assert!(body.contains("1.17 TB / 1000 GB"), "{body}");
        assert!(body.contains("120%"), "{body}");
        assert!(body.contains("已超出 200 GB"), "{body}");
    }

    #[test]
    fn forecast_alert_reports_projection_and_expected_overage() {
        let alert = NetworkBudgetAlert {
            key: "forecast".into(),
            kind: BudgetAlertKind::Forecast,
            threshold_percent: None,
            cycle_start: "2026-12-01".into(),
            cycle_end: "2026-12-31".into(),
            basis: BudgetBasis::Upload,
            used_bytes: 300 * 1024u64.pow(3),
            limit_bytes: 1_000 * 1024u64.pow(3),
            projected_bytes: Some(1_500 * 1024u64.pow(3)),
        };
        let (title, body) = alert_notification(&alert);
        assert_eq!(title, "FlowDesk · 预计超出月度预算");
        assert!(body.contains("上传流量约 1.46 TB"), "{body}");
        assert!(body.contains("预算 1000 GB"), "{body}");
        assert!(body.contains("已用 300 GB"), "{body}");
        assert!(body.contains("预计超出 500 GB"), "{body}");
    }

    #[test]
    fn reminder_switch_suppresses_toasts_but_alerts_remain_evaluated() {
        let event = sample_event();
        assert!(notifications_for_event(false, &event).is_empty());
        let delivered = notifications_for_event(true, &event);
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, "FlowDesk · 网络流量已用 80%");

        let mut both = event;
        both.alerts.push(NetworkBudgetAlert {
            key: "100".into(),
            kind: BudgetAlertKind::Threshold,
            threshold_percent: Some(100),
            cycle_start: "2026-12-01".into(),
            cycle_end: "2026-12-31".into(),
            basis: BudgetBasis::Total,
            used_bytes: 1_100 * 1024u64.pow(3),
            limit_bytes: 1_000 * 1024u64.pow(3),
            projected_bytes: None,
        });
        assert_eq!(notifications_for_event(true, &both).len(), 2);
        assert_eq!(both.alerts.len(), 2);
    }
}
