use super::*;

#[cfg(test)]
mod tests;

pub(super) struct SseConnectionGuard {
    pub(super) count: Arc<AtomicUsize>,
}

impl SseConnectionGuard {
pub(super)     fn new(count: Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        SseConnectionGuard { count }
    }
}

impl Drop for SseConnectionGuard {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn count_delta(last: &HashMap<String, u64>, current: &HashMap<String, u64>) -> String {
    // Counts are monotonic; emit only keys whose value changed.
    let mut delta = serde_json::Map::new();
    for (key, count) in current {
        if last.get(key) != Some(count) {
            delta.insert(key.clone(), serde_json::json!(count));
        }
    }
    for key in last.keys() {
        if !current.contains_key(key) {
            delta.insert(key.clone(), serde_json::json!(0));
        }
    }
    serde_json::to_string(&delta).unwrap()
}

pub(super) async fn sse_handler(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let data = state.data.clone();
    let runtime = state.runtime.clone();
    let rx = state.change_tx.subscribe();
    let guard = SseConnectionGuard::new(state.client_count.clone());

    let stream = futures::stream::unfold(
        (
            data,
            runtime,
            rx,
            true,
            HashMap::<String, u64>::new(),
            guard,
            false,
        ),
        |(data, runtime, mut rx, first, mut last, guard, notice_pending)| async move {
            if !first && !notice_pending {
                // Fixed coalescing window: after the first change, wait a
                // bounded time and emit even if input keeps arriving. A quiet
                // window would starve forever during continuous typing.
                if rx.changed().await.is_err() {
                    return None;
                }
                let _ = rx.borrow_and_update();
                tokio::time::sleep(Duration::from_millis(50)).await;
                let _ = rx.borrow_and_update();
            }
            // Load any deferred persisted base before publishing absolute
            // counts, so a day rollback never exposes delta-only totals.
            let degraded = match runtime.ensure_day_bases_with_status() {
                Ok(degraded) => degraded,
                Err(error) => {
                    terror!("api", "实时事件基础统计加载失败: {error}");
                    return None;
                }
            };
            if degraded && !notice_pending {
                // Tell clients explicitly that the base came from the local
                // fallback; the counts event follows on the next poll.
                return Some((
                    Ok(Event::default()
                        .event("degraded")
                        .data(r#"{"degraded":true}"#)),
                    (data, runtime, rx, first, last, guard, true),
                ));
            }
            let json = {
                let current = {
                    let guard = data.read();
                    guard.get_key_counts()
                };
                if first {
                    // Initial connection: send the entire snapshot.
                    last = current.clone();
                    serde_json::to_string(&current).unwrap()
                } else {
                    let json = count_delta(&last, &current);
                    last = current;
                    json
                }
            };
            Some((
                Ok(Event::default().data(json)),
                (data, runtime, rx, false, last, guard, false),
            ))
        },
    );

    Sse::new(stream)
}
