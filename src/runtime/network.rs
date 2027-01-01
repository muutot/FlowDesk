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

    /// Persist the monthly network budget and return the current status.
    pub fn set_network_budget(
        &self,
        enabled: bool,
        limit_bytes: u64,
        cycle_start_day: u8,
        basis: &str,
        forecast_mode: &str,
    ) -> Result<Value, String> {
        let settings = crate::network_monitor::NetworkBudgetSettings::from_parts(
            enabled,
            limit_bytes,
            cycle_start_day,
            basis,
            forecast_mode,
        )?;
        let status = self.network.set_budget(settings)?;
        serde_json::to_value(status).map_err(|e| e.to_string())
    }

    /// Clear the current cycle's already-triggered budget thresholds so each
    /// threshold may notify once again this cycle.
    pub fn reset_network_budget_alerts(&self) -> Result<Value, String> {
        let status = self.network.reset_budget_alerts()?;
        serde_json::to_value(status).map_err(|e| e.to_string())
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
    /// `Runtime::import`: acquire `operation` first, then pause the collector
    /// and flush pending totals before rewriting the store and reloading
    /// today's in-memory totals.
    pub fn import_traffic_monitor_history(&self, text: &str) -> Result<Value, String> {
        let rows = self.parse_traffic_monitor_rows(text)?;
        // Serialize the coverage snapshot, pause flag, flush and store swap
        // with imports and other exclusive operations.
        let _operation = self.operation.lock();
        let existing_days = self.network.existing_days(&rows)?;
        self.mutate_gate(|gate| {
            gate.set_operation_paused(true);
        });
        if let Err(error) = self.flush_locked() {
            self.mutate_gate(|gate| {
                gate.set_operation_paused(false);
            });
            return Err(error);
        }
        if let Err(error) = self.create_restore_point_locked("traffic-import") {
            self.mutate_gate(|gate| {
                gate.set_operation_paused(false);
            });
            return Err(error);
        }
        let result = self.network.import_backup(&rows, ImportMode::Overwrite);
        // Pick up the restored pause state and re-baseline counters after
        // the store swap. Clear the operation source for both success and
        // failure so manual/session pause sources survive and any failure is
        // visible to subscribed UIs.
        self.mutate_gate(|gate| {
            gate.set_operation_paused(false);
        });
        result?;
        let summary =
            crate::network_monitor::summarize_traffic_monitor_history(&rows, existing_days);
        serde_json::to_value(summary).map_err(|e| e.to_string())
    }

    /// Export every recorded daily row (including unflushed in-memory totals)
    /// as text: `"trafficmonitor"` produces a `history_traffic.dat` that
    /// TrafficMonitor can load, `"csv"` a UTF-8 CSV table with exact bytes.
    pub fn export_network_traffic(&self, format: &str) -> Result<String, String> {
        match format {
            "trafficmonitor" | "csv" => {}
            _ => return Err(format!("不支持的导出格式：{format}")),
        }
        let rows = self.network.snapshot()?;
        if rows.is_empty() {
            return Err("还没有可导出的网络流量记录".into());
        }
        match format {
            "trafficmonitor" => Ok(crate::network_monitor::format_traffic_monitor_history(
                &rows,
            )),
            _ => Ok(format_network_traffic_csv(&rows)),
        }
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

/// UTF-8 CSV with BOM and CRLF, matching the report CSV style: ascending
/// `date,up_bytes,down_bytes` rows so spreadsheets show exact stored bytes.
fn format_network_traffic_csv(rows: &[crate::network_monitor::DailyTraffic]) -> String {
    let mut sorted: Vec<_> = rows.iter().collect();
    sorted.sort_by(|a, b| a.date.cmp(&b.date));
    let mut out = String::from("\u{feff}\"date\",\"up_bytes\",\"down_bytes\"\r\n");
    for row in sorted {
        out.push_str(&format!(
            "\"{}\",\"{}\",\"{}\"\r\n",
            row.date, row.up_bytes, row.down_bytes
        ));
    }
    out
}
