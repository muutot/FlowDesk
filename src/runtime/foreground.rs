use super::*;

#[cfg(test)]
mod tests;

impl Runtime {
    /// Foreground app usage time report, independent of the input journal.
    pub fn foreground_report(&self, start: &str, end: &str) -> Result<Value, String> {
        analytics::validate_range(start, end)?;
        let rows = self.foreground.report(start, end)?;
        let total: u64 = rows.iter().map(|r| r.seconds).sum();
        let apps: Vec<Value> = rows
            .iter()
            .map(|r| {
                json!({
                    "app": r.app,
                    "seconds": r.seconds,
                    // Use the user-override-aware resolver so the app list and the
                    // category aggregates always agree (builtin fallback inside).
                    "category": self.foreground.store().category_of(&r.app),
                })
            })
            .collect();
        let categories: Vec<Value> = self
            .foreground
            .report_by_category(start, end)?
            .iter()
            .map(|r| json!({"category": r.category, "seconds": r.seconds}))
            .collect();
        let by_date: Vec<Value> = self
            .foreground
            .report_by_date(start, end)?
            .iter()
            .map(|d| {
                json!({
                    "date": d.date,
                    "categories": d.categories.iter().map(|c| json!({
                        "category": c.category, "seconds": c.seconds
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        // Hour-of-day distribution for the end date (the day being viewed in
        // day mode). Each slot has per-category seconds for the 24h stacked bar.
        let by_hour: Vec<Value> = self
            .foreground
            .report_by_hour(end)?
            .iter()
            .map(|h| {
                json!({
                    "hour": h.hour,
                    "categories": h.categories.iter().map(|c| json!({
                        "category": c.category, "seconds": c.seconds
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        // Custom category metadata (id -> name/color) so the frontend can
        // render user-defined categories without a separate round-trip.
        let categories_meta: Vec<Value> = self
            .foreground
            .store()
            .categories()
            .list_categories()
            .unwrap_or_default()
            .iter()
            .map(|c| json!({"id": c.id, "name": c.name, "color": c.color}))
            .collect();
        let assignments: Vec<Value> = self
            .foreground
            .store()
            .categories()
            .list_assignments()
            .unwrap_or_default()
            .iter()
            .map(|a| json!({"app": a.process_name, "category": a.category_id}))
            .collect();
        Ok(json!({
            "start": start, "end": end, "total_seconds": total,
            "apps": apps, "categories": categories, "by_date": by_date,
            "by_hour": by_hour, "categories_meta": categories_meta,
            "assignments": assignments,
        }))
    }
    // ---- User-defined foreground app categories ----------------------------
pub(super)     fn category_store(&self) -> Arc<crate::categories::CategoryStore> {
        Arc::clone(self.foreground.store().categories())
    }
    pub fn list_categories(&self) -> Result<Value, String> {
        Ok(
            serde_json::to_value(self.category_store().list_categories()?)
                .map_err(|e| e.to_string())?,
        )
    }
    pub fn create_category(
        &self,
        input: crate::categories::CategoryInput,
    ) -> Result<Value, String> {
        Ok(
            serde_json::to_value(self.category_store().create_category(input)?)
                .map_err(|e| e.to_string())?,
        )
    }
    pub fn update_category(
        &self,
        id: &str,
        patch: crate::categories::CategoryPatch,
    ) -> Result<(), String> {
        self.category_store().update_category(id, patch)
    }
    pub fn delete_category(&self, id: &str) -> Result<(), String> {
        let result = self.category_store().delete_category(id);
        if result.is_ok() {
            self.clear_report_caches();
        }
        result
    }
    pub fn assign_app_category(&self, app: &str, category_id: &str) -> Result<(), String> {
        let result = self.category_store().assign_app(app, category_id);
        if result.is_ok() {
            self.clear_report_caches();
        }
        result
    }
    pub fn unassign_app(&self, app: &str) -> Result<(), String> {
        let result = self.category_store().unassign_app(app);
        if result.is_ok() {
            self.clear_report_caches();
        }
        result
    }
    /// Merge a renamed app into another identity. Usage buckets and category
    /// mapping move in one foreground-store transaction before caches clear.
    pub fn merge_app(&self, from: &str, to: &str) -> Result<(), String> {
        self.foreground.merge_app(from, to)?;
        self.clear_report_caches();
        Ok(())
    }

    pub fn list_unclassified_apps(&self) -> Result<Value, String> {
        Ok(
            serde_json::to_value(self.category_store().list_unclassified_apps(7)?)
                .map_err(|e| e.to_string())?,
        )
    }
}
