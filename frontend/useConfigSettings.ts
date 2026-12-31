import { useEffect, useMemo, useState } from "react";
import * as service from "./service";
import {
  defaultAppConfig,
  toDraft,
  validateDraft,
  type ConfigDraft,
  type ConfigErrors,
} from "./config";

export interface ConfigSettingsState {
  ready: boolean;
  /** Path of the persisted `config.json` (empty in browser preview). */
  path: string;
  draft: ConfigDraft | null;
  /** Loaded/saved snapshot, used to tell pre-existing optional objects from
   * ones created during this edit. */
  baseline: ConfigDraft | null;
  errors: ConfigErrors;
  errorCount: number;
  dirty: boolean;
  saving: boolean;
  loadError: string;
  saveError: string;
  notice: string;
  browserPreview: boolean;
  patch: (patch: Partial<ConfigDraft>) => void;
  discard: () => void;
  save: () => void;
}

/**
 * `config.json` editor state. Kept at App level so unsaved edits survive
 * switching between Preferences tabs. The hook never loads in the floating
 * panel (its caller passes `enabled = false`) and never calls Tauri in browser
 * preview, where the default config is shown read-only.
 */
export function useConfigSettings(enabled: boolean): ConfigSettingsState {
  const [draft, setDraft] = useState<ConfigDraft | null>(null);
  const [baseline, setBaseline] = useState<ConfigDraft | null>(null);
  const [path, setPath] = useState("");
  const [ready, setReady] = useState(false);
  const [saving, setSaving] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [saveError, setSaveError] = useState("");
  const [notice, setNotice] = useState("");
  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    if (!service.desktop) {
      const defaults = toDraft(defaultAppConfig());
      setDraft(defaults);
      setBaseline(defaults);
      setReady(true);
      return;
    }
    service
      .getConfig()
      .then((snapshot) => {
        if (cancelled) return;
        if (!snapshot) {
          setLoadError("无法读取 config.json");
          setReady(true);
          return;
        }
        const next = toDraft(snapshot.config);
        setPath(snapshot.path);
        setDraft(next);
        setBaseline(next);
        setReady(true);
      })
      .catch((e) => {
        if (!cancelled) {
          setLoadError(String(e));
          setReady(true);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [enabled]);
  const validation = useMemo(
    () => (draft ? validateDraft(draft) : null),
    [draft],
  );
  const errors: ConfigErrors = validation?.errors ?? {};
  const errorCount = Object.keys(errors).length;
  const dirty =
    draft !== null &&
    baseline !== null &&
    JSON.stringify(draft) !== JSON.stringify(baseline);
  const patch = (next: Partial<ConfigDraft>) => {
    setDraft((current) => (current ? { ...current, ...next } : current));
    setSaveError("");
    setNotice("");
  };
  const discard = () => {
    if (!baseline) return;
    setDraft(baseline);
    setSaveError("");
    setNotice("");
  };
  const save = () => {
    if (!draft || !dirty || errorCount > 0 || saving || !service.desktop)
      return;
    const config = validation?.config;
    if (!config) return;
    setSaving(true);
    setSaveError("");
    setNotice("");
    service
      .saveConfig(config)
      .then((saved) => {
        const next = toDraft(saved);
        setDraft(next);
        setBaseline(next);
        setNotice("已保存到 config.json，重启 FlowDesk 后生效。");
      })
      .catch((e) => setSaveError(String(e)))
      .finally(() => setSaving(false));
  };
  return {
    ready,
    path,
    draft,
    baseline,
    errors,
    errorCount,
    dirty,
    saving,
    loadError,
    saveError,
    notice,
    browserPreview: !service.desktop,
    patch,
    discard,
    save,
  };
}
