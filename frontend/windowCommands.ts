import { invoke } from "@tauri-apps/api/core";
import * as service from "./service";

export function openFloatingOverview(
  onError: (message: string) => void,
): void {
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
