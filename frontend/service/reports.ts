import { invoke } from "@tauri-apps/api/core";
import type { PeriodKind, PeriodReportBundle } from "../periodReport";
import type { WeeklyReviewDecision, WeeklyReviewRecord } from "../weeklyReview";
import { desktop, todosDemoNow } from "./runtime";
import {
  demoGetWeeklyReview,
  demoOpenPeriodReport,
  demoSaveWeeklyReview,
} from "./demo/periodReport";

/** Open the latest frozen snapshot for a week/month, generating it on demand. */
export async function openPeriodReport(
  kind: PeriodKind,
  anchorDate: string,
  regenerate: boolean,
): Promise<PeriodReportBundle> {
  if (todosDemoNow()) {
    return demoOpenPeriodReport(kind, anchorDate, regenerate);
  }
  if (!desktop) {
    throw new Error("周/月报需要 FlowDesk 桌面端；浏览器预览请打开演示模式。");
  }
  return invoke<PeriodReportBundle>("open_period_report", {
    kind,
    anchorDate,
    regenerate,
  });
}

/** Read persisted weekly-review decisions for the week containing a date. */
export async function getWeeklyReview(
  weekStart: string,
): Promise<WeeklyReviewRecord> {
  if (todosDemoNow()) return demoGetWeeklyReview(weekStart);
  if (!desktop) {
    return { weekStart, updatedAt: "", decisions: [] };
  }
  return invoke<WeeklyReviewRecord>("get_weekly_review", { weekStart });
}

/** Persist the complete decision list for one week in the independent report
 *  store; this never edits todos.json. */
export async function saveWeeklyReview(
  weekStart: string,
  decisions: WeeklyReviewDecision[],
): Promise<WeeklyReviewRecord> {
  if (todosDemoNow()) return demoSaveWeeklyReview(weekStart, decisions);
  if (!desktop) {
    return {
      weekStart,
      updatedAt: new Date().toISOString(),
      decisions,
    };
  }
  return invoke<WeeklyReviewRecord>("save_weekly_review", {
    weekStart,
    decisions,
  });
}

/** Save a text/Markdown export through the native dialog on desktop, or a
 *  browser download in demo/preview mode. */
export async function exportPeriodReportText(
  text: string,
  defaultName: string,
  label: string,
  extension: "md" | "txt",
): Promise<boolean> {
  if (!desktop) {
    const url = URL.createObjectURL(
      new Blob([text], {
        type:
          extension === "md"
            ? "text/markdown;charset=utf-8"
            : "text/plain;charset=utf-8",
      }),
    );
    const link = document.createElement("a");
    link.href = url;
    link.download = defaultName;
    link.click();
    URL.revokeObjectURL(url);
    return true;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeTextFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: defaultName,
    filters: [{ name: label, extensions: [extension] }],
  });
  if (!file) return false;
  await writeTextFile(file, text);
  return true;
}
