use super::*;

#[derive(Default)]
pub struct ActivityBuffer {
    pub pending: BTreeMap<(i64, Arc<str>), Bucket>,
}

impl ActivityBuffer {
    /// Record an event into the minute bucket. `epoch_secs` is the event's
    /// whole unix second (computed once on the hot path); the local date is
    /// derived lazily only when a new `(minute, app)` bucket is created.
    pub fn record_at(&mut self, epoch_secs: i64, kind: EventKind, app: &Arc<str>) {
        let minute = epoch_secs.div_euclid(60) * 60;
        let second = epoch_secs.rem_euclid(60) as u32;
        let row = self
            .pending
            .entry((minute, Arc::clone(app)))
            .or_insert_with(|| Bucket {
                minute,
                date: Local
                    .timestamp_opt(epoch_secs, 0)
                    .single()
                    .map(|t| t.format("%Y-%m-%d").to_string())
                    .unwrap_or_default(),
                app: app.to_string(),
                ..Bucket::default()
            });
        match kind {
            EventKind::Keyboard => row.keys += 1,
            EventKind::MouseClick => row.clicks += 1,
            EventKind::Other => row.scrolls += 1,
        }
        row.active_mask |= 1_u64 << second;
    }
}
