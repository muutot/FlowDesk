import { invoke } from "@tauri-apps/api/core";
import type {
  NetworkBudgetSettings,
  NetworkBudgetStatus,
  NetworkReport,
  NetworkSelection,
  NetworkTrafficExportFormat,
  TrafficMonitorImportSummary,
} from "../types";
import {
  DEMO_NETWORK_BUDGET,
  demoNetworkBudgetStatus,
  demoNetworkReport,
} from "../networkDemo";
import { selectTrafficMonitorHistory } from "./files";
import { desktop } from "./runtime";

// ---- Aggregate daily network traffic (upload/download bytes) ---------------
let demoNetworkSelection: NetworkSelection = { mode: "auto", adapter: null };
let demoNetworkBudget: NetworkBudgetSettings = DEMO_NETWORK_BUDGET;
let demoBudgetResetCycle: string | null = null;

export async function getNetworkReport(
  start: string,
  end: string,
  demo: boolean,
): Promise<NetworkReport> {
  if (demo)
    return demoNetworkReport(
      start,
      end,
      demoNetworkSelection,
      demoNetworkBudget,
      demoBudgetResetCycle,
    );
  if (!desktop)
    throw new Error("请在 Tauri 桌面端连接真实采集数据，或打开演示预览。");
  return invoke("get_network_report", { start, end });
}

/** Persist the adapter selection (`auto`, `all`, or `specific` + GUID). */
export async function setNetworkSelection(
  mode: NetworkSelection["mode"],
  adapter: string | null,
): Promise<NetworkSelection> {
  if (!desktop) {
    demoNetworkSelection = {
      mode,
      adapter: mode === "specific" ? adapter : null,
    };
    return demoNetworkSelection;
  }
  return invoke("set_network_selection", { mode, adapter });
}

/** Persist monthly budget settings and return the recomputed cycle status. */
export async function setNetworkBudget(
  settings: NetworkBudgetSettings,
): Promise<NetworkBudgetStatus> {
  if (!desktop) {
    demoNetworkBudget = { ...settings };
    demoBudgetResetCycle = null;
    return demoNetworkBudgetStatus(demoNetworkBudget);
  }
  return invoke("set_network_budget", {
    enabled: settings.enabled,
    limitBytes: settings.limit_bytes,
    cycleStartDay: settings.cycle_start_day,
    basis: settings.basis,
    forecastMode: settings.forecast_mode,
  });
}

/** Clear the current cycle's triggered budget thresholds so alerts can fire again. */
export async function resetNetworkBudgetAlerts(): Promise<NetworkBudgetStatus> {
  if (!desktop) {
    const status = demoNetworkBudgetStatus(demoNetworkBudget);
    demoBudgetResetCycle = status.cycle_start;
    return { ...status, triggered: [] };
  }
  return invoke("reset_network_budget_alerts");
}

/** Enable/disable the `network-live` event stream for the calling window. */
export async function setNetworkLive(enabled: boolean): Promise<void> {
  if (desktop) await invoke("set_network_live", { enabled });
}

const TRAFFIC_MONITOR_IMPORT_UNAVAILABLE =
  "请在 Tauri 桌面端连接真实采集数据后导入 TrafficMonitor 历史流量。";

/** Parse `history_traffic.dat` and describe what importing it would replace. */
export async function previewTrafficMonitorImport(
  text: string,
): Promise<TrafficMonitorImportSummary> {
  if (!desktop) throw new Error(TRAFFIC_MONITOR_IMPORT_UNAVAILABLE);
  return invoke("preview_traffic_monitor_import", { text });
}

/** Replace FlowDesk's daily traffic with TrafficMonitor's history file. */
export async function importTrafficMonitorHistory(
  text: string,
): Promise<TrafficMonitorImportSummary> {
  if (!desktop) throw new Error(TRAFFIC_MONITOR_IMPORT_UNAVAILABLE);
  return invoke("import_traffic_monitor_history", { text });
}

/** Pick a TrafficMonitor `history_traffic.dat` and preview what importing it
 *  would replace. `null` means the user cancelled the file picker. */
export async function readTrafficMonitorImport(): Promise<{
  text: string;
  preview: TrafficMonitorImportSummary;
} | null> {
  if (!desktop) throw new Error(TRAFFIC_MONITOR_IMPORT_UNAVAILABLE);
  const text = await selectTrafficMonitorHistory();
  if (text === null) return null;
  const preview = await previewTrafficMonitorImport(text);
  return { text, preview };
}

const NETWORK_TRAFFIC_EXPORT_UNAVAILABLE =
  "请在 Tauri 桌面端连接真实采集数据后导出网络流量。";

/** Export every recorded daily row (including unflushed today) as a
 *  TrafficMonitor-compatible `history_traffic.dat` or a CSV table. Returns
 *  `false` when the user cancels the save dialog. */
export async function exportNetworkTraffic(
  format: NetworkTrafficExportFormat,
): Promise<boolean> {
  if (!desktop) throw new Error(NETWORK_TRAFFIC_EXPORT_UNAVAILABLE);
  const text = await invoke<string>("export_network_traffic", { format });
  const name =
    "flowdesk-network-" +
    new Date().toISOString().slice(0, 10) +
    (format === "csv" ? ".csv" : ".dat");
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeTextFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: name,
    filters: [
      format === "csv"
        ? { name: "网络流量 CSV", extensions: ["csv"] }
        : { name: "TrafficMonitor 历史流量", extensions: ["dat"] },
    ],
  });
  if (!file) return false;
  await writeTextFile(file, text);
  return true;
}
