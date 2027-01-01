import React from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";
import "./floating-panel.css";
import "./network.css";
import "./timeline.css";
import "./reports.css";
import "./quickCapture.css";
import "./breakReminder.css";
import "./update.css";
import "./onboarding.css";
import QuickCapturePage from "./QuickCapturePage";
import { isTauri } from "@tauri-apps/api/core";

// Set transparent host styling before the first WebView paint.
const captureMode = location.hash === "#capture";
if (location.hash === "#panel") {
  document.documentElement.classList.add("panel-window");
  document.documentElement.dataset.panelRuntime = isTauri()
    ? "tauri"
    : "browser";
}
if (captureMode) {
  document.documentElement.classList.add("capture-window");
  document.documentElement.dataset.captureRuntime = isTauri()
    ? "tauri"
    : "browser";
}
createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    {captureMode ? <QuickCapturePage /> : <App />}
  </React.StrictMode>,
);
