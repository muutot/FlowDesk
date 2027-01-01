use super::*;

use crate::runtime::tests::*;

fn daily(date: &str, up_bytes: u64, down_bytes: u64) -> crate::network_monitor::DailyTraffic {
    crate::network_monitor::DailyTraffic {
        date: date.to_string(),
        up_bytes,
        down_bytes,
    }
}

#[test]
fn preview_traffic_monitor_import_reports_coverage_without_writing() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    rt.network
        .import_backup(
            &[
                daily("2026-01-02", 1, 2),
                daily(&today, 5, 6),
                daily("2026-01-05", 7, 8),
            ],
            ImportMode::Overwrite,
        )
        .unwrap();

    // KiB values: up/down; the single-number legacy row counts as download.
    let text = format!(
        "lines: 4\r\n\
         2026/01/01 10/20\r\n\
         2026/01/02 3/4\r\n\
         {} 1/2\r\n\
         2026/01/01 1/1\r\n",
        today.replace('-', "/")
    );
    let summary = rt.preview_traffic_monitor_import(&text).unwrap();
    assert_eq!(summary["days"], 3);
    assert_eq!(summary["first_date"], "2026-01-01");
    assert_eq!(summary["last_date"], today.as_str());
    // 2026-01-01 appears twice and is summed: 11 KiB up, 21 KiB down.
    assert_eq!(summary["up_bytes"], ((11 + 3 + 1) * 1024) as u64);
    assert_eq!(summary["down_bytes"], ((21 + 4 + 2) * 1024) as u64);
    // 2026-01-02 and today already exist; 2026-01-01 does not.
    assert_eq!(summary["existing_days"], 2);

    // Preview is read-only: stored rows and today's live totals are unchanged.
    let report = rt.network_report("2026-01-01", &today).unwrap();
    assert_eq!(report["today"]["up_bytes"], 5);
    assert_eq!(report["days"].as_array().unwrap().len(), 3);
}

#[test]
fn import_traffic_monitor_history_replaces_file_dates_and_keeps_other_days() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    rt.network
        .import_backup(
            &[
                daily("2026-01-02", 1, 2),
                daily("2026-01-05", 7, 8),
                daily(&today, 100, 200),
            ],
            ImportMode::Overwrite,
        )
        .unwrap();

    let text = format!(
        "lines: 3\r\n\
         2026/01/01 10/20\r\n\
         2026/01/02 3/4\r\n\
         {} 50/60\r\n",
        today.replace('-', "/")
    );
    let summary = rt.import_traffic_monitor_history(&text).unwrap();
    assert_eq!(summary["days"], 3);
    assert_eq!(summary["existing_days"], 2);

    let report = rt.network_report("2026-01-01", &today).unwrap();
    let days = report["days"].as_array().unwrap();
    let dates: Vec<&str> = days
        .iter()
        .map(|d| d["date"].as_str().unwrap())
        .collect();
    assert_eq!(dates, vec!["2026-01-01", "2026-01-02", "2026-01-05", &today]);
    assert_eq!(days[0]["up_bytes"], 10 * 1024);
    assert_eq!(days[0]["down_bytes"], 20 * 1024);
    assert_eq!(days[1]["up_bytes"], 3 * 1024);
    assert_eq!(days[1]["down_bytes"], 4 * 1024);
    // Dates absent from the file keep FlowDesk's recorded values.
    assert_eq!(days[2]["up_bytes"], 7);
    assert_eq!(days[2]["down_bytes"], 8);
    // Today's in-memory totals follow the imported row.
    assert_eq!(report["today"]["up_bytes"], 50 * 1024);
    assert_eq!(report["today"]["down_bytes"], 60 * 1024);
    let live = rt.network.live();
    assert_eq!(live.today_up_bytes, 50 * 1024);
    assert_eq!(live.today_down_bytes, 60 * 1024);
    assert!(!rt.network.has_pending());
    // Importing the same file again is idempotent.
    rt.import_traffic_monitor_history(&text).unwrap();
    let report = rt.network_report("2026-01-01", &today).unwrap();
    assert_eq!(report["today"]["up_bytes"], 50 * 1024);
    assert_eq!(report["days"].as_array().unwrap().len(), 4);
    // The pause flag used by the guard is restored.
    assert!(!rt.data.read().paused);
}

#[test]
fn import_traffic_monitor_history_without_today_updates_store_but_keeps_today_live() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    rt.network
        .import_backup(&[daily(&today, 100, 200)], ImportMode::Overwrite)
        .unwrap();

    let summary = rt
        .import_traffic_monitor_history("lines: 1\r\n2026/01/03 1/2\r\n")
        .unwrap();
    assert_eq!(summary["days"], 1);
    assert_eq!(summary["existing_days"], 0);
    let report = rt.network_report("2026-01-03", &today).unwrap();
    assert_eq!(report["today"]["up_bytes"], 100);
    assert_eq!(report["today"]["down_bytes"], 200);
    assert_eq!(report["days"][0]["date"], "2026-01-03");
    // Today was never in the file, so live totals stay as they were.
    let live = rt.network.live();
    assert_eq!(live.today_up_bytes, 100);
    assert_eq!(live.today_down_bytes, 200);
}

#[test]
fn import_traffic_monitor_history_rejects_bad_files_and_leaves_data_untouched() {
    let rt = runtime();
    rt.network
        .import_backup(&[daily("2026-01-02", 1, 2)], ImportMode::Overwrite)
        .unwrap();
    let before = rt.network_report("2026-01-01", "2026-12-31").unwrap();

    for bad in [
        "",
        "lines: 1\r\nnot a row\r\n",
        "lines: 1\r\n2026/13/40 1/2\r\n",
        "lines: 1\r\n2026/01/02 0/0\r\n",
        "lines: 1\r\n2026/01/02 -1/2\r\n",
    ] {
        assert!(
            rt.import_traffic_monitor_history(bad).is_err(),
            "expected error for {bad:?}"
        );
        assert!(rt.preview_traffic_monitor_import(bad).is_err());
    }
    let after = rt.network_report("2026-01-01", "2026-12-31").unwrap();
    assert_eq!(after["days"], before["days"]);
    assert_eq!(after["total"], before["total"]);
    assert!(!rt.data.read().paused);
}

#[test]
fn export_network_traffic_formats_trafficmonitor_and_csv() {
    let rt = runtime();
    assert!(rt.export_network_traffic("trafficmonitor").is_err());
    assert!(rt.export_network_traffic("csv").is_err());

    rt.network
        .import_backup(
            &[
                daily("2026-01-02", 10 * 1024, 20 * 1024),
                daily("2026-01-01", 1023, 0),
                daily("2026-01-03", 3 * 1024 + 7, 4 * 1024 + 9),
            ],
            ImportMode::Overwrite,
        )
        .unwrap();

    let dat = rt.export_network_traffic("trafficmonitor").unwrap();
    assert_eq!(
        dat,
        "lines: \"2\"\r\n2026/01/03 3/4\r\n2026/01/02 10/20\r\n"
    );
    // CSV keeps every recorded day and exact bytes in ascending order.
    let csv = rt.export_network_traffic("csv").unwrap();
    assert_eq!(
        csv,
        "\u{feff}\"date\",\"up_bytes\",\"down_bytes\"\r\n\
         \"2026-01-01\",\"1023\",\"0\"\r\n\
         \"2026-01-02\",\"10240\",\"20480\"\r\n\
         \"2026-01-03\",\"3079\",\"4105\"\r\n"
    );
    assert!(rt.export_network_traffic("xml").is_err());
}

#[test]
fn network_import_acquires_operation_before_pausing() {
    let rt = Arc::new(runtime());
    let guard = rt.operation.lock();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let worker = rt.clone();
    let handle = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        worker.import_traffic_monitor_history("lines: 1\r\n2026/01/03 1/2\r\n")
    });
    started_rx.recv().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(
        !rt.data.read().paused,
        "network import must not pause before holding the operation lock"
    );
    drop(guard);
    handle.join().unwrap().unwrap();
    assert!(!rt.data.read().paused);
}

#[test]
fn failed_traffic_import_restores_pause_and_notifies_watchers() {
    let rt = runtime();
    let _ = rt.network.take_wake_for_test();
    let mut rx = rt.change_receiver();
    rx.borrow_and_update();
    rt.network.block_writes_for_test();
    let result = rt.import_traffic_monitor_history("lines: 1\r\n2026/01/03 1/2\r\n");
    rt.network.unblock_writes_for_test();
    assert!(result.is_err());
    assert!(
        !rt.data.read().paused,
        "previous paused state must be restored"
    );
    assert!(
        rx.has_changed().unwrap(),
        "failed traffic import must still notify subscribers"
    );
    assert!(
        rt.network.take_wake_for_test(),
        "failed traffic import must wake the network sampler"
    );
}

#[test]
fn set_network_budget_updates_report_and_rejects_invalid_values() {
    let rt = runtime();
    let status = rt
        .set_network_budget(true, 10 * 1024 * 1024 * 1024, 5, "download", "rolling7")
        .unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["limit_bytes"], 10 * 1024u64 * 1024 * 1024);
    assert_eq!(status["cycle_start_day"], 5);
    assert_eq!(status["basis"], "download");
    assert_eq!(status["forecast_mode"], "rolling7");

    let report = rt.network_report("2000-01-01", "2000-12-31").unwrap();
    assert_eq!(report["budget"]["enabled"], true);
    assert_eq!(report["budget"]["limit_bytes"], 10 * 1024u64 * 1024 * 1024);
    assert_eq!(report["budget"]["cycle_start_day"], 5);
    assert_eq!(report["budget"]["basis"], "download");
    assert_eq!(report["budget"]["forecast_mode"], "rolling7");
    assert!(report["budget"]["forecast"].is_object());

    // Invalid input is rejected before changing the stored settings.
    assert!(rt
        .set_network_budget(true, 0, 5, "download", "rolling7")
        .is_err());
    assert!(rt
        .set_network_budget(true, 1_024, 29, "total", "off")
        .is_err());
    assert!(rt
        .set_network_budget(true, 1_024, 1, "bogus", "off")
        .is_err());
    assert!(rt
        .set_network_budget(true, 1_024, 1, "total", "bogus")
        .is_err());
    assert_eq!(
        rt.network.budget_settings().limit_bytes,
        10 * 1024 * 1024 * 1024
    );

    let reset = rt.reset_network_budget_alerts().unwrap();
    assert_eq!(reset["enabled"], true);
    assert!(reset["triggered"].as_array().unwrap().is_empty());
}
