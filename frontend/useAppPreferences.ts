import { useEffect, useState } from "react";
import {
  blurOptics,
  frostedOptics,
  readBlurStrength,
  readFrostedStrength,
} from "./appearance";

function stored(key: string): string | null {
  return (
    localStorage.getItem("flowdesk-" + key) ??
    localStorage.getItem("keymouse-" + key)
  );
}

export function useAppPreferences(): {
  theme: string;
  setTheme: (v: string) => void;
  glass: number;
  setGlass: (v: number) => void;
  still: boolean;
  setStill: (v: boolean) => void;
  keyAnimation: boolean;
  setKeyAnimation: (v: boolean) => void;
  blur: number;
  setBlur: (v: number) => void;
  frosted: number;
  setFrosted: (v: number) => void;
} {
  const [theme, setTheme] = useState(() => stored("theme-v3") ?? "dark");
  const [glass, setGlass] = useState(() => {
    const raw = stored("glass");
    if (raw === null) return 70;
    const saved = Number(raw);
    return Number.isFinite(saved) ? Math.min(90, Math.max(0, saved)) : 70;
  });
  const [still, setStill] = useState(() => stored("still") === "true");
  const [keyAnimation, setKeyAnimation] = useState(
    () => stored("key-animation") !== "false",
  );
  const [blur, setBlur] = useState(() => readBlurStrength(localStorage));
  const [frosted, setFrosted] = useState(() =>
    readFrostedStrength(localStorage),
  );
  useEffect(() => {
    localStorage.setItem("flowdesk-key-animation", String(keyAnimation));
  }, [keyAnimation]);
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key === "flowdesk-key-animation")
        setKeyAnimation(event.newValue !== "false");
      if (event.key === "flowdesk-still") setStill(event.newValue === "true");
      // Appearance preferences: another window (main ↔ floating panel)
      // wrote a new value. Re-parse through the same readers used on mount
      // so migration and clamping stay consistent. `event.newValue === null`
      // means the other window cleared the key; fall back to defaults.
      if (event.key === "flowdesk-theme-v3") setTheme(event.newValue ?? "dark");
      if (event.key === "flowdesk-glass") {
        const saved = event.newValue === null ? null : Number(event.newValue);
        setGlass(
          saved !== null && Number.isFinite(saved)
            ? Math.min(90, Math.max(0, saved))
            : 70,
        );
      }
      if (event.key === "flowdesk-blur-strength")
        setBlur(
          readBlurStrength(
            event.newValue === null
              ? localStorage
              : { getItem: () => event.newValue },
          ),
        );
      if (event.key === "flowdesk-frosted-strength")
        setFrosted(
          readFrostedStrength(
            event.newValue === null
              ? localStorage
              : { getItem: () => event.newValue },
          ),
        );
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);
  useEffect(() => {
    const root = document.documentElement;
    const strength = 1 - glass / 100;
    const transparency = Math.min(1, Math.max(0, glass / 100));
    const dark = theme === "dark";
    root.dataset.theme = theme;
    const fill = dark ? 0.025 + strength * 0.18 : 0.1 + strength * 0.38;
    const soft = dark ? 0.009 + strength * 0.075 : 0.035 + strength * 0.18;
    const edge = dark ? 0.1 + strength * 0.18 : 0.34 + strength * 0.38;
    const optics = { ...blurOptics(blur), ...frostedOptics(frosted) };
    const saturation = dark ? 118 + transparency * 22 : 124 + transparency * 28;
    // Panels and cards need a floor: at low glass strength the raw fill drops
    // under ~8% white and the page backdrop shows through them.
    const surface = dark
      ? Math.max(0.075, fill + 0.03)
      : Math.max(0.3, fill + 0.06);
    root.style.setProperty("--glass-surface", surface.toFixed(3));
    root.style.setProperty("--glass-surface-soft", (surface * 0.68).toFixed(3));
    root.style.setProperty("--glass-fill", fill.toFixed(3));
    root.style.setProperty("--glass-fill-mid", (fill * 0.72).toFixed(3));
    root.style.setProperty("--glass-fill-soft", soft.toFixed(3));
    root.style.setProperty("--glass-fill-active", (fill * 1.35).toFixed(3));
    root.style.setProperty("--glass-fill-icon", (fill * 1.1).toFixed(3));
    root.style.setProperty("--glass-edge-alpha", edge.toFixed(3));
    root.style.setProperty("--glass-edge-soft", (edge * 0.72).toFixed(3));
    root.style.setProperty("--glass-blur", optics.blur);
    root.style.setProperty("--glass-blur-soft", optics.blurSoft);
    root.style.setProperty("--glass-blur-heavy", optics.blurHeavy);
    root.style.setProperty("--glass-sat", saturation.toFixed(0) + "%");
    root.style.setProperty("--glass-noise", optics.noise);
    root.style.setProperty("--glass-grain-image", optics.grainImage);
    root.classList.toggle("still", still);
    root.classList.toggle("no-blur", blur === 0);
    root.classList.toggle("no-frost", frosted === 0);
    localStorage.setItem("flowdesk-theme-v3", theme);
    localStorage.setItem("flowdesk-glass", String(glass));
    localStorage.setItem("flowdesk-still", String(still));
    localStorage.setItem("flowdesk-blur-strength", String(blur));
    localStorage.setItem("flowdesk-frosted-strength", String(frosted));
    // Retain the legacy flag for compatibility with older versions.
    localStorage.setItem("flowdesk-frosted", String(blur > 0 || frosted > 0));
  }, [theme, glass, still, blur, frosted]);
  return {
    theme,
    setTheme,
    glass,
    setGlass,
    still,
    setStill,
    keyAnimation,
    setKeyAnimation,
    blur,
    setBlur,
    frosted,
    setFrosted,
  };
}
