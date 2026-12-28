use std::time::Duration;
use tokio::sync::watch;

/// Coalesce changes for a fixed window, not until input goes quiet.
/// This keeps live statistics moving even during uninterrupted typing.
pub(crate) async fn next_refresh(changes: &mut watch::Receiver<()>, interval: Duration) -> bool {
    if changes.changed().await.is_err() {
        return false;
    }
    tokio::time::sleep(interval).await;
    let _ = changes.borrow_and_update();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn continuous_input_cannot_postpone_refresh() {
        let start = tokio::time::Instant::now();
        let (tx, mut changes) = watch::channel(());
        let refreshed = tokio::spawn(async move {
            next_refresh(&mut changes, Duration::from_millis(20)).await
        });

        tx.send_modify(|_| ());
        // Let the task observe the first change and arm its 20ms sleep.
        tokio::task::yield_now().await;
        // Sustained changes every 2ms arrive throughout the window.
        for _ in 0..10 {
            tokio::time::advance(Duration::from_millis(2)).await;
            tx.send_modify(|_| ());
            tokio::task::yield_now().await;
        }
        assert!(
            refreshed.is_finished(),
            "continuous input must not postpone the fixed 20ms window"
        );
        assert!(refreshed.await.unwrap());
        assert_eq!(start.elapsed(), Duration::from_millis(20));
        assert!(start.elapsed() < Duration::from_millis(150));
    }

    #[tokio::test(start_paused = true)]
    async fn no_input_does_not_generate_refreshes() {
        let start = tokio::time::Instant::now();
        let (_tx, mut changes) = watch::channel(());
        let result = tokio::time::timeout(
            Duration::from_millis(20),
            next_refresh(&mut changes, Duration::from_millis(1)),
        )
        .await;
        assert!(result.is_err(), "no input must not generate a refresh");
        assert_eq!(start.elapsed(), Duration::from_millis(20));
    }
}
