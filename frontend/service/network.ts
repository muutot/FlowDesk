import { invoke } from "@tauri-apps/api/core";
import type {
  NetworkReport,
  NetworkSelection,
  TrafficMonitorImportSummary,
} from "../types";
import { demoNetworkReport } from "../networkDemo";
import { desktop } from "./runtime";

// ---- Aggregate daily network traffic (upload/download bytes) ---------------
let demoNetworkSelection: NetworkSelection = { mode: "auto", adapter: null };

export async function getNetworkReport(
  start: string,
  end: string,
  demo: boolean,
): Promise<NetworkReport> {
  if (demo) return demoNetworkReport(start, end, demoNetworkSelection);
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
