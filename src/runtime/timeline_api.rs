//! Runtime gathering for the one-day timeline and local daily report card.
//! All aggregation semantics live in `crate::timeline`; this layer only reads
//! existing stores (including unflushed activity pending deltas) and performs
//! no polling, timers or extra capture.

use super::*;
use crate::meeting::MeetingItem;
use crate::timeline::{self, DayOverview, DaySources, OverviewInputs};
use crate::todo::TodoItem;

impl Runtime {
    /// Build the full-day timeline and deterministic daily report data for
    /// `date`. `todos` and `meetings` are passed by the desktop command from
    /// their JSON stores; the runtime itself owns activity, foreground,
    /// network and task-session data.
    pub fn day_overview(
        &self,
        date: &str,
        todos: &[TodoItem],
        meetings: &[MeetingItem],
    ) -> Result<DayOverview, String> {
        let previous_dates = timeline::report_dates(date)?;
        let start_date = previous_dates
            .first()
            .cloned()
            .ok_or_else(|| "日期超出支持范围".to_string())?;
        let end_date = date.to_string();

        let sessions = self.list_task_sessions(None)?;

        let pending_rows = {
            let data = self.data.read();
            data.pending_in_range(&start_date, &end_date)
        };
        let pending_map: BTreeMap<(i64, Arc<str>), analytics::Bucket> = pending_rows
            .into_iter()
            .map(|bucket| {
                let key = (bucket.minute, Arc::<str>::from(bucket.app.as_str()));
                (key, bucket)
            })
            .collect();
        let persisted = {
            let activity = self.activity.lock();
            activity.range(&start_date, &end_date)?
        };
        let merged = analytics::merge_pending(persisted, &pending_map, &start_date, &end_date);
        let mut buckets_by_date: BTreeMap<String, Vec<analytics::Bucket>> = BTreeMap::new();
        for bucket in merged {
            buckets_by_date
                .entry(bucket.date.clone())
                .or_default()
                .push(bucket);
        }

        let network_report = self.network.report(&start_date, &end_date)?;
        let mut network_by_date: HashMap<String, crate::network_monitor::DailyTraffic> =
            network_report
                .days
                .into_iter()
                .map(|row| (row.date.clone(), row))
                .collect();

        let store = self.foreground.store();
        let today_sources = DaySources {
            hourly: store.hourly_for_day(date)?,
            segments: store.segments_for_day(date)?,
            buckets: buckets_by_date.remove(date).unwrap_or_default(),
            network: network_by_date.remove(date),
        };
        let mut previous_sources: Vec<(String, DaySources)> = Vec::with_capacity(7);
        for previous_date in &previous_dates {
            previous_sources.push((
                previous_date.clone(),
                DaySources {
                    hourly: store.hourly_for_day(previous_date)?,
                    segments: Vec::new(),
                    buckets: buckets_by_date.remove(previous_date).unwrap_or_default(),
                    network: network_by_date.remove(previous_date),
                },
            ));
        }

        let categories = store.categories().list_categories()?;
        let resolver = |app: &str| store.category_of(app);
        let inputs = OverviewInputs {
            date,
            today: &today_sources,
            previous_seven_days: &previous_sources,
            todos,
            meetings,
            sessions: &sessions,
            categories: &categories,
            category_of: &resolver,
        };
        timeline::build_day_overview(&inputs)
    }
}

#[cfg(test)]
mod tests;
