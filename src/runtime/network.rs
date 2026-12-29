use super::*;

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
}
