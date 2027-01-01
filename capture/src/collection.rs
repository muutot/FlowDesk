//! Unified collection gate shared by input, foreground and network sampling.
//!
//! Manual pause, lock/session auto-pause and internal operation pauses (import,
//! stop) are stored as independent sources so an unlock can never override a
//! manual pause, and finishing an import cannot resume a session that locked
//! while the import was running. The app ignore list is part of the same gate
//! so every input/foreground consumer checks one authoritative policy.
//! Network traffic has no per-app attribution and therefore never consults the
//! ignore list (only the global pause flags).

use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::RwLock;
use serde::Serialize;

/// Keep UI/API abuse from creating an unbounded matcher on the input hot path.
pub const MAX_IGNORED_APPS: usize = 128;
/// Process basenames are short; cap pasted paths/names to a sane length.
pub const MAX_IGNORED_APP_BYTES: usize = 160;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PauseFlags {
    pub manual: bool,
    pub session_locked: bool,
    pub session_disconnected: bool,
    pub operation: bool,
}

impl PauseFlags {
    pub fn session_paused(&self) -> bool {
        self.session_locked || self.session_disconnected
    }

    pub fn paused(&self) -> bool {
        self.manual || self.session_paused() || self.operation
    }

    /// User-facing pause source. `None` means either running or only an
    /// internal operation pause is active.
    pub fn reason(&self) -> Option<&'static str> {
        match (self.manual, self.session_paused()) {
            (true, true) => Some("both"),
            (true, false) => Some("manual"),
            (false, true) => Some("session"),
            (false, false) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    Locked,
    Unlocked,
    Disconnected,
    Reconnected,
}

impl SessionEvent {
    /// Apply a Windows session transition to the gate and return the new
    /// pause snapshot. Unlock/reconnect only clear the auto-pause source;
    /// a manual pause remains in effect.
    pub fn apply(self, gate: &CollectionGate) -> PauseFlags {
        gate.update(|flags| match self {
            Self::Locked => flags.session_locked = true,
            Self::Unlocked => flags.session_locked = false,
            Self::Disconnected => flags.session_disconnected = true,
            Self::Reconnected => flags.session_disconnected = false,
        })
    }
}

pub struct CollectionGate {
    flags: RwLock<PauseFlags>,
    paused: AtomicBool,
    ignored: RwLock<Vec<String>>,
    has_ignored: AtomicBool,
}

impl Default for CollectionGate {
    fn default() -> Self {
        Self::new()
    }
}

impl CollectionGate {
    pub fn new() -> Self {
        Self {
            flags: RwLock::new(PauseFlags::default()),
            paused: AtomicBool::new(false),
            ignored: RwLock::new(Vec::new()),
            has_ignored: AtomicBool::new(false),
        }
    }

    fn update(&self, mutate: impl FnOnce(&mut PauseFlags)) -> PauseFlags {
        let mut flags = self.flags.write();
        mutate(&mut flags);
        self.paused.store(flags.paused(), Ordering::Release);
        *flags
    }

    pub fn flags(&self) -> PauseFlags {
        *self.flags.read()
    }

    /// Single atomic check for the input hot path.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn set_manual_paused(&self, paused: bool) -> PauseFlags {
        self.update(|flags| flags.manual = paused)
    }

    pub fn set_operation_paused(&self, paused: bool) -> PauseFlags {
        self.update(|flags| flags.operation = paused)
    }

    pub fn apply_session_event(&self, event: SessionEvent) -> PauseFlags {
        event.apply(self)
    }

    /// Replace the normalized ignore list atomically. Callers persist and
    /// validate first; a failed save must never leave the matcher changed.
    pub fn set_ignored_apps(&self, apps: Vec<String>) {
        let has_ignored = !apps.is_empty();
        *self.ignored.write() = apps;
        self.has_ignored.store(has_ignored, Ordering::Release);
    }

    pub fn ignored_apps(&self) -> Vec<String> {
        self.ignored.read().clone()
    }

    /// Match the foreground process basename case-insensitively. An empty
    /// ignore list or unknown placeholder label never matches.
    pub fn is_app_ignored(&self, app: &str) -> bool {
        if app.is_empty() || !self.has_ignored.load(Ordering::Acquire) {
            return false;
        }
        let ignored = self.ignored.read();
        ignored.iter().any(|name| app_name_eq(name, app))
    }
}

fn app_name_eq(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

fn sort_apps(apps: &mut [String]) {
    apps.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
}

/// Normalize one manual entry or picker value to the foreground process
/// basename. Paths are reduced to their last component so pasting
/// `C:\Apps\Code.exe` ignores `Code.exe`, while wildcards and control
/// characters are rejected instead of silently never matching.
pub fn normalize_ignored_app(raw: &str) -> Result<String, String> {
    let trimmed = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim();
    if trimmed.is_empty() {
        return Err("应用名称不能为空".into());
    }
    let basename = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    if basename.is_empty() || basename == "." || basename == ".." {
        return Err("应用名称无效".into());
    }
    if basename.len() > MAX_IGNORED_APP_BYTES {
        return Err(format!(
            "应用名称过长（最多 {MAX_IGNORED_APP_BYTES} 字节）"
        ));
    }
    if basename.chars().any(char::is_control) {
        return Err("应用名称包含控制字符".into());
    }
    if basename
        .chars()
        .any(|c| matches!(c, '*' | '?' | '<' | '>' | '|' | '"' | ':'))
    {
        return Err("应用名称不支持通配符或路径字符，请填写进程名（如 Code.exe）".into());
    }
    if basename.eq_ignore_ascii_case("unknown") {
        return Err("无法忽略占位应用 unknown".into());
    }
    Ok(basename.to_string())
}

/// Strict validation used by the settings API. Empty entries are rejected,
/// duplicates are folded case-insensitively, and the result is sorted for a
/// stable on-disk/UI order.
pub fn normalize_ignored_apps(apps: &[String]) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::new();
    for raw in apps {
        let name = normalize_ignored_app(raw)?;
        if !names.iter().any(|existing| app_name_eq(existing, &name)) {
            names.push(name);
        }
    }
    if names.len() > MAX_IGNORED_APPS {
        return Err(format!("忽略列表最多 {MAX_IGNORED_APPS} 个应用"));
    }
    sort_apps(&mut names);
    Ok(names)
}

/// Lenient load-time sanitation: corrupt/legacy entries are dropped instead of
/// preventing the whole settings file (and startup) from loading.
pub fn sanitize_ignored_apps(apps: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for raw in apps {
        let Ok(name) = normalize_ignored_app(raw) else {
            continue;
        };
        if names.len() >= MAX_IGNORED_APPS {
            break;
        }
        if !names.iter().any(|existing| app_name_eq(existing, &name)) {
            names.push(name);
        }
    }
    sort_apps(&mut names);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_names_normalize_to_basenames_and_dedupe_case_insensitively() {
        let names = normalize_ignored_apps(&[
            "  C:\\Program Files\\Code\\Code.EXE  ".into(),
            "code.exe".into(),
            "\"/usr/bin/Chrome\"".into(),
            "微信".into(),
        ])
        .unwrap();
        assert_eq!(names, vec!["Chrome", "Code.EXE", "微信"]);
    }

    #[test]
    fn ignore_names_reject_empty_wildcards_and_placeholders() {
        for (input, needle) in [
            ("", "不能为空"),
            ("   ", "不能为空"),
            ("*.exe", "通配符"),
            ("app?.exe", "通配符"),
            ("foo:bar", "通配符"),
            ("C:\\Apps\\", "无效"),
            ("unknown", "unknown"),
            ("bad\nname.exe", "控制字符"),
        ] {
            let error = normalize_ignored_app(input).unwrap_err();
            assert!(error.contains(needle), "{input:?}: {error}");
        }
        assert!(normalize_ignored_app(&"x".repeat(161)).is_err());
        let many: Vec<String> = (0..=MAX_IGNORED_APPS)
            .map(|i| format!("app{i}.exe"))
            .collect();
        assert!(normalize_ignored_apps(&many).is_err());
    }

    #[test]
    fn lenient_sanitizer_drops_invalid_and_extra_entries() {
        let mut input = vec!["".to_string(), "*.exe".into(), "Code.exe".into()];
        input.extend((0..MAX_IGNORED_APPS).map(|i| format!("app{i}.exe")));
        let names = sanitize_ignored_apps(&input);
        assert_eq!(names.len(), MAX_IGNORED_APPS);
        assert!(names.iter().any(|name| name == "Code.exe"));
        assert!(!names.iter().any(|name| name.contains('*')));
    }

    #[test]
    fn gate_matches_ignored_apps_case_insensitively() {
        let gate = CollectionGate::new();
        assert!(!gate.is_app_ignored("Code.exe"));
        gate.set_ignored_apps(normalize_ignored_apps(&["Code.EXE".into()]).unwrap());
        assert!(gate.is_app_ignored("code.exe"));
        assert!(gate.is_app_ignored("Code.exe"));
        assert!(!gate.is_app_ignored("chrome.exe"));
        assert!(!gate.is_app_ignored(""));
        gate.set_ignored_apps(Vec::new());
        assert!(!gate.is_app_ignored("code.exe"));
        assert!(gate.ignored_apps().is_empty());
    }

    #[test]
    fn pause_sources_compose_and_unlock_never_clears_manual_pause() {
        let gate = CollectionGate::new();
        assert!(!gate.is_paused());
        assert_eq!(gate.flags().reason(), None);

        gate.set_manual_paused(true);
        assert!(gate.is_paused());
        assert_eq!(gate.flags().reason(), Some("manual"));

        gate.apply_session_event(SessionEvent::Locked);
        assert_eq!(gate.flags().reason(), Some("both"));
        gate.apply_session_event(SessionEvent::Unlocked);
        assert!(gate.is_paused(), "unlock must not override manual pause");
        assert_eq!(gate.flags().reason(), Some("manual"));

        gate.set_manual_paused(false);
        assert!(!gate.is_paused());
        gate.apply_session_event(SessionEvent::Disconnected);
        assert!(gate.is_paused());
        assert_eq!(gate.flags().reason(), Some("session"));
        gate.apply_session_event(SessionEvent::Reconnected);
        assert!(!gate.is_paused());

        gate.set_operation_paused(true);
        assert!(gate.is_paused());
        assert_eq!(gate.flags().reason(), None);
        gate.set_manual_paused(true);
        gate.set_operation_paused(false);
        assert!(gate.is_paused());
        assert_eq!(gate.flags().reason(), Some("manual"));
    }

    #[test]
    fn ignored_apps_do_not_change_global_pause_state() {
        let gate = CollectionGate::new();
        gate.set_ignored_apps(vec!["code.exe".into()]);
        assert!(!gate.is_paused());
        assert_eq!(gate.flags(), PauseFlags::default());
    }
}
