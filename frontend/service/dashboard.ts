import { invoke } from "@tauri-apps/api/core";
import type { ForegroundReport, Report, Status } from "../types";
import { demoReport } from "../lib";
import { desktop } from "./runtime";
import { demoForeground } from "./demo/foreground";

let paused = false;
export async function getReport(
  start: string,
  end: string,
  demo: boolean,
): Promise<Report> {
  if (demo) return demoReport(start, end);
  if (!desktop)
    throw new Error("请在 Tauri 桌面端连接真实采集数据，或打开演示预览。");
  return invoke("get_report", { start, end });
}

/// Foreground app usage time. Only the desktop collector records this (it
/// needs a 5s sampler + GetLastInputInfo); demo/browser previews get synthetic
/// data shaped like a plausible workday so the charts are not empty.
export async function getForegroundTime(
  start: string,
  end: string,
  demo: boolean,
): Promise<ForegroundReport> {
  if (demo) return demoForeground(start, end);
  if (!desktop)
    return {
      start,
      end,
      total_seconds: 0,
      apps: [],
      categories: [],
      by_date: [],
      by_hour: [],
    };
  return invoke("get_foreground_time", { start, end });
}

export async function getStatus(demo: boolean): Promise<Status> {
  if (demo) {
    return {
      paused,
      backend: "演示数据",
      listener: "未连接采集器",
      data_dir: "演示模式 · 不访问本地统计数据库",
      last_saved: null,
      save_error: null,
      save_interval_secs: 60,
    };
  }
  if (!desktop) throw new Error("桌面采集器未连接");
  return invoke("get_status");
}
export async function pause(value: boolean, demo: boolean) {
  if (demo) {
    paused = value;
    return getStatus(true);
  }
  return invoke<Status>("set_paused", { paused: value });
}
