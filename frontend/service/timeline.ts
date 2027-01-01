import { invoke } from "@tauri-apps/api/core";
import type { DayOverview } from "../types";
import { desktop } from "./runtime";
import { demoDayOverview } from "./demo/timeline";

/** One local day's timeline and deterministic report data. */
export async function getDayOverview(
  date: string,
  demo: boolean,
): Promise<DayOverview> {
  if (demo) return demoDayOverview(date);
  if (!desktop) {
    throw new Error(
      "一日时间线需要 FlowDesk 桌面端；浏览器预览请打开演示模式。",
    );
  }
  return invoke<DayOverview>("get_day_overview", { date });
}
