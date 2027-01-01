//! Runtime-level task-session operations. Activity masks come from existing
//! persisted / pending minute rows; no extra capture or polling is added.

use super::*;
use crate::sessions::{
    local_date, ManualTaskSessionInput, StartTaskSessionInput, TaskSession,
    TaskSessionSettings, UpdateTaskSessionInput,
};

fn session_date_range(start_ms: i64, end_ms: i64) -> Result<(String, String), String> {
    let start = local_date(start_ms).ok_or_else(|| "会话开始时间无效".to_string())?;
    let end = local_date(end_ms.max(start_ms)).ok_or_else(|| "会话结束时间无效".to_string())?;
    Ok((start, end))
}

impl Runtime {
    /// Gather union of minute active masks plus pending in-memory rows for a
    /// timestamp range. `has_observations` is false when no minute rows exist
    /// at all, so idle detection does not invent gaps on an empty dataset.
    fn session_activity_masks(
        &self,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<(BTreeMap<i64, u64>, bool), String> {
        let (start_date, end_date) = session_date_range(start_ms, end_ms)?;
        let pending = {
            let data = self.data.read();
            data.pending_in_range(&start_date, &end_date)
        };
        let persisted = {
            let activity = self.activity.lock();
            activity.range(&start_date, &end_date)?
        };
        let mut masks: BTreeMap<i64, u64> = BTreeMap::new();
        let mut observed = false;
        for bucket in persisted.into_iter().chain(pending.into_iter()) {
            observed = true;
            *masks.entry(bucket.minute).or_insert(0) |= bucket.active_mask;
        }
        Ok((masks, observed))
    }

    fn masks_for_bounds(
        &self,
        bounds: Option<(i64, i64)>,
    ) -> Result<(BTreeMap<i64, u64>, bool), String> {
        match bounds {
            Some((start, end)) => self.session_activity_masks(start, end),
            None => Ok((BTreeMap::new(), false)),
        }
    }

    fn task_sessions_changed(&self) {
        self.session_changes
            .send_modify(|version| *version = version.wrapping_add(1));
    }

    pub fn subscribe_task_sessions(&self) -> watch::Receiver<u64> {
        self.session_changes.subscribe()
    }

    /// Optional break-reminder suppression source: only a running session
    /// counts; paused or interrupted sessions do not.
    pub fn has_running_task_session(&self) -> bool {
        self.sessions.lock().has_running_active()
    }

    pub fn task_session_settings(&self) -> Result<TaskSessionSettings, String> {
        self.sessions.lock().get_settings()
    }

    pub fn set_task_session_settings(
        &self,
        idle_threshold_seconds: u32,
    ) -> Result<TaskSessionSettings, String> {
        let _operation = self.operation.lock();
        let result = self
            .sessions
            .lock()
            .set_settings(idle_threshold_seconds);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn list_task_sessions(&self, todo_id: Option<&str>) -> Result<Vec<TaskSession>, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().bounds_ms(now_ms)?;
        let (masks, has_observations) = self.masks_for_bounds(bounds)?;
        let mut store = self.sessions.lock();
        store.scan_unscanned_completed(now_ms, &masks, has_observations)?;
        store.list_sessions(todo_id, now_ms, &masks)
    }

    pub fn start_task_session(
        &self,
        input: &StartTaskSessionInput,
    ) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().active_bounds_ms(now_ms)?;
        let (masks, has_observations) = self.masks_for_bounds(bounds)?;
        let result = self
            .sessions
            .lock()
            .start_session(input, now_ms, &masks, has_observations);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn pause_task_session(&self, id: &str) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().session_bounds_ms(id, now_ms)?;
        let (masks, has_observations) = self.masks_for_bounds(bounds)?;
        let _ = has_observations;
        let result = self.sessions.lock().pause_session(id, now_ms, &masks);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn resume_task_session(&self, id: &str) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().session_bounds_ms(id, now_ms)?;
        let (masks, _) = self.masks_for_bounds(bounds)?;
        let result = self.sessions.lock().resume_session(id, now_ms, &masks);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn stop_task_session(&self, id: &str) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().session_bounds_ms(id, now_ms)?;
        let (masks, has_observations) = self.masks_for_bounds(bounds)?;
        let result = self
            .sessions
            .lock()
            .stop_session(id, now_ms, &masks, has_observations);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn resolve_recovered_task_session(
        &self,
        id: &str,
        action: &str,
        end_at_ms: Option<i64>,
    ) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().session_bounds_ms(id, now_ms)?;
        let (mut masks, mut has_observations) = self.masks_for_bounds(bounds)?;
        if let Some(end) = end_at_ms {
            // Ensure activity after the recorded open segment but before a
            // corrected end time is included in the idle scan.
            let start = self
                .sessions
                .lock()
                .session_bounds_ms(id, now_ms)?
                .map(|(s, _)| s)
                .unwrap_or(end);
            let (extra_masks, extra_observed) =
                self.session_activity_masks(start, end.max(start))?;
            for (minute, mask) in extra_masks {
                *masks.entry(minute).or_insert(0) |= mask;
            }
            has_observations |= extra_observed;
        }
        let result = self.sessions.lock().resolve_recovered_session(
            id,
            action,
            end_at_ms,
            now_ms,
            &masks,
            has_observations,
        );
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn add_manual_task_session(
        &self,
        input: &ManualTaskSessionInput,
    ) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let (masks, _) =
            self.session_activity_masks(input.started_at_ms, input.ended_at_ms)?;
        let result = self.sessions.lock().add_manual_session(input, now_ms, &masks);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn update_task_session(
        &self,
        id: &str,
        patch: &UpdateTaskSessionInput,
    ) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let existing_bounds = self.sessions.lock().session_bounds_ms(id, now_ms)?;
        let (mut masks, mut has_observations) = self.masks_for_bounds(existing_bounds)?;
        if let (Some(start), Some(end)) = (patch.started_at_ms, patch.ended_at_ms) {
            if end > start {
                let existing_start = existing_bounds.map(|(s, _)| s).unwrap_or(start);
                let from = existing_start.min(start);
                let (extra_masks, extra_observed) = self.session_activity_masks(from, end)?;
                for (minute, mask) in extra_masks {
                    *masks.entry(minute).or_insert(0) |= mask;
                }
                has_observations |= extra_observed;
            }
        }
        let result = self
            .sessions
            .lock()
            .update_session(id, patch, now_ms, &masks, has_observations);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn resolve_task_session_idle(
        &self,
        session_id: &str,
        segment_id: &str,
        resolution: &str,
    ) -> Result<TaskSession, String> {
        let _operation = self.operation.lock();
        let now_ms = Local::now().timestamp_millis();
        let bounds = self.sessions.lock().session_bounds_ms(session_id, now_ms)?;
        let (masks, _) = self.masks_for_bounds(bounds)?;
        let result = self.sessions.lock().resolve_idle_segment(
            session_id,
            segment_id,
            resolution,
            now_ms,
            &masks,
        );
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    pub fn delete_task_session(&self, id: &str) -> Result<(), String> {
        let _operation = self.operation.lock();
        let result = self.sessions.lock().delete_session(id);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }

    /// Used by archive tests and restore; sessions store is owned by Runtime.
    pub(crate) fn replace_task_sessions_from_archive(
        &self,
        file: &crate::sessions::SessionsArchiveFile,
    ) -> Result<usize, String> {
        let now_ms = Local::now().timestamp_millis();
        let result = self.sessions.lock().replace_from_archive(file, now_ms);
        if result.is_ok() {
            self.task_sessions_changed();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::Bucket;
    use std::sync::Arc;

    fn full_minute_buckets(start_ms: i64, minutes: i64) -> Vec<Bucket> {
        let start_minute = start_ms.div_euclid(60_000) * 60;
        (0..minutes)
            .map(|offset| {
                let minute = start_minute + offset * 60;
                let date = local_date(minute * 1000).unwrap();
                Bucket {
                    minute,
                    date,
                    app: "code.exe".into(),
                    keys: 10,
                    active_mask: u64::MAX >> 4,
                    ..Default::default()
                }
            })
            .collect()
    }

    #[test]
    fn runtime_manual_time_and_input_active_stay_separate() {
        let rt = crate::runtime::tests::runtime();
        let now = Local::now().timestamp_millis();
        let start = (now - 30 * 60 * 1000).div_euclid(60_000) * 60_000;
        let end = start + 20 * 60 * 1000;
        let buckets = full_minute_buckets(start, 5);
        let map: BTreeMap<(i64, Arc<str>), Bucket> = buckets
            .into_iter()
            .map(|bucket| {
                let app: Arc<str> = Arc::from(bucket.app.as_str());
                ((bucket.minute, app), bucket)
            })
            .collect();
        rt.activity.lock().flush(&map).unwrap();

        let session = rt
            .add_manual_task_session(&ManualTaskSessionInput {
                todo_id: "todo-manual".into(),
                started_at_ms: start,
                ended_at_ms: end,
                note: Some("runtime manual".into()),
            })
            .unwrap();
        assert_eq!(session.raw_seconds, 1200);
        assert_eq!(session.confirmed_seconds, 1200);
        // Manual time is never replaced by or added to input activity.
        assert_eq!(session.input_active_seconds, 300);
        assert_eq!(session.pending_idle_seconds, 0);
    }

    #[test]
    fn runtime_idle_scan_uses_existing_minute_activity() {
        let rt = crate::runtime::tests::runtime();
        let now = Local::now().timestamp_millis();
        let start = (now - 20 * 60 * 1000).div_euclid(60_000) * 60_000;
        let end = start + 10 * 60 * 1000;
        let session = rt
            .sessions
            .lock()
            .start_session(
                &StartTaskSessionInput {
                    todo_id: "todo-timer".into(),
                    ..Default::default()
                },
                start,
                &BTreeMap::new(),
                false,
            )
            .unwrap();
        rt.sessions
            .lock()
            .stop_session(&session.id, end, &BTreeMap::new(), false)
            .unwrap();
        rt.sessions
            .lock()
            .reset_idle_scan_for_test(&session.id)
            .unwrap();
        // Only the first five minutes have captured input rows; the remaining
        // five minutes form a pending idle segment.
        let buckets = full_minute_buckets(start, 5);
        let map: BTreeMap<(i64, Arc<str>), Bucket> = buckets
            .into_iter()
            .map(|bucket| {
                let app: Arc<str> = Arc::from(bucket.app.as_str());
                ((bucket.minute, app), bucket)
            })
            .collect();
        rt.activity.lock().flush(&map).unwrap();

        let listed = rt.list_task_sessions(Some("todo-timer")).unwrap();
        assert_eq!(listed.len(), 1);
        let scanned = &listed[0];
        assert_eq!(scanned.raw_seconds, 600);
        assert_eq!(scanned.input_active_seconds, 300);
        assert_eq!(scanned.pending_idle_seconds, 300);
        assert_eq!(scanned.confirmed_seconds, 300);
        assert_eq!(scanned.idle_segments.len(), 1);

        // Resolving through Runtime keeps the same separation.
        let resolved = rt
            .resolve_task_session_idle(
                &scanned.id,
                &scanned.idle_segments[0].id,
                "counted",
            )
            .unwrap();
        assert_eq!(resolved.confirmed_seconds, 600);
        assert_eq!(resolved.input_active_seconds, 300);
    }

    #[test]
    fn runtime_without_any_observations_does_not_invent_idle() {
        let rt = crate::runtime::tests::runtime();
        let now = Local::now().timestamp_millis();
        let start = (now - 20 * 60 * 1000).div_euclid(60_000) * 60_000;
        let end = start + 10 * 60 * 1000;
        let session = rt
            .sessions
            .lock()
            .start_session(
                &StartTaskSessionInput {
                    todo_id: "todo-empty".into(),
                    ..Default::default()
                },
                start,
                &BTreeMap::new(),
                false,
            )
            .unwrap();
        rt.sessions
            .lock()
            .stop_session(&session.id, end, &BTreeMap::new(), false)
            .unwrap();
        rt.sessions
            .lock()
            .reset_idle_scan_for_test(&session.id)
            .unwrap();
        let listed = rt.list_task_sessions(Some("todo-empty")).unwrap();
        assert_eq!(listed[0].pending_idle_seconds, 0);
        assert_eq!(listed[0].confirmed_seconds, 600);
        assert_eq!(listed[0].input_active_seconds, 0);
    }

    #[test]
    fn runtime_concurrent_start_switch_keeps_single_active() {
        let rt = Arc::new(crate::runtime::tests::runtime());
        let handles: Vec<_> = (0..6)
            .map(|index| {
                let rt = Arc::clone(&rt);
                std::thread::spawn(move || {
                    rt.start_task_session(&StartTaskSessionInput {
                        todo_id: format!("task-{index}"),
                        replace_active: true,
                        ..Default::default()
                    })
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
        let sessions = rt.list_task_sessions(None).unwrap();
        assert_eq!(sessions.len(), 6);
        assert_eq!(
            sessions
                .iter()
                .filter(|s| matches!(s.status.as_str(), "running" | "paused" | "interrupted"))
                .count(),
            1
        );
        assert_eq!(
            sessions.iter().filter(|s| s.status == "completed").count(),
            5
        );
    }

    #[test]
    fn runtime_threshold_setting_persists_and_applies_to_new_session() {
        let rt = crate::runtime::tests::runtime();
        assert_eq!(
            rt.task_session_settings().unwrap().idle_threshold_seconds,
            300
        );
        let updated = rt.set_task_session_settings(120).unwrap();
        assert_eq!(updated.idle_threshold_seconds, 120);
        assert!(rt.set_task_session_settings(5).is_err());
        let started = rt
            .start_task_session(&StartTaskSessionInput {
                todo_id: "threshold".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(started.idle_threshold_seconds, 120);
        rt.stop_task_session(&started.id).unwrap();
    }
}
