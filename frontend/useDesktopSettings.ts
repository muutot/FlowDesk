import { useEffect, useRef, useState } from "react";
import * as service from "./service";

type Act = (fn: () => Promise<unknown>, success?: string) => Promise<void>;

export function useDesktopSettings(act: Act): {
  autostart: boolean;
  setAutostart: (v: boolean) => void;
  autostartReady: boolean;
  reminders: service.ReminderSettings;
  setReminders: (v: service.ReminderSettings) => void;
  remindersReady: boolean;
  commitReminders: (
    next: service.ReminderSettings,
    success?: string,
  ) => void;
  panelRemember: boolean;
  setPanelRemember: (v: boolean) => void;
  panelHasSaved: boolean;
  setPanelHasSaved: (v: boolean) => void;
  panelReady: boolean;
} {
  const [autostart, setAutostart] = useState(false);
  const [autostartReady, setAutostartReady] = useState(false);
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
  return {
    autostart,
    setAutostart,
    autostartReady,
    reminders,
    setReminders,
    remindersReady,
    commitReminders,
    panelRemember,
    setPanelRemember,
    panelHasSaved,
    setPanelHasSaved,
    panelReady,
  };
}
