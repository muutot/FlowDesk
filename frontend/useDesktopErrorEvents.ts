import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import * as service from "./service";

export function useDesktopErrorEvents(
  setToast: (message: string) => void,
): void {
  // Desktop error toasts are a UI concern; the data-refresh wiring
  // (stats-changed / focus / visibility) lives in useDashboardData.
  useEffect(() => {
    if (!service.desktop) return;
    let disposed = false;
    const offs: (() => void)[] = [];
    const register = (
      promise: Promise<() => void>,
      onRegistered?: () => void,
    ) => {
      void promise.then((off) => {
        // A listen() promise can resolve after this effect has been cleaned
        // up (unmount or StrictMode's double invoke). Unsubscribe immediately
        // instead of leaking a listener that will never be removed.
        if (disposed) {
          off();
          return;
        }
        offs.push(off);
        onRegistered?.();
      });
    };
    register(
      listen<string>("desktop-error", (event) => {
        if (!disposed) setToast("窗口操作失败：" + event.payload);
      }),
    );
    register(
      listen<string>("save-error", (event) => {
        if (disposed) return;
        setToast("保存失败，未退出：" + event.payload);
        // Clear the pending copy so the post-registration drain below does not
        // show the same failure twice.
        void invoke("take_pending_save_error").catch(() => {});
      }),
      () => {
        // Tray mode recreates the main window asynchronously, so save-error may
        // have been emitted before this listener existed. Drain the stored
        // error now that the listener is ready.
        void invoke<string | null>("take_pending_save_error")
          .then((pending) => {
            if (!disposed && pending) {
              setToast("保存失败，未退出：" + pending);
            }
          })
          .catch(() => {});
      },
    );
    return () => {
      disposed = true;
      offs.forEach((off) => off());
    };
  }, []);
}
