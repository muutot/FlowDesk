import { invoke } from "@tauri-apps/api/core";
import type { Report } from "../types";
import { reportCSV } from "../lib";
import { desktop } from "./runtime";

export function download(text: string, name: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}
export async function exportFile(
  report: Report,
  demo: boolean,
  format: "json" | "csv",
) {
  if (format === "json" && !desktop && !demo)
    throw new Error(
      "JSON 备份仅在桌面端或演示预览中可用；普通浏览器预览请导出 CSV。",
    );
  const name = "input-" + report.start + "_" + report.end + "." + format;
  const text =
    format === "csv"
      ? reportCSV(report)
      : demo
        ? JSON.stringify({ schema: "flowdesk-preview/v1", report }, null, 2)
        : await invoke<string>("export_data");
  if (!desktop) {
    download(
      text,
      name,
      format === "csv" ? "text/csv;charset=utf-8" : "application/json",
    );
    return true;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeTextFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: name,
    filters: [
      {
        name: format === "csv" ? "CSV 统计报表" : "JSON 键鼠统计备份",
        extensions: [format],
      },
    ],
  });
  if (!file) return false;
  await writeTextFile(file, text);
  return true;
}
function downloadBytes(bytes: Uint8Array, name: string, type: string) {
  const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}

/** Save a locally rendered report image; browser previews download a Blob. */
export async function exportReportPng(
  bytes: Uint8Array,
  name: string,
): Promise<boolean> {
  if (!desktop) {
    downloadBytes(bytes, name, "image/png");
    return true;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: name,
    filters: [{ name: "PNG 日报图片", extensions: ["png"] }],
  });
  if (!file) return false;
  await writeFile(file, bytes);
  return true;
}

/** Copy report text locally, preferring the async clipboard API. */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back to a temporary textarea when clipboard permission is denied.
  }
  if (typeof document === "undefined") return false;
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  let copied = false;
  try {
    copied = document.execCommand("copy");
  } catch {
    copied = false;
  }
  document.body.removeChild(area);
  return copied;
}

export async function selectImport(): Promise<string | null> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const file = await open({
    multiple: false,
    filters: [{ name: "FlowDesk JSON 备份", extensions: ["json"] }],
  });
  if (!file) return null;
  const { readTextFile } = await import("@tauri-apps/plugin-fs");
  return readTextFile(file);
}
/** Pick and read a TrafficMonitor `history_traffic.dat` file. */
export async function selectTrafficMonitorHistory(): Promise<string | null> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const file = await open({
    multiple: false,
    filters: [
      {
        name: "TrafficMonitor 历史流量 (history_traffic.dat)",
        extensions: ["dat"],
      },
      { name: "所有文件", extensions: ["*"] },
    ],
  });
  if (!file) return null;
  const { readTextFile } = await import("@tauri-apps/plugin-fs");
  return readTextFile(file);
}
