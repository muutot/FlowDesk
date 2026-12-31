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
    for bad in ["2026-13-01", "2026-1-5", "2026- 1-05", "+2026-01-05"] {
        assert!(
            validate_backup_rows(&[DailyTraffic {
                date: bad.into(),
                up_bytes: 0,
                down_bytes: 0,
            }])
            .is_err(),
            "{bad:?} must be rejected"
        );
    }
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
fn selection_save_is_atomic_and_load_falls_back_to_auto() {
    let dir = TempDir::new("settings-atomic");
    let path = dir.join("network-settings.json");
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);

    assert_eq!(load_selection(&path), SelectionMode::Auto);

    let selected = NetworkSelection {
        mode: "specific".into(),
        adapter: Some("{ABC-123}".into()),
    };
    save_selection(&path, &selected).unwrap();
    assert_eq!(
        load_selection(&path),
        SelectionMode::Specific("{ABC-123}".into())
    );
    assert!(!tmp.exists(), "successful save must not leave a temp file");

    let before = std::fs::read_to_string(&path).unwrap();
    std::fs::create_dir(&tmp).unwrap();
    let err = save_selection(
        &path,
        &NetworkSelection {
            mode: "all".into(),
            adapter: None,
        },
    )
    .expect_err("an unwritable temp path must fail the save");
    assert!(err.contains("无法保存网络流量设置"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "failed save must preserve the existing valid settings"
    );
    assert_eq!(
        load_selection(&path),
        SelectionMode::Specific("{ABC-123}".into())
    );
    std::fs::remove_dir(&tmp).unwrap();

    std::fs::write(&path, "{not json").unwrap();
    assert_eq!(load_selection(&path), SelectionMode::Auto);
    std::fs::write(&path, r#"{"selection":{"mode":"bogus"}}"#).unwrap();
    assert_eq!(load_selection(&path), SelectionMode::Auto);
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

    // 366 inclusive days still returns daily rows.
    let year = monitor.report("2020-01-02", "2021-01-01").unwrap();
    assert_eq!(year.start, "2020-01-02");
    assert_eq!(year.days.len(), 1);
    assert_eq!(year.range_up_bytes, 1_000);
    assert_eq!(year.range_down_bytes, 2_000);

    // Ranges longer than a year are accepted and keep aggregate totals and
    // the effective start, but skip the daily series entirely.
    let long = monitor.report("2019-01-01", &today).unwrap();
    assert_eq!(long.start, "2020-01-02");
    assert_eq!(long.end, today);
    assert!(long.days.is_empty());
    assert_eq!(long.range_up_bytes, 1_040);
    assert_eq!(long.range_down_bytes, 2_060);

    // A range without traffic keeps the chosen start and returns no rows.
    let empty = monitor.report("2018-01-01", "2018-12-31").unwrap();
    assert_eq!(empty.start, "2018-01-01");
    assert_eq!(empty.end, "2018-12-31");
    assert!(empty.days.is_empty());
    assert_eq!(empty.range_up_bytes, 0);
    assert_eq!(empty.range_down_bytes, 0);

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
fn monitor_report_uses_effective_start_for_the_daily_series_cutoff() {
    let dir = TempDir::new("report_effective_start");
    let store_path = dir.join("network.sqlite");
    let settings_path = dir.join("network-settings.json");
    let paused: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
    let monitor = NetworkMonitor::new(&store_path, &settings_path, true, paused).unwrap();
    monitor
        .import_backup(
            &[
                DailyTraffic {
                    date: "2020-03-01".into(),
                    up_bytes: 5,
                    down_bytes: 7,
                },
                DailyTraffic {
                    date: "2020-12-31".into(),
                    up_bytes: 11,
                    down_bytes: 13,
                },
            ],
            crate::database::ImportMode::Overwrite,
        )
        .unwrap();

    // Requested range is over one year, but all traffic fits within 366
    // effective days, so daily rows and totals must still be returned.
    let effective = monitor.report("2019-01-01", "2020-12-31").unwrap();
    assert_eq!(effective.start, "2020-03-01");
    assert_eq!(effective.end, "2020-12-31");
    assert_eq!(effective.days.len(), 2);
    assert_eq!(effective.days[0].date, "2020-03-01");
    assert_eq!(effective.days[1].date, "2020-12-31");
    assert_eq!(effective.range_up_bytes, 16);
    assert_eq!(effective.range_down_bytes, 20);

    // Once the effective span itself exceeds a year, daily rows stay empty
    // while aggregate totals still include every in-range day.
    monitor
        .import_backup(
            &[DailyTraffic {
                date: "2019-06-01".into(),
                up_bytes: 1,
                down_bytes: 1,
            }],
            crate::database::ImportMode::Merge,
        )
        .unwrap();
    let over_year = monitor.report("2019-01-01", "2020-12-31").unwrap();
    assert_eq!(over_year.start, "2019-06-01");
    assert!(over_year.days.is_empty());
    assert_eq!(over_year.range_up_bytes, 17);
    assert_eq!(over_year.range_down_bytes, 21);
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

#[test]
fn live_publish_skips_notification_when_only_timestamp_changes() {
    let dir = TempDir::new("live-publish");
    let paused: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
    let monitor = NetworkMonitor::new(
        &dir.join("network.sqlite"),
        &dir.join("network-settings.json"),
        true,
        paused,
    )
    .unwrap();
    let mut rx = monitor.subscribe_live();
    let _ = rx.borrow_and_update();
    let mut live = monitor.live();

    // An idle tick advances at_ms but nothing subscribers render.
    live.at_ms += 5_000;
    monitor.publish_live_for_test(live.clone());
    assert!(!rx.has_changed().unwrap());
    assert_eq!(rx.borrow().at_ms, live.at_ms);

    // A meaningful field change still notifies with the latest timestamp.
    live.down_bytes_per_sec = 4_096;
    live.at_ms += 1_000;
    monitor.publish_live_for_test(live.clone());
    assert!(rx.has_changed().unwrap());
    let seen = rx.borrow_and_update().clone();
    assert_eq!(seen.down_bytes_per_sec, 4_096);
    assert_eq!(seen.at_ms, live.at_ms);
}

#[test]
fn traffic_monitor_history_parses_kib_rows_skips_invalid_and_sums_duplicates() {
    let text = "\u{feff}lines: 10\r\n\
        2026/01/02 10/20\r\n\
        2026/01/01 1/2\n\
        2026/01/01 3/4\r\n\
        2026/01/03 5\r\n\
        2026/01/04 0/0\r\n\
        not a row\r\n\
        2026/02/30 1/2\r\n\
        2026/01/05 x/y\r\n\
        2026/01/06 1/2/3\r\n\
        2099/01/01 1/2\r\n";
    let rows = parse_traffic_monitor_history(text, "2026-12-29").unwrap();
    assert_eq!(
        rows,
        vec![
            DailyTraffic {
                date: "2026-01-01".into(),
                up_bytes: 4 * 1024,
                down_bytes: 6 * 1024,
            },
            DailyTraffic {
                date: "2026-01-02".into(),
                up_bytes: 10 * 1024,
                down_bytes: 20 * 1024,
            },
            // Legacy rows with a single value counted download only.
            DailyTraffic {
                date: "2026-01-03".into(),
                up_bytes: 0,
                down_bytes: 5 * 1024,
            },
        ]
    );
    // Without a cutoff the future row is kept; the other invalid rows are not.
    let rows = parse_traffic_monitor_history(text, "").unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3].date, "2099-01-01");

    // Values that would overflow are clamped to the backup limit.
    let rows =
        parse_traffic_monitor_history("2026/01/01 18446744073709551615/1", "2026-12-29").unwrap();
    assert_eq!(rows[0].up_bytes, i64::MAX as u64);
    assert_eq!(rows[0].down_bytes, 1024);

    let summary = summarize_traffic_monitor_history(&rows, 1);
    assert_eq!(summary.days, 1);
    assert_eq!(summary.first_date, "2026-01-01");
    assert_eq!(summary.last_date, "2026-01-01");
    assert_eq!(summary.up_bytes, i64::MAX as u64);
    assert_eq!(summary.down_bytes, 1024);
    assert_eq!(summary.existing_days, 1);
}

#[test]
fn traffic_monitor_history_rejects_empty_or_unusable_files() {
    for bad in [
        "",
        "\u{feff}lines: 0\r\n",
        "lines: 1\r\n2026/01/01 0/0\r\n",
        "lines: 1\r\n2026/01/01 -1/2\r\n",
        "lines: 1\r\n2026/01/01 1/-2\r\n",
        "lines: 1\r\ngarbage\r\n",
    ] {
        assert!(
            parse_traffic_monitor_history(bad, "2026-12-29").is_err(),
            "expected error for {bad:?}"
        );
    }
}

#[test]
fn traffic_monitor_history_formats_descending_kib_rows() {
    let text = format_traffic_monitor_history(&[
        DailyTraffic {
            date: "2026-01-01".into(),
            up_bytes: 4 * 1024,
            down_bytes: 6 * 1024,
        },
        DailyTraffic {
            date: "2026-01-03".into(),
            up_bytes: 1023,
            down_bytes: 0,
        },
        DailyTraffic {
            date: "2026-01-02".into(),
            up_bytes: 10 * 1024 + 500,
            down_bytes: 20 * 1024 + 999,
        },
        DailyTraffic {
            date: "bad-date".into(),
            up_bytes: 1024,
            down_bytes: 1024,
        },
    ]);
    // Newest first; bytes truncate to whole KiB and sub-KiB days are dropped,
    // matching the real `lines: "N"` / `YYYY/MM/DD up/down` CRLF layout.
    assert_eq!(
        text,
        "lines: \"2\"\r\n2026/01/02 10/20\r\n2026/01/01 4/6\r\n"
    );
    // Round-trips through the parser at the same KB granularity.
    let rows = parse_traffic_monitor_history(&text, "2026-12-29").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].date, "2026-01-01");
    assert_eq!(rows[0].up_bytes, 4 * 1024);
    assert_eq!(rows[0].down_bytes, 6 * 1024);
    assert_eq!(rows[1].date, "2026-01-02");
    assert_eq!(rows[1].up_bytes, 10 * 1024);
    assert_eq!(rows[1].down_bytes, 20 * 1024);

    // No exportable days still yields a valid empty history file.
    assert_eq!(format_traffic_monitor_history(&[]), "lines: \"0\"\r\n");
}

#[test]
fn rollback_and_forward_rollover_restores_stored_day_totals() {
    let dir = TempDir::new("rollover");
    let store = NetworkStore::open(&dir.join("network.sqlite")).unwrap();
    store
        .upsert_days(
            &[
                DailyTraffic {
                    date: "2026-12-29".into(),
                    up_bytes: 50,
                    down_bytes: 99_999,
                },
                DailyTraffic {
                    date: "2026-12-30".into(),
                    up_bytes: 100,
                    down_bytes: 1_500,
                },
            ],
            0,
        )
        .unwrap();
    let selection = SelectionMode::Specific("wlan".into());
    let mut engine =
        TrafficEngine::new(store.day("2026-12-30").unwrap().unwrap());
    engine.observe(
        0,
        0,
        "2026-12-30",
        &[sample("wlan", 1_000, 1_000)],
        &selection,
    );
    engine.observe(
        1_000,
        1_000,
        "2026-12-30",
        &[sample("wlan", 2_000, 1_500)],
        &selection,
    );
    assert_eq!(engine.today().up_bytes, 600);
    assert_eq!(engine.today().down_bytes, 2_500);

    // The clock falls back to 12-29: its stored 99,999 down bytes must be the
    // base for the new 500-byte interval, not a value to overwrite.
    let base = store.day("2026-12-29").unwrap().unwrap();
    engine.roll_to_day("2026-12-29", base);
    engine.observe(
        2_000,
        2_000,
        "2026-12-29",
        &[sample("wlan", 2_500, 1_800)],
        &selection,
    );
    assert_eq!(engine.today().up_bytes, 350);
    assert_eq!(engine.today().down_bytes, 100_499);
    let parked = engine.pending_rows();
    let parked_30 = parked
        .iter()
        .find(|row| row.date == "2026-12-30")
        .unwrap();
    assert_eq!(parked_30.up_bytes, 600);
    assert_eq!(parked_30.down_bytes, 2_500);

    // The clock returns to 12-30 before any flush. The stale stored base
    // (1,500) is merged with the pending 12-30 row (2,500) so neither the
    // rollback bytes nor the earlier 12-30 bytes are lost, and no duplicate
    // pending row appears.
    let stale_base = store.day("2026-12-30").unwrap().unwrap();
    engine.roll_to_day("2026-12-30", stale_base);
    engine.observe(
        3_000,
        3_000,
        "2026-12-30",
        &[sample("wlan", 3_000, 2_000)],
        &selection,
    );
    assert_eq!(engine.today().up_bytes, 800);
    assert_eq!(engine.today().down_bytes, 3_000);
    let pending = engine.pending_rows();
    assert_eq!(pending.len(), 2);
    assert_eq!(
        pending
            .iter()
            .filter(|row| row.date == "2026-12-30")
            .count(),
        1
    );
    let parked_29 = pending
        .iter()
        .find(|row| row.date == "2026-12-29")
        .unwrap();
    assert_eq!(parked_29.up_bytes, 350);
    assert_eq!(parked_29.down_bytes, 100_499);

    // Flushing writes both absolute totals instead of delta-only values.
    store.upsert_days(&pending, 0).unwrap();
    engine.mark_flushed();
    assert_eq!(
        store.day("2026-12-29").unwrap().unwrap(),
        DailyTraffic {
            date: "2026-12-29".into(),
            up_bytes: 350,
            down_bytes: 100_499,
        }
    );
    assert_eq!(
        store.day("2026-12-30").unwrap().unwrap(),
        DailyTraffic {
            date: "2026-12-30".into(),
            up_bytes: 800,
            down_bytes: 3_000,
        }
    );
}

fn monitor_with_pending_today(
    dir: &TempDir,
    today: &str,
    extra_rolled: Option<DailyTraffic>,
) -> Arc<NetworkMonitor> {
    let paused: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
    let monitor = NetworkMonitor::new(
        &dir.join("network.sqlite"),
        &dir.join("network-settings.json"),
        true,
        paused,
    )
    .unwrap();
    monitor
        .import_backup(
            &[DailyTraffic {
                date: today.to_string(),
                up_bytes: 100,
                down_bytes: 200,
            }],
            crate::database::ImportMode::Overwrite,
        )
        .unwrap();
    {
        let mut inner = monitor.inner.lock();
        let selection = SelectionMode::Specific("wlan".into());
        inner.engine.observe(
            0,
            0,
            today,
            &[sample("wlan", 0, 0)],
            &selection,
        );
        inner.engine.observe(
            1_000,
            1_000,
            today,
            &[sample("wlan", 700, 300)],
            &selection,
        );
        if let Some(row) = extra_rolled {
            inner.engine.rolled.push(row);
        }
        assert!(inner.engine.is_dirty());
        assert_eq!(inner.engine.today().up_bytes, 400);
        assert_eq!(inner.engine.today().down_bytes, 900);
    }
    monitor
}

#[test]
fn merge_import_includes_unflushed_pending_network_rows() {
    let dir = TempDir::new("import-merge-pending");
    let today = local_today();
    let monitor = monitor_with_pending_today(&dir, &today, None);

    // Invalid backup input leaves the pending engine rows and store intact.
    assert!(monitor
        .import_backup(
            &[DailyTraffic {
                date: "not-a-date".into(),
                up_bytes: 1,
                down_bytes: 1,
            }],
            crate::database::ImportMode::Merge,
        )
        .is_err());
    assert!(monitor.has_pending());
    {
        let inner = monitor.inner.lock();
        assert_eq!(inner.engine.today().up_bytes, 400);
        assert_eq!(inner.engine.today().down_bytes, 900);
    }
    assert_eq!(
        monitor.store.day(&today).unwrap().unwrap(),
        DailyTraffic {
            date: today.clone(),
            up_bytes: 100,
            down_bytes: 200,
        }
    );

    // Merge adds the backup on top of the pending totals (400/900), not on
    // top of the stale stored row (100/200).
    monitor
        .import_backup(
            &[DailyTraffic {
                date: today.clone(),
                up_bytes: 10,
                down_bytes: 20,
            }],
            crate::database::ImportMode::Merge,
        )
        .unwrap();
    let expected = DailyTraffic {
        date: today.clone(),
        up_bytes: 410,
        down_bytes: 920,
    };
    assert_eq!(monitor.store.day(&today).unwrap().unwrap(), expected);
    let live = monitor.live();
    assert_eq!(live.today_up_bytes, 410);
    assert_eq!(live.today_down_bytes, 920);
    assert!(!monitor.has_pending());
    assert_eq!(monitor.snapshot().unwrap(), vec![expected]);
}

#[test]
fn import_backup_keeps_pending_rows_for_dates_absent_from_overwrite() {
    let dir = TempDir::new("import-overwrite-pending");
    let today = local_today();
    let rolled_date = "2020-01-02".to_string();
    let backup_date = "2020-01-03".to_string();
    let monitor = monitor_with_pending_today(
        &dir,
        &today,
        Some(DailyTraffic {
            date: rolled_date.clone(),
            up_bytes: 30,
            down_bytes: 40,
        }),
    );

    // Overwrite replaces only dates present in the backup: pending rows for
    // today and the rolled-over date are discarded when the backup covers
    // them...
    monitor
        .import_backup(
            &[
                DailyTraffic {
                    date: today.clone(),
                    up_bytes: 5,
                    down_bytes: 6,
                },
                DailyTraffic {
                    date: rolled_date.clone(),
                    up_bytes: 7,
                    down_bytes: 8,
                },
            ],
            crate::database::ImportMode::Overwrite,
        )
        .unwrap();
    assert_eq!(
        monitor.store.day(&today).unwrap().unwrap(),
        DailyTraffic {
            date: today.clone(),
            up_bytes: 5,
            down_bytes: 6,
        }
    );
    assert_eq!(
        monitor.store.day(&rolled_date).unwrap().unwrap(),
        DailyTraffic {
            date: rolled_date.clone(),
            up_bytes: 7,
            down_bytes: 8,
        }
    );
    assert!(!monitor.has_pending());

    // ...but pending rows for dates absent from the backup are flushed and
    // survive the overwrite.
    {
        let mut inner = monitor.inner.lock();
        let selection = SelectionMode::Specific("wlan".into());
        inner.engine.observe(
            2_000,
            2_000,
            &today,
            &[sample("wlan", 0, 0)],
            &selection,
        );
        inner.engine.observe(
            3_000,
            3_000,
            &today,
            &[sample("wlan", 100, 200)],
            &selection,
        );
        inner.engine.rolled.push(DailyTraffic {
            date: rolled_date.clone(),
            up_bytes: 30,
            down_bytes: 40,
        });
        inner.engine.dirty = true;
        assert_eq!(inner.engine.today().up_bytes, 205);
        assert_eq!(inner.engine.today().down_bytes, 106);
    }
    monitor
        .import_backup(
            &[DailyTraffic {
                date: backup_date.clone(),
                up_bytes: 70,
                down_bytes: 80,
            }],
            crate::database::ImportMode::Overwrite,
        )
        .unwrap();
    assert_eq!(
        monitor.store.day(&today).unwrap().unwrap(),
        DailyTraffic {
            date: today.clone(),
            up_bytes: 205,
            down_bytes: 106,
        }
    );
    assert_eq!(
        monitor.store.day(&rolled_date).unwrap().unwrap(),
        DailyTraffic {
            date: rolled_date.clone(),
            up_bytes: 30,
            down_bytes: 40,
        }
    );
    assert_eq!(
        monitor.store.day(&backup_date).unwrap().unwrap(),
        DailyTraffic {
            date: backup_date.clone(),
            up_bytes: 70,
            down_bytes: 80,
        }
    );
    let mut snapshot = monitor.snapshot().unwrap();
    snapshot.sort_by(|a, b| a.date.cmp(&b.date));
    assert_eq!(
        snapshot,
        vec![
            DailyTraffic {
                date: rolled_date,
                up_bytes: 30,
                down_bytes: 40,
            },
            DailyTraffic {
                date: backup_date,
                up_bytes: 70,
                down_bytes: 80,
            },
            DailyTraffic {
                date: today,
                up_bytes: 205,
                down_bytes: 106,
            },
        ]
    );
    let live = monitor.live();
    assert_eq!(live.today_up_bytes, 205);
    assert_eq!(live.today_down_bytes, 106);
    assert!(!monitor.has_pending());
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
