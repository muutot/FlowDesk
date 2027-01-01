import { useEffect, useRef, useState } from "react";
import * as service from "./service";

export type UpdateBusy =
  "checking" | "downloading" | "installing" | "saving" | null;

/** Local calendar date `YYYY-MM-DD`, matching the backend daily check gate. */
export function localUpdateDateKey(now = new Date()): string {
  const year = now.getFullYear();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

export function shouldAutoCheckAfterEnable(
  status: service.UpdateStatus,
  today: string,
): boolean {
  return status.lastCheckedDate !== today;
}

export function useUpdateSettings(): {
  status: service.UpdateStatus;
  ready: boolean;
  busy: UpdateBusy;
  error: string;
  check: () => void;
  download: () => void;
  install: () => void;
  setAutoCheck: (enabled: boolean) => void;
} {
  const [status, setStatus] = useState<service.UpdateStatus>({
    ...service.DEFAULT_UPDATE_STATUS,
  });
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState<UpdateBusy>(null);
  const [error, setError] = useState("");
  const busyRef = useRef(false);

  useEffect(() => {
    if (!service.desktop) {
      setReady(true);
      return;
    }
    let cancelled = false;
    service
      .getUpdateStatus()
      .then((next) => {
        if (!cancelled) {
          setStatus(next);
          setReady(true);
        }
      })
      .catch((cause) => {
        if (!cancelled) {
          setError(String(cause));
          setReady(true);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const run = (
    kind: Exclude<UpdateBusy, null | "saving">,
    action: () => Promise<service.UpdateStatus>,
    refreshOnError = false,
  ) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(kind);
    setError("");
    void (async () => {
      try {
        const next = await action();
        setStatus(next);
        setReady(true);
      } catch (cause) {
        setError(String(cause));
        if (refreshOnError) {
          try {
            setStatus(await service.getUpdateStatus());
          } catch {
            // Keep the original failure visible.
          }
        }
      } finally {
        busyRef.current = false;
        setBusy(null);
      }
    })();
  };

  const check = () => run("checking", service.checkForUpdate);
  const download = () => run("downloading", service.downloadUpdate);
  const install = () => run("installing", service.installUpdate, true);
  const setAutoCheck = (enabled: boolean) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy("saving");
    setError("");
    void (async () => {
      try {
        const saved = await service.setUpdateAutoCheck(enabled);
        setStatus(saved);
        setReady(true);
        if (
          enabled &&
          shouldAutoCheckAfterEnable(saved, localUpdateDateKey())
        ) {
          setBusy("checking");
          try {
            setStatus(await service.checkForUpdate());
          } catch (cause) {
            setError(String(cause));
          }
        }
      } catch (cause) {
        setError(String(cause));
      } finally {
        busyRef.current = false;
        setBusy(null);
      }
    })();
  };

  return { status, ready, busy, error, check, download, install, setAutoCheck };
}
