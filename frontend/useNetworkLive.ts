import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { NetworkLive } from "./types";

const desktop = isTauri();

// Serialize subscription commands, including StrictMode cleanup/remount.
let commands = Promise.resolve();
function setEnabled(enabled: boolean) {
  commands = commands
    .then(() => invoke<void>("set_network_live", { enabled }))
    .catch(() => {});
}

/**
 * Subscribe to `network-live` snapshots while a visible UI wants live speeds.
 * The backend sampler stays at its 5 s tray cadence until a receiver exists;
 * hiding the window releases the receiver again so nothing keeps polling.
 */
export function useNetworkLive(enabled = true): NetworkLive | null {
  const [live, setLive] = useState<NetworkLive | null>(null);
  useEffect(() => {
    if (!desktop) return;
    if (!enabled) {
      setEnabled(false);
      return;
    }
    let disposed = false;
    let ready = false;
    let off: (() => void) | undefined;
    const sync = () => {
      if (!disposed && ready) setEnabled(!document.hidden);
    };
    void listen<NetworkLive>("network-live", ({ payload }) => {
      if (!disposed && !document.hidden) setLive(payload);
    })
      .then((unlisten) => {
        if (disposed) {
          unlisten();
          return;
        }
        off = unlisten;
        ready = true;
        sync();
      })
      .catch(() => {});
    document.addEventListener("visibilitychange", sync);
    window.addEventListener("focus", sync);
    return () => {
      disposed = true;
      off?.();
      if (ready) setEnabled(false);
      document.removeEventListener("visibilitychange", sync);
      window.removeEventListener("focus", sync);
    };
  }, [enabled]);
  return live;
}
