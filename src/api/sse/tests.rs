use super::*;

#[test]
fn sse_delta_reports_changed_and_removed_keys() {
    let last = HashMap::from([("a".to_string(), 1), ("b".to_string(), 2)]);
    let current = HashMap::from([("a".to_string(), 4)]);
    let delta: serde_json::Value = serde_json::from_str(&count_delta(&last, &current)).unwrap();
    assert_eq!(delta["a"], 4);
    assert_eq!(delta["b"], 0);
}

#[tokio::test(start_paused = true)]
async fn fixed_window_coalescing_emits_during_continuous_changes() {
    // Mirrors src-tauri/src/stats_events.rs::next_refresh. The HTTP stream
    // uses the same wait-first-change-then-fixed-sleep shape so sustained
    // input cannot postpone every event indefinitely.
    let start = tokio::time::Instant::now();
    let (tx, mut rx) = watch::channel(());
    let (armed_tx, armed_rx) = tokio::sync::oneshot::channel();
    let refreshed = tokio::spawn(async move {
        rx.changed().await.unwrap();
        let _ = rx.borrow_and_update();
        let _ = armed_tx.send(());
        tokio::time::sleep(Duration::from_millis(50)).await;
    });

    tx.send_modify(|_| ());
    armed_rx.await.unwrap();
    // Sustained changes every 2ms must not postpone the fixed 50ms window.
    for _ in 0..20 {
        tx.send_modify(|_| ());
        tokio::time::advance(Duration::from_millis(2)).await;
        tokio::task::yield_now().await;
        assert!(
            !refreshed.is_finished(),
            "continuous changes must not postpone the coalescing window"
        );
    }
    tokio::time::advance(Duration::from_millis(10)).await;
    refreshed.await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_millis(50));
}
