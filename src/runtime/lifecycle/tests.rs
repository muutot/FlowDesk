use super::*;

use crate::runtime::tests::*;

#[test]
fn optional_archive_runs_after_save_and_remains_in_streamed_backup() {
    let mut rt = runtime();
    rt.config.activity_archive.enabled = true;
    rt.config.activity_archive.keep_days = 1;
    let old = seed_old_activity(&rt, "old.exe");
    seed(&rt);
    rt.flush().unwrap();
    assert_eq!(rt.archive_status.lock().rows, 1);
    assert!(rt.archive_status.lock().error.is_none());
    assert!(!rt.data.read().has_pending_changes());
    let backup = rt.export_snapshot().unwrap();
    let value: Value = serde_json::from_str(&backup).unwrap();
    assert_eq!(
        value["activity"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["app"] == "old.exe")
            .unwrap()["keys"],
        4
    );
    let restored = runtime();
    restored.import(&backup, ImportMode::Overwrite).unwrap();
    restored.import(&backup, ImportMode::Overwrite).unwrap();
    let report = restored.report(&old, &old).unwrap();
    assert_eq!(report["current"]["activity"]["apps"][0]["app"], "old.exe");
    assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 4);
}

#[test]
fn archive_failure_does_not_retry_a_successfully_committed_delta() {
    let mut rt = runtime();
    rt.config.activity_archive.enabled = true;
    rt.config.activity_archive.keep_days = 1;
    let old = seed_old_activity(&rt, &"x".repeat(4097));
    seed(&rt);
    rt.flush().unwrap();
    assert!(rt.archive_status.lock().error.is_some());
    assert!(rt.last_save_error.lock().is_none());
    assert!(!rt.data.read().has_pending_changes());
    rt.flush().unwrap();
    assert_eq!(rt.activity.lock().range(&old, &old).unwrap()[0].keys, 4);
    let today = rt.data.read().today.clone();
    let report = rt.report(&today, &today).unwrap();
    assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 7);
}

#[tokio::test]
async fn save_loop_is_idle_when_clean_and_commits_during_continuous_input() {
    let rt = Arc::new(runtime());
    let (stop, rx) = watch::channel(false);
    let timer = tokio::spawn(save_loop(
        rt.clone(),
        std::time::Duration::from_millis(20),
        rx,
    ));
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(rt.last_saved.lock().is_none());
    let producer_rt = rt.clone();
    let producer = tokio::spawn(async move {
        for _ in 0..100 {
            producer_rt.data.write().record_event(
                "a",
                crate::data::EventKind::Keyboard,
                &Arc::from("test.exe"),
            );
            producer_rt.change_tx.send_modify(|_| ());
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    });
    tokio::time::timeout(std::time::Duration::from_millis(250), async {
        while rt.last_saved.lock().is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("continuous input must not postpone the save deadline");
    assert!(!producer.is_finished());
    producer.abort();
    let _ = stop.send(true);
    timer.await.unwrap();
    rt.flush().unwrap();
    assert!(!rt.data.read().has_pending_changes());
}

#[tokio::test]
async fn failed_stop_keeps_save_loop_and_foreground_sampler_running() {
    use std::sync::atomic::AtomicBool;
    let rt = Arc::new(runtime());
    seed(&rt);
    rt.activity.lock().block_writes_for_test();
    let fg_start = crate::foreground_time::now_secs() - 10;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, fg_start)
        .unwrap();
    let stop_rx = rt.shutdown.subscribe();
    let timer = tokio::spawn(save_loop(
        rt.clone(),
        std::time::Duration::from_millis(20),
        stop_rx,
    ));
    *rt.timer.lock() = Some(timer);
    let fg_flag = Arc::new(AtomicBool::new(true));
    *rt.fg_stop.lock() = Some(fg_flag.clone());

    let err = rt.stop().await.expect_err("first flush must fail");
    assert!(err.contains("readonly"), "{err}");
    assert!(!rt.data.read().paused, "previous paused state restored");
    assert!(rt.timer.lock().is_some(), "save loop must stay alive");
    assert!(
        rt.fg_stop.lock().is_some(),
        "foreground flag must stay alive"
    );
    assert!(fg_flag.load(Ordering::Relaxed));
    assert!(
        rt.foreground
            .report("0001-01-01", "9999-12-31")
            .unwrap()
            .is_empty(),
        "failed stop must not seal the foreground session"
    );

    rt.activity.lock().unblock_writes_for_test();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while rt.last_saved.lock().is_none() || rt.data.read().has_pending_changes() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("save loop must keep retrying after a failed stop");
    let today = rt.data.read().today.clone();
    assert_eq!(
        rt.db.lock().get_stats_for_day(&today).get("a"),
        Some(&7)
    );

    rt.stop().await.expect("second stop succeeds");
    assert!(rt.timer.lock().is_none());
    assert!(rt.fg_stop.lock().is_none());
    assert!(!fg_flag.load(Ordering::Relaxed));
    assert!(
        !rt.foreground
            .report("0001-01-01", "9999-12-31")
            .unwrap()
            .is_empty(),
        "successful stop seals the foreground session"
    );
}

#[tokio::test]
async fn save_loop_reports_panicking_flush_task() {
    let rt = runtime();
    let changes = rt.change_receiver();
    let result = tokio::task::spawn_blocking(|| -> () { panic!("boom") }).await;
    let join_error = result.expect_err("blocking save task must panic");
    handle_save_task_result(&rt, Err(join_error));
    let error = rt
        .last_save_error
        .lock()
        .clone()
        .expect("save error must be recorded");
    assert!(error.starts_with("保存任务异常退出："), "{error}");
    assert!(changes.has_changed().unwrap());
}

#[test]
fn clean_flush_does_not_write_notify_or_invalidate_cache() {
    let rt = runtime();
    seed(&rt);
    rt.flush().unwrap();
    let today = Local::now().format("%Y-%m-%d").to_string();
    rt.report(&today, &today).unwrap();
    let changes = rt.change_receiver();
    let revision = rt.data.read().revision();
    let saved = rt.last_saved.lock().clone();
    rt.flush().unwrap();
    assert!(!changes.has_changed().unwrap());
    assert_eq!(rt.data.read().revision(), revision);
    assert_eq!(*rt.last_saved.lock(), saved);
    assert!(rt.report_cache.lock().is_some());
}

#[test]
fn finalize_on_exit_flushes_pending_counts_and_seals_foreground_once() {
    let rt = runtime();
    assert!(
        rt.finalize_on_exit().is_ok(),
        "no open session must still succeed"
    );
    seed(&rt);
    let today = rt.data.read().today.clone();
    let base = crate::foreground_time::now_secs() - 60;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, base)
        .unwrap();
    // Keep the 5s tick cadence so finishing after a minute is not mistaken
    // for a sleep gap and cut back to the previous tick.
    let mut tick = base + 5;
    while tick <= crate::foreground_time::now_secs() {
        rt.foreground.tick(Some("code.exe"), 0, tick).unwrap();
        tick += 5;
    }
    rt.finalize_on_exit().unwrap();
    assert!(!rt.data.read().has_pending_changes());
    assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&7));
    let rows = rt.foreground.report("0001-01-01", "9999-12-31").unwrap();
    let first: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert!(first >= 60, "open foreground session must be sealed: {first}");

    // A repeated exit callback must not seal or save again.
    rt.finalize_on_exit().unwrap();
    let rows = rt.foreground.report("0001-01-01", "9999-12-31").unwrap();
    let second: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert_eq!(second, first);
    assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&7));
}

#[test]
fn finalize_on_exit_still_flushes_when_foreground_seal_fails() {
    let rt = runtime();
    seed(&rt);
    let today = rt.data.read().today.clone();
    rt.foreground.block_writes_for_test();
    let base = crate::foreground_time::now_secs() - 10;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, base)
        .unwrap();
    let err = rt.finalize_on_exit().expect_err("foreground seal fails");
    assert!(err.contains("readonly"), "{err}");
    assert!(!rt.data.read().has_pending_changes());
    assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&7));
}

#[test]
fn pause_changes_wait_for_exclusive_operation() {
    let rt = Arc::new(runtime());
    let guard = rt.operation.lock();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let worker = rt.clone();
    let handle = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        worker.set_paused(true)
    });
    started_rx.recv().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(!rt.data.read().paused, "set_paused must wait for operation");
    drop(guard);
    handle.join().unwrap();
    assert!(rt.data.read().paused);

    let guard = rt.operation.lock();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let worker = rt.clone();
    let handle = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        worker.toggle_paused()
    });
    started_rx.recv().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(
        rt.data.read().paused,
        "toggle_paused must wait for operation"
    );
    drop(guard);
    handle.join().unwrap();
    assert!(!rt.data.read().paused);
}

#[tokio::test]
async fn failed_second_stop_flush_restores_save_loop_and_foreground_sampler() {
    use std::sync::atomic::AtomicBool;
    let mut rt = runtime();
    rt.config.save_interval_secs = 1;
    seed(&rt);
    let rt = Arc::new(rt);
    let stop_rx = rt.shutdown.subscribe();
    let timer = tokio::spawn(save_loop(
        rt.clone(),
        std::time::Duration::from_secs(60),
        stop_rx,
    ));
    *rt.timer.lock() = Some(timer);
    let fg_flag = Arc::new(AtomicBool::new(true));
    *rt.fg_stop.lock() = Some(fg_flag.clone());

    let hook_rt = rt.clone();
    let target = Arc::as_ptr(&rt) as usize;
    *super::AFTER_FIRST_FLUSH_HOOK.lock().unwrap() = Some((
        target,
        Box::new(move || {
            // Make the second flush dirty and unable to write activity.
            hook_rt.activity.lock().block_writes_for_test();
            let mut data = hook_rt.data.write();
            data.paused = false;
            data.record_event(
                "b",
                crate::data::EventKind::Keyboard,
                &Arc::from("test.exe"),
            );
            data.paused = true;
        }),
    ));

    let err = rt.stop().await.expect_err("second flush must fail");
    assert!(err.contains("readonly"), "{err}");
    assert!(!rt.data.read().paused, "previous paused state restored");
    assert!(rt.last_save_error.lock().is_some());
    assert!(
        rt.timer.lock().is_some(),
        "save loop must be restarted after the failed final flush"
    );
    assert!(
        rt.fg_stop.lock().is_some(),
        "foreground flag must stay alive after the failed final flush"
    );
    assert!(fg_flag.load(Ordering::Relaxed));

    rt.activity.lock().unblock_writes_for_test();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while rt.data.read().has_pending_changes() || rt.last_save_error.lock().is_some() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("restarted save loop must retry the failed final save");
    let today = rt.data.read().today.clone();
    assert_eq!(rt.db.lock().get_stats_for_day(&today).get("b"), Some(&1));

    rt.stop().await.expect("subsequent stop succeeds");
    assert!(rt.timer.lock().is_none());
    assert!(rt.fg_stop.lock().is_none());
    assert!(!fg_flag.load(Ordering::Relaxed));
}

#[tokio::test]
async fn failed_foreground_finish_keeps_runtime_recoverable_and_seals_once() {
    use std::sync::atomic::AtomicBool;
    let rt = Arc::new(runtime());
    seed(&rt);
    let today = rt.data.read().today.clone();
    let fg_start = crate::foreground_time::now_secs() - 10;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, fg_start)
        .unwrap();
    rt.foreground.block_writes_for_test();
    let stop_rx = rt.shutdown.subscribe();
    let timer = tokio::spawn(save_loop(
        rt.clone(),
        std::time::Duration::from_millis(20),
        stop_rx,
    ));
    *rt.timer.lock() = Some(timer);
    let fg_flag = Arc::new(AtomicBool::new(true));
    *rt.fg_stop.lock() = Some(fg_flag.clone());

    let err = rt.stop().await.expect_err("foreground seal must surface");
    assert!(err.contains("readonly"), "{err}");
    assert!(!rt.data.read().paused, "previous paused state restored");
    assert!(rt.timer.lock().is_some(), "save loop must stay alive");
    assert!(rt.fg_stop.lock().is_some(), "foreground flag must stay alive");
    assert!(fg_flag.load(Ordering::Relaxed));
    assert!(
        rt.foreground
            .report("0001-01-01", "9999-12-31")
            .unwrap()
            .is_empty(),
        "failed seal must restore the open session"
    );
    assert_eq!(
        rt.db.lock().get_stats_for_day(&today).get("a"),
        Some(&7),
        "the first flush already committed pending counts"
    );

    rt.foreground.unblock_writes_for_test();
    rt.stop().await.expect("retry after unblock must succeed");
    assert!(rt.timer.lock().is_none());
    assert!(rt.fg_stop.lock().is_none());
    assert!(!fg_flag.load(Ordering::Relaxed));
    let rows = rt.foreground.report("0001-01-01", "9999-12-31").unwrap();
    let first: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert!(first >= 10, "foreground tail must be sealed: {first}");

    rt.stop().await.expect("repeated stop must stay idempotent");
    let rows = rt.foreground.report("0001-01-01", "9999-12-31").unwrap();
    let second: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert_eq!(second, first, "retried stop must not double-count");
}

#[tokio::test]
async fn failed_network_finish_restores_sampler_and_retries_pending_traffic() {
    use std::sync::atomic::AtomicBool;
    let rt = Arc::new(runtime());
    seed(&rt);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let stop_rx = rt.shutdown.subscribe();
    let timer = tokio::spawn(save_loop(
        rt.clone(),
        std::time::Duration::from_secs(60),
        stop_rx,
    ));
    *rt.timer.lock() = Some(timer);
    let fg_flag = Arc::new(AtomicBool::new(true));
    *rt.fg_stop.lock() = Some(fg_flag.clone());
    let net_flag = Arc::new(AtomicBool::new(true));
    *rt.network_stop.lock() = Some(net_flag.clone());

    let hook_rt = rt.clone();
    let target = Arc::as_ptr(&rt) as usize;
    *super::AFTER_FINAL_FLUSH_HOOK.lock().unwrap() = Some((
        target,
        Box::new(move || {
            hook_rt.network.block_writes_for_test();
            hook_rt.network.add_pending_for_test(1_234, 5_678);
        }),
    ));

    let err = rt.stop().await.expect_err("network finish must surface");
    assert!(err.contains("网络流量结算失败"), "{err}");
    assert!(!rt.data.read().paused, "previous paused state restored");
    assert!(rt.timer.lock().is_some(), "save loop must be restarted");
    assert!(rt.fg_stop.lock().is_some(), "foreground flag must be restored");
    assert!(fg_flag.load(Ordering::Relaxed));
    assert!(
        rt.network_stop.lock().is_some(),
        "network sampler must be restarted"
    );
    assert!(
        rt.network.has_pending(),
        "unflushed network rows must survive the failed finish"
    );

    rt.network.unblock_writes_for_test();
    rt.stop().await.expect("retry stop must flush pending traffic");
    assert!(rt.timer.lock().is_none());
    assert!(rt.fg_stop.lock().is_none());
    assert!(rt.network_stop.lock().is_none());
    let snapshot = rt.network.snapshot().unwrap();
    let row = snapshot
        .iter()
        .find(|row| row.date == today)
        .unwrap_or_else(|| panic!("missing today's traffic row in {snapshot:?}"));
    assert!(row.up_bytes >= 1_234, "{row:?}");
    assert!(row.down_bytes >= 5_678, "{row:?}");
}
