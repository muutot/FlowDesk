import { invoke } from "@tauri-apps/api/core";
import type { NetworkReport, NetworkSelection } from "../types";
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
