import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as service from "./service";

type Act = (fn: () => Promise<unknown>, success?: string) => Promise<void>;

const DEFAULT_TRAY_SETTINGS: service.TraySettings = {
  single_click_overview: true,
  double_click_main: false,
};

function sameBreakSettings(
  a: service.BreakReminderSettings,
  b: service.BreakReminderSettings,
): boolean {
  return (
    a.enabled === b.enabled &&
    a.workMinutes === b.workMinutes &&
    a.breakMinutes === b.breakMinutes &&
    a.idleResetSeconds === b.idleResetSeconds &&
    a.suppressDuringTaskSession === b.suppressDuringTaskSession
  );
}

export function useDesktopSettings(act: Act): {
  autostart: boolean;
  setAutostart: (v: boolean) => void;
  autostartReady: boolean;
  traySettings: service.TraySettings;
  traySettingsReady: boolean;
  commitTraySettings: (next: service.TraySettings, success?: string) => void;
  reminders: service.ReminderSettings;
  setReminders: (v: service.ReminderSettings) => void;
  remindersReady: boolean;
  commitReminders: (next: service.ReminderSettings, success?: string) => void;
  panelRemember: boolean;
  setPanelRemember: (v: boolean) => void;
  panelHasSaved: boolean;
  setPanelHasSaved: (v: boolean) => void;
  panelReady: boolean;
  quickCapture: service.QuickCaptureStatus;
  quickCaptureReady: boolean;
  commitQuickCapture: (
    next: { enabled: boolean; shortcut: string },
    success?: string,
  ) => void;
  breakReminder: service.BreakReminderSettings;
  setBreakReminder: (v: service.BreakReminderSettings) => void;
  breakReminderStatus: service.BreakReminderStatus;
  breakReminderReady: boolean;
  commitBreakReminder: (
    next: service.BreakReminderSettings,
    success?: string,
  ) => void;
  startBreakRest: () => void;
  endBreakRest: () => void;
  snoozeBreakReminder: (minutes: number) => void;
  skipBreakReminder: () => void;
} {
  const [autostart, setAutostart] = useState(false);
  const [autostartReady, setAutostartReady] = useState(false);
  const [traySettings, setTraySettings] = useState<service.TraySettings>(
    DEFAULT_TRAY_SETTINGS,
  );
  const savedTraySettingsRef = useRef<service.TraySettings>(
    DEFAULT_TRAY_SETTINGS,
  );
  const [traySettingsReady, setTraySettingsReady] = useState(false);
  const [reminders, setReminders] = useState<service.ReminderSettings>({
    enabled: false,
    lead_minutes: 15,
  });
  const savedRemindersRef = useRef<service.ReminderSettings>({
    enabled: false,
    lead_minutes: 15,
  });
  const [remindersReady, setRemindersReady] = useState(false);
  const [panelRemember, setPanelRemember] = useState(true);
  const [panelHasSaved, setPanelHasSaved] = useState(false);
  const [panelReady, setPanelReady] = useState(false);
  const [quickCapture, setQuickCapture] = useState<service.QuickCaptureStatus>({
    ...service.DEFAULT_QUICK_CAPTURE_SETTINGS,
    registered: false,
    error: null,
  });
  const [quickCaptureReady, setQuickCaptureReady] = useState(false);
  const [breakReminder, setBreakReminder] =
    useState<service.BreakReminderSettings>({
      ...service.DEFAULT_BREAK_REMINDER_SETTINGS,
    });
  const savedBreakReminderRef = useRef<service.BreakReminderSettings>({
    ...service.DEFAULT_BREAK_REMINDER_SETTINGS,
  });
  const [breakReminderStatus, setBreakReminderStatus] =
    useState<service.BreakReminderStatus>(() =>
      service.defaultBreakReminderStatus(),
    );
  const [breakReminderReady, setBreakReminderReady] = useState(false);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getAutostart()
      .then((enabled) => {
        if (!cancelled) {
          setAutostart(enabled);
          setAutostartReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setAutostartReady(true);
      });
    service
      .getReminderSettings()
      .then((settings) => {
        if (!cancelled) {
          savedRemindersRef.current = settings;
          setReminders(settings);
          setRemindersReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setRemindersReady(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getPanelPlacement()
      .then((p) => {
        if (!cancelled) {
          setPanelRemember(p.remember);
          setPanelHasSaved(p.hasSaved);
          setPanelReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setPanelReady(true);
      });
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getTraySettings()
      .then((settings) => {
        if (!cancelled) {
          savedTraySettingsRef.current = settings;
          setTraySettings(settings);
          setTraySettingsReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setTraySettingsReady(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getQuickCaptureStatus()
      .then((status) => {
        if (!cancelled) {
          setQuickCapture(status);
          setQuickCaptureReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setQuickCaptureReady(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let cancelled = false;
    service
      .getBreakReminderSettings()
      .then((settings) => {
        if (cancelled) return null;
        savedBreakReminderRef.current = settings;
        setBreakReminder(settings);
        setBreakReminderReady(true);
        return service.getBreakReminderStatus();
      })
      .then((status) => {
        if (!cancelled && status) {
          setBreakReminderStatus(status);
          setBreakReminderReady(true);
        }
      })
      .catch(() => {
        if (!cancelled) setBreakReminderReady(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let disposed = false;
    let off: (() => void) | undefined;
    void listen<service.BreakReminderStatus>(
      service.BREAK_REMINDER_STATUS_EVENT,
      ({ payload }) => {
        if (!disposed) {
          setBreakReminderStatus(payload);
          setBreakReminderReady(true);
        }
      },
    )
      .then((unlisten) => {
        if (disposed) unlisten();
        else off = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      off?.();
    };
  }, []);
  useEffect(() => {
    if (!service.desktop) return;
    let disposed = false;
    let off: (() => void) | undefined;
    void listen<service.QuickCaptureStatus>(
      service.QUICK_CAPTURE_STATUS_EVENT,
      ({ payload }) => {
        if (!disposed) setQuickCapture(payload);
      },
    )
      .then((unlisten) => {
        if (disposed) unlisten();
        else off = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      off?.();
    };
  }, []);
  const commitQuickCapture = (
    next: { enabled: boolean; shortcut: string },
    success?: string,
  ) => {
    void act(async () => {
      const updated = await service.setQuickCaptureSettings(
        next.enabled,
        next.shortcut,
      );
      setQuickCapture(updated);
      setQuickCaptureReady(true);
    }, success);
  };
  const commitTraySettings = (next: service.TraySettings, success?: string) => {
    const saved = savedTraySettingsRef.current;
    if (
      saved.single_click_overview === next.single_click_overview &&
      saved.double_click_main === next.double_click_main
    )
      return;
    void act(async () => {
      const updated = await service.setTraySettings(
        next.single_click_overview,
        next.double_click_main,
      );
      savedTraySettingsRef.current = updated;
      setTraySettings(updated);
    }, success);
  };
  const commitReminders = (
    next: service.ReminderSettings,
    success?: string,
  ) => {
    const saved = savedRemindersRef.current;
    if (
      saved.enabled === next.enabled &&
      saved.lead_minutes === next.lead_minutes
    )
      return;
    void act(async () => {
      const updated = await service.setReminderSettings(
        next.enabled,
        next.lead_minutes,
      );
      savedRemindersRef.current = updated;
      setReminders(updated);
    }, success);
  };
  const commitBreakReminder = (
    next: service.BreakReminderSettings,
    success?: string,
  ) => {
    if (sameBreakSettings(savedBreakReminderRef.current, next)) return;
    void act(async () => {
      const updated = await service.setBreakReminderSettings(next);
      savedBreakReminderRef.current = updated;
      setBreakReminder(updated);
      const status = await service.getBreakReminderStatus();
      setBreakReminderStatus(status);
      setBreakReminderReady(true);
    }, success);
  };
  const startBreakRest = () => {
    void act(async () => {
      const status = await service.startBreakRest();
      setBreakReminderStatus(status);
      setBreakReminderReady(true);
    }, "已开始休息");
  };
  const endBreakRest = () => {
    void act(async () => {
      const status = await service.endBreakRest();
      setBreakReminderStatus(status);
    }, "已结束休息");
  };
  const snoozeBreakReminder = (minutes: number) => {
    void act(async () => {
      const status = await service.snoozeBreakReminder(minutes);
      setBreakReminderStatus(status);
    }, `已稍后 ${minutes} 分钟`);
  };
  const skipBreakReminder = () => {
    void act(async () => {
      const status = await service.skipBreakReminder();
      setBreakReminderStatus(status);
    }, "已跳过本次休息提醒");
  };
  return {
    autostart,
    setAutostart,
    autostartReady,
    traySettings,
    traySettingsReady,
    commitTraySettings,
    reminders,
    setReminders,
    remindersReady,
    commitReminders,
    panelRemember,
    setPanelRemember,
    panelHasSaved,
    setPanelHasSaved,
    panelReady,
    quickCapture,
    quickCaptureReady,
    commitQuickCapture,
    breakReminder,
    setBreakReminder,
    breakReminderStatus,
    breakReminderReady,
    commitBreakReminder,
    startBreakRest,
    endBreakRest,
    snoozeBreakReminder,
    skipBreakReminder,
  };
}
