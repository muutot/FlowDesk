//! UI subscriptions exist only while a window is visible. Dropping a task
//! also drops its receiver, leaving input feedback completely dormant in tray.
use flowdesk::{listener::CountUpdate, runtime::Runtime};
use std::borrow::Cow;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::async_runtime::JoinHandle;
use tauri::{Emitter, Manager};
use tokio::sync::broadcast;

/// Capture can publish after releasing its data lock; keep the newest
/// revision, not merely the last arriving update, when coalescing a batch.
fn coalesce_count(
    batch: &mut HashMap<(String, Cow<'static, str>), CountUpdate>,
    update: CountUpdate,
) {
    use std::collections::hash_map::Entry;
    match batch.entry((update.date.clone(), update.key.clone())) {
        Entry::Vacant(entry) => {
            entry.insert(update);
        }
        Entry::Occupied(mut entry) => {
            if update.revision > entry.get().revision {
                entry.insert(update);
            }
        }
    }
}

#[derive(Default)]
struct Subscription {
    stats: Option<JoinHandle<()>>,
    feedback: Option<JoinHandle<()>>,
    counts: Option<JoinHandle<()>>,
    network: Option<JoinHandle<()>>,
    wants_feedback: bool,
    wants_counts: bool,
    wants_network: bool,
}
impl Subscription {
    fn stop(&mut self) {
        if let Some(task) = self.stats.take() {
            task.abort();
        }
        if let Some(task) = self.feedback.take() {
            task.abort();
        }
        if let Some(task) = self.counts.take() {
            task.abort();
        }
        if let Some(task) = self.network.take() {
            task.abort();
        }
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        self.stop();
    }
}
#[derive(Default)]
pub(crate) struct UiEvents(Mutex<HashMap<String, Subscription>>);
impl UiEvents {
    pub(crate) fn remove(&self, label: &str) {
        self.0.lock().unwrap().remove(label);
    }
    pub(crate) fn set_counts(
        &self,
        window: &tauri::WebviewWindow,
        rt: Arc<Runtime>,
        enabled: bool,
    ) {
        self.0
            .lock()
            .unwrap()
            .entry(window.label().into())
            .or_default()
            .wants_counts = enabled;
        self.sync(window, rt);
    }
    pub(crate) fn set_feedback(
        &self,
        window: &tauri::WebviewWindow,
        rt: Arc<Runtime>,
        enabled: bool,
    ) {
        self.0
            .lock()
            .unwrap()
            .entry(window.label().into())
            .or_default()
            .wants_feedback = enabled;
        self.sync(window, rt);
    }
    pub(crate) fn set_network_live(
        &self,
        window: &tauri::WebviewWindow,
        rt: Arc<Runtime>,
        enabled: bool,
    ) {
        self.0
            .lock()
            .unwrap()
            .entry(window.label().into())
            .or_default()
            .wants_network = enabled;
        self.sync(window, rt);
    }
    pub(crate) fn sync(&self, window: &tauri::WebviewWindow, rt: Arc<Runtime>) {
        let Ok(visible) = window.is_visible() else {
            return;
        };
        let active = visible && !window.is_minimized().unwrap_or(true);
        let mut entries = self.0.lock().unwrap();
        let sub = entries.entry(window.label().into()).or_default();
        if !active {
            sub.stop();
            return;
        }
        if sub.stats.is_none() {
            let mut changes = rt.change_receiver();
            let window = window.clone();
            sub.stats = Some(tauri::async_runtime::spawn(async move {
                while super::stats_events::next_refresh(&mut changes, Duration::from_millis(1200))
                    .await
                {
                    let _ = window.emit("stats-changed", ());
                }
            }));
        }
        if !sub.wants_counts {
            if let Some(task) = sub.counts.take() {
                task.abort();
            }
        } else if sub.counts.is_none() {
            let mut input = rt.input_feedback.subscribe_counts();
            let rt = rt.clone();
            let window = window.clone();
            sub.counts = Some(tauri::async_runtime::spawn(async move {
                // Subscribe before snapshotting: input arriving during setup
                // stays queued; the client's revisions discard older duplicates.
                let _ = window.emit("input-counts", rt.live_key_counts());
                loop {
                    let first = match input.recv().await {
                        Ok(update) => update,
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let _ = window.emit("input-counts", rt.live_key_counts());
                            continue;
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    tokio::time::sleep(Duration::from_millis(8)).await;
                    let mut batch = HashMap::new();
                    coalesce_count(&mut batch, first);
                    let mut lagged = false;
                    for _ in 0..128 {
                        match input.try_recv() {
                            Ok(update) => coalesce_count(&mut batch, update),
                            Err(broadcast::error::TryRecvError::Lagged(_)) => {
                                lagged = true;
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    let updates = if lagged {
                        rt.live_key_counts()
                    } else {
                        batch.into_values().collect()
                    };
                    let _ = window.emit("input-counts", updates);
                }
            }));
        }
        if !sub.wants_network {
            if let Some(task) = sub.network.take() {
                task.abort();
            }
        } else if sub.network.is_none() {
            let mut live = rt.network.subscribe_live();
            let window = window.clone();
            sub.network = Some(tauri::async_runtime::spawn(async move {
                // Subscribe before snapshotting so a tick landing while the
                // task starts stays queued; emit the current value first so a
                // fresh window never waits for the next counter read.
                let _ = window.emit("network-live", live.borrow_and_update().clone());
                while live.changed().await.is_ok() {
                    let _ = window.emit("network-live", live.borrow_and_update().clone());
                }
            }));
            // A visible window switches the shared sampler to its 1 s cadence;
            // wake it so it does not finish an existing 5 s tray sleep first.
            rt.network.wake();
        }
        if !sub.wants_feedback {
            if let Some(task) = sub.feedback.take() {
                task.abort();
            }
        } else if sub.feedback.is_none() {
            let mut input = rt.input_feedback.subscribe();
            let window = window.clone();
            sub.feedback = Some(tauri::async_runtime::spawn(async move {
                loop {
                    let first = match input.recv().await {
                        Ok(key) => key,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    // Bounded 8 ms batch: chords/fast wheels cost one IPC call,
                    // never a report query or a render of the entire keyboard.
                    tokio::time::sleep(Duration::from_millis(8)).await;
                    let mut keys = vec![first];
                    for _ in 0..64 {
                        match input.try_recv() {
                            Ok(key) => {
                                if !keys.contains(&key) {
                                    keys.push(key);
                                }
                            }
                            Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                            Err(_) => break,
                        }
                    }
                    let _ = window.emit("input-feedback", keys);
                }
            }));
        }
    }
    pub(crate) fn sync_all(&self, app: &tauri::AppHandle) {
        let rt = app.state::<super::DesktopState>().0.clone();
        for window in app.webview_windows().into_values() {
            self.sync(&window, rt.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batches_keep_latest_revision_even_when_publication_is_out_of_order() {
        let mut batch = HashMap::new();
        for (count, revision) in [(2, 12), (1, 11), (3, 13), (2, 12)] {
            coalesce_count(
                &mut batch,
                CountUpdate {
                    key: "a".into(),
                    count,
                    revision,
                    date: "2026-11-29".into(),
                },
            );
        }
        assert_eq!(batch.len(), 1);
        let update = batch.values().next().unwrap();
        assert_eq!(update.count, 3);
        assert_eq!(update.revision, 13);
    }
}
