import React from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";
import "./floating-panel.css";
import "./network.css";
import "./timeline.css";
import { isTauri } from "@tauri-apps/api/core";

// Set transparent host styling before the first WebView paint.
if (location.hash === "#panel") {
  document.documentElement.classList.add("panel-window");
  document.documentElement.dataset.panelRuntime = isTauri()
    ? "tauri"
    : "browser";
}
createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
