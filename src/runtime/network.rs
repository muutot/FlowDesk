use super::*;

#[cfg(test)]
mod tests;

impl Runtime {
    /// Aggregate daily network traffic report (upload/download bytes),
    /// independent of the input journal.
    pub fn network_report(&self, start: &str, end: &str) -> Result<Value, String> {
        let report = self.network.report(start, end)?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }
    /// Change the adapter selection (`auto` / `all` / `specific` + GUID) and
    /// persist it in `<data_dir>/network-settings.json`.
    pub fn set_network_selection(
        &self,
        mode: &str,
        adapter: Option<String>,
    ) -> Result<Value, String> {
        let selection = crate::network_monitor::NetworkSelection {
            mode: mode.to_string(),
            adapter,
        };
        let saved = self.network.set_selection(&selection)?;
        serde_json::to_value(saved).map_err(|e| e.to_string())
    }

    /// Parse TrafficMonitor's `history_traffic.dat` and report what an import
    /// would cover, without touching the store.
    pub fn preview_traffic_monitor_import(&self, text: &str) -> Result<Value, String> {
        let rows = self.parse_traffic_monitor_rows(text)?;
        let existing_days = self.network.existing_days(&rows)?;
        let summary =
            crate::network_monitor::summarize_traffic_monitor_history(&rows, existing_days);
        serde_json::to_value(summary).map_err(|e| e.to_string())
    }

    /// Replace FlowDesk's daily traffic rows with TrafficMonitor's history.
    ///
    /// Only dates present in the file are replaced; days FlowDesk recorded
    /// that the file does not contain are kept. Same guard order as
    /// `Runtime::import`: pause the collector, flush pending totals first so
    /// an earlier in-memory total cannot be written over the imported rows
    /// later, then hold `operation` while the store is rewritten and today's
    /// in-memory totals are reloaded from it.
    pub fn import_traffic_monitor_history(&self, text: &str) -> Result<Value, String> {
        let rows = self.parse_traffic_monitor_rows(text)?;
        let existing_days = self.network.existing_days(&rows)?;
        let previous_paused = {
            let mut d = self.data.write();
            let previous = d.paused;
            d.paused = true;
            previous
        };
        if let Err(error) = self.flush() {
            self.data.write().paused = previous_paused;
            return Err(error);
        }
        let result = {
            let _operation = self.operation.lock();
            self.network.import_backup(&rows, ImportMode::Overwrite)
        };
        self.data.write().paused = previous_paused;
        // Pick up the restored pause state and re-baseline counters after
        // the store swap.
        self.network.wake();
        result?;
        self.change_tx.send_modify(|_| ());
        let summary =
            crate::network_monitor::summarize_traffic_monitor_history(&rows, existing_days);
        serde_json::to_value(summary).map_err(|e| e.to_string())
    }

    fn parse_traffic_monitor_rows(
        &self,
        text: &str,
    ) -> Result<Vec<crate::network_monitor::DailyTraffic>, String> {
        if text.len() > MAX_IMPORT_BYTES {
            return Err("导入文件超过 100MB 限制".into());
        }
        let today = Local::now().format("%Y-%m-%d").to_string();
        crate::network_monitor::parse_traffic_monitor_history(text, &today)
    }
}
