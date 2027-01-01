import { invoke } from "@tauri-apps/api/core";
import * as service from "./service";
import type { ReminderOpenTarget } from "./types";

export function openFloatingOverview(onError: (message: string) => void): void {
  if (service.desktop) {
    void invoke("open_overview_panel").catch((e) =>
      onError("无法打开悬浮总览：" + String(e)),
    );
    return;
  }
  const url = new URL(window.location.href);
  url.hash = "panel";
  // We're in the browser branch (no Tauri collector), so without demo data
  // the panel would render nothing but a connection error.
  url.searchParams.set("demo", "1");
  window.open(
    url.toString(),
    "keymouse-overview-panel",
    "popup=yes,width=420,height=680",
  );
}

export function closeFloatingOverview(): void {
  if (service.desktop) {
    void invoke("hide_overview_panel");
    return;
  }
  if (window.opener && !window.opener.closed) {
    window.close();
    return;
  }
  window.location.hash = "";
}

export function showMainWindow(): void {
  if (service.desktop) {
    void invoke("show_main_window");
    return;
  }
  if (window.opener && !window.opener.closed) {
    window.opener.focus();
    return;
  }
  window.location.hash = "";
}

export function minimizeMainWindow(): void {
  if (service.desktop) void invoke("minimize_main_window");
}

export function toggleMainWindow(): void {
  if (service.desktop) void invoke("toggle_maximize_main_window");
}

export function hideMainWindow(): void {
  if (service.desktop) void invoke("hide_main_window");
}

/** Close the small quick-capture window; the backend destroys its WebView so
 * tray mode returns to zero WebViews. Browser preview just closes the tab. */
export async function hideQuickCapture(): Promise<void> {
  if (service.desktop) {
    await invoke("hide_quick_capture");
    return;
  }
  window.close();
}

/** Drain the pending reminder 打开/tap target once after the main window
 * exists or receives the `reminder-open` event. */
export async function takePendingReminderOpen(): Promise<ReminderOpenTarget | null> {
  if (!service.desktop) return null;
  return invoke<ReminderOpenTarget | null>("take_pending_reminder_open");
}

/** Drain the tray "检查更新" request, which is stored before the main window
 * exists so a fresh window and an already-open window both trigger one check. */
export async function takePendingUpdateCheck(): Promise<boolean> {
  if (!service.desktop) return false;
  return invoke<boolean>("take_pending_update_check");
}
