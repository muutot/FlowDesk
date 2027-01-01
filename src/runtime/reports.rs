//! On-demand weekly/monthly report snapshots and weekly-review decisions.
//! This layer only reads existing stores when a snapshot is missing or the
//! user explicitly regenerates; it never schedules background work.

use super::*;
use crate::meeting::MeetingItem;
use crate::period_report::{
    self, PeriodKind, PeriodReportBundle, PeriodReportsFile, PeriodWindow,
    WeeklyReviewDecisionRecord, WeeklyReviewRecord,
};
use crate::timeline::{self, DayFacts, DayFactsInputs, DaySources};
use crate::todo::TodoItem;
use chrono::NaiveDate;

impl Runtime {
    /// Open the latest stored snapshot for a week/month, generating it on
    /// demand when absent. `regenerate` appends a new revision while keeping
    /// earlier snapshots intact.
    #[allow(clippy::too_many_arguments)]
    pub fn open_period_report(
        &self,
        kind: &str,
        anchor_date: &str,
        regenerate: bool,
        today: NaiveDate,
        captured_at: &str,
        todos: &[TodoItem],
        meetings: &[MeetingItem],
    ) -> Result<PeriodReportBundle, String> {
        let _guard = self.report_store.lock();
        let kind = PeriodKind::parse(kind)?;
        let anchor = period_report::parse_date(anchor_date)?;
        let window = period_report::resolve_window(kind, anchor, today)?;
        let mut file = period_report::load_period_reports(&self.data_dir)?;
        if !regenerate {
            if let Some(current) = file.latest_for_period(kind, &window.period_key) {
                let current = current.clone();
                let history = file.history_for_period(kind, &window.period_key);
                return Ok(PeriodReportBundle { current, history });
            }
        }
        let facts = self.collect_period_day_facts(&window, todos, meetings)?;
        let revision = file.next_revision(kind, &window.period_key);
        let snapshot = period_report::build_period_snapshot(&window, captured_at, revision, &facts)?;
        file.push_snapshot(snapshot.clone());
        period_report::save_period_reports(&self.data_dir, &file)?;
        let history = file.history_for_period(kind, &window.period_key);
        Ok(PeriodReportBundle {
            current: snapshot,
            history,
        })
    }

    fn collect_period_day_facts(
        &self,
        window: &PeriodWindow,
        todos: &[TodoItem],
        meetings: &[MeetingItem],
    ) -> Result<BTreeMap<String, DayFacts>, String> {
        let earliest = window.range_start.min(window.comparison_start);
        let latest = window.range_end.max(window.comparison_end);
        let earliest_key = earliest.format("%Y-%m-%d").to_string();
        let latest_key = latest.format("%Y-%m-%d").to_string();

        let sessions = self.list_task_sessions(None)?;

        let pending_rows = {
            let data = self.data.read();
            data.pending_in_range(&earliest_key, &latest_key)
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
            activity.range(&earliest_key, &latest_key)?
        };
        let merged = analytics::merge_pending(persisted, &pending_map, &earliest_key, &latest_key);
        let mut buckets_by_date: BTreeMap<String, Vec<analytics::Bucket>> = BTreeMap::new();
        for bucket in merged {
            buckets_by_date
                .entry(bucket.date.clone())
                .or_default()
                .push(bucket);
        }

        let network_report = self.network.report(&earliest_key, &latest_key)?;
        let mut network_by_date: HashMap<String, crate::network_monitor::DailyTraffic> =
            network_report
                .days
                .into_iter()
                .map(|row| (row.date.clone(), row))
                .collect();

        let store = self.foreground.store();
        let categories = store.categories().list_categories()?;
        let resolver = |app: &str| store.category_of(app);
        let mut facts = BTreeMap::new();
        let mut cursor = earliest;
        loop {
            let date = cursor.format("%Y-%m-%d").to_string();
            let sources = DaySources {
                hourly: store.hourly_for_day(&date)?,
                segments: store.segments_for_day(&date)?,
                buckets: buckets_by_date.remove(&date).unwrap_or_default(),
                network: network_by_date.remove(&date),
            };
            let inputs = DayFactsInputs {
                date: &date,
                sources: &sources,
                todos,
                meetings,
                sessions: &sessions,
                categories: &categories,
                category_of: &resolver,
            };
            let day_facts = timeline::build_day_facts(&inputs)?;
            facts.insert(date, day_facts);
            if cursor == latest {
                break;
            }
            cursor = cursor
                .succ_opt()
                .ok_or_else(|| "日期超出支持范围".to_string())?;
        }
        Ok(facts)
    }

    pub fn get_weekly_review(&self, week_start: &str) -> Result<WeeklyReviewRecord, String> {
        let _guard = self.report_store.lock();
        let normalized = period_report::normalize_week_start(week_start)?;
        let file = period_report::load_period_reports(&self.data_dir)?;
        Ok(file.weekly_review(&normalized))
    }

    pub fn save_weekly_review(
        &self,
        week_start: &str,
        decisions: Vec<WeeklyReviewDecisionRecord>,
        updated_at: &str,
    ) -> Result<WeeklyReviewRecord, String> {
        let _guard = self.report_store.lock();
        let normalized = period_report::normalize_week_start(week_start)?;
        let record = WeeklyReviewRecord {
            week_start: normalized.clone(),
            updated_at: updated_at.to_string(),
            decisions,
        };
        let mut file: PeriodReportsFile = period_report::load_period_reports(&self.data_dir)?;
        file.upsert_weekly_review(record);
        period_report::save_period_reports(&self.data_dir, &file)?;
        Ok(file.weekly_review(&normalized))
    }
}

#[cfg(test)]
mod tests;
