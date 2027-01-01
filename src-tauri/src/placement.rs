use serde_json::Value;

/// Physical-pixel rectangle shared by monitor bounds and window placement.
/// Tauri reports monitor, position and size values in physical pixels, so
/// keeping geometry in this type avoids converting through logical pixels with
/// a guessed scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PhysicalRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl PhysicalRect {
    pub(crate) fn from_position_size(
        position: tauri::PhysicalPosition<i32>,
        size: tauri::PhysicalSize<u32>,
    ) -> Self {
        Self {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        }
    }

    fn from_monitor(monitor: &tauri::Monitor) -> Self {
        Self::from_position_size(*monitor.position(), *monitor.size())
    }

    pub(crate) fn position(self) -> tauri::PhysicalPosition<i32> {
        tauri::PhysicalPosition::new(self.x, self.y)
    }

    pub(crate) fn size(self) -> tauri::PhysicalSize<u32> {
        tauri::PhysicalSize::new(self.width, self.height)
    }
}

/// Last known ordinary (non-minimized, non-maximized) main-window rectangle
/// plus whether the window was maximized when hidden. Keeping them separate
/// stops a maximized window from overwriting the normal rectangle with its
/// full-screen size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MainPlacementData {
    normal: Option<PhysicalRect>,
    maximized: bool,
}

impl MainPlacementData {
    /// Last known ordinary main-window rectangle, if one was recorded.
    pub(crate) fn normal_rect(&self) -> Option<PhysicalRect> {
        self.normal
    }
}

#[derive(Default)]
pub(crate) struct MainPlacement(pub(crate) std::sync::Mutex<MainPlacementData>);

/// Persisted placement of the floating overview panel. Stored as JSON beside
/// the other portable data (db/ next to the executable) so it survives restart
/// and follows the portable layout. `remember` defaults to true; users can
/// switch it off to make every open dock to the main window's right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PanelPlacement {
    pub(crate) remember: bool,
    pub(crate) x: Option<i32>,
    pub(crate) y: Option<i32>,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
}
impl Default for PanelPlacement {
    fn default() -> Self {
        Self {
            remember: true,
            x: None,
            y: None,
            width: None,
            height: None,
        }
    }
}
impl PanelPlacement {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "remember": self.remember,
            "x": self.x,
            "y": self.y,
            "width": self.width,
            "height": self.height,
        })
    }
    fn from_value(v: &Value) -> Self {
        Self {
            remember: v.get("remember").and_then(Value::as_bool).unwrap_or(true),
            x: v.get("x").and_then(Value::as_i64).map(|n| n as i32),
            y: v.get("y").and_then(Value::as_i64).map(|n| n as i32),
            width: v.get("width").and_then(Value::as_u64).map(|n| n as u32),
            height: v.get("height").and_then(Value::as_u64).map(|n| n as u32),
        }
    }
    pub(crate) fn saved_rect(&self) -> Option<PhysicalRect> {
        Some(PhysicalRect {
            x: self.x?,
            y: self.y?,
            width: self.width?,
            height: self.height?,
        })
    }
}
pub(crate) struct PanelPlacementState {
    file: std::path::PathBuf,
    value: std::sync::Mutex<PanelPlacement>,
}
impl PanelPlacementState {
    pub(crate) fn load(file: std::path::PathBuf) -> Self {
        let value = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .map(|v| PanelPlacement::from_value(&v))
            .unwrap_or_default();
        Self {
            file,
            value: std::sync::Mutex::new(value),
        }
    }
    pub(crate) fn get(&self) -> PanelPlacement {
        self.value.lock().unwrap().clone()
    }
    /// Re-read `panel-placement.json` after an archive restore replaced the
    /// file while the app was running.
    pub(crate) fn reload_from_file(&self) -> Result<(), String> {
        let value = match std::fs::read_to_string(&self.file) {
            Ok(text) => {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|error| format!("悬浮窗位置格式无效：{error}"))?;
                PanelPlacement::from_value(&value)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                PanelPlacement::default()
            }
            Err(error) => return Err(format!("读取悬浮窗位置失败：{error}")),
        };
        *self.value.lock().unwrap() = value;
        Ok(())
    }
    /// Read-modify-write under one lock. The new value is persisted with a
    /// temp file + rename before it replaces the in-memory value, so a
    /// concurrent reset/disable can never be overwritten by a stale snapshot
    /// and a failed write leaves both memory and the old file untouched.
    pub(crate) fn update<F, R>(&self, update: F) -> Result<R, String>
    where
        F: FnOnce(&mut PanelPlacement) -> R,
    {
        let mut guard = self.value.lock().unwrap();
        let mut next = guard.clone();
        let output = update(&mut next);
        if next != *guard {
            self.persist(&next)?;
            *guard = next;
        }
        Ok(output)
    }
    fn persist(&self, value: &PanelPlacement) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&value.to_value()).map_err(|e| e.to_string())?;
        let mut tmp = self.file.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        std::fs::write(&tmp, text).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
        std::fs::rename(&tmp, &self.file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
        Ok(())
    }
}

/// Quick-capture popup design size in logical pixels. The window is
/// transparent around the card, so expanded detail fields fit without
/// resizing while the visible card stays compact.
pub(crate) const CAPTURE_WIDTH: f64 = 520.0;
pub(crate) const CAPTURE_HEIGHT: f64 = 560.0;
/// Keep the quick-capture popup this far inside the chosen monitor, in logical px.
const CAPTURE_EDGE_MARGIN: f64 = 12.0;

pub(crate) const PANEL_WIDTH: f64 = 440.0;
pub(crate) const PANEL_HEIGHT: f64 = 620.0;
pub(crate) const PANEL_MIN_WIDTH: f64 = 400.0;
pub(crate) const PANEL_MIN_HEIGHT: f64 = 560.0;
/// Margin kept between a docked panel and the monitor edges, in logical px.
const PANEL_DOCK_MARGIN: f64 = 16.0;
/// Gap between the main window's right edge and a docked panel, in logical px.
const PANEL_DOCK_GAP: f64 = 20.0;
/// Top offset of a docked panel from the main window's top edge, in logical px.
const PANEL_DOCK_TOP: f64 = 72.0;

pub(crate) fn monitor_rects(window: &tauri::WebviewWindow) -> Vec<PhysicalRect> {
    window
        .available_monitors()
        .map(|monitors| monitors.iter().map(PhysicalRect::from_monitor).collect())
        .unwrap_or_default()
}

fn nearest_monitor(rect: PhysicalRect, monitors: &[PhysicalRect]) -> Option<PhysicalRect> {
    let center_x = rect.x as i64 * 2 + rect.width as i64;
    let center_y = rect.y as i64 * 2 + rect.height as i64;
    monitors
        .iter()
        .copied()
        .min_by_key(|monitor| {
            let monitor_x = monitor.x as i64 * 2 + monitor.width as i64;
            let monitor_y = monitor.y as i64 * 2 + monitor.height as i64;
            let dx = monitor_x - center_x;
            let dy = monitor_y - center_y;
            dx * dx + dy * dy
        })
}

fn valid_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Windows reports minimized windows' restore position at (-32000,-32000);
/// values at or below this threshold are never valid monitor coordinates.
const OFFSCREEN_SENTINEL_LIMIT: i32 = -30_000;

fn is_offscreen_sentinel(rect: PhysicalRect) -> bool {
    rect.x <= OFFSCREEN_SENTINEL_LIMIT || rect.y <= OFFSCREEN_SENTINEL_LIMIT
}

/// Monitor containing the cursor point, or the nearest one when the cursor sits
/// in a gap or has off-monitor coordinates.
fn monitor_at_point(x: f64, y: f64, monitors: &[PhysicalRect]) -> Option<PhysicalRect> {
    if !x.is_finite() || !y.is_finite() || monitors.is_empty() {
        return None;
    }
    let px = x.floor() as i64;
    let py = y.floor() as i64;
    if let Some(monitor) = monitors.iter().copied().find(|monitor| {
        px >= monitor.x as i64
            && py >= monitor.y as i64
            && px < monitor.x as i64 + monitor.width as i64
            && py < monitor.y as i64 + monitor.height as i64
    }) {
        return Some(monitor);
    }
    nearest_monitor(
        PhysicalRect {
            x: px.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            y: py.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            width: 1,
            height: 1,
        },
        monitors,
    )
}

/// Plan the quick-capture popup rectangle in physical pixels. The popup opens
/// near the cursor (centred on it) on the monitor under the cursor, falling
/// back to the primary/first monitor when no cursor is available, and is
/// clamped entirely inside that monitor.
pub(crate) fn plan_capture_rect(
    cursor: Option<(f64, f64)>,
    primary_monitor: Option<PhysicalRect>,
    monitors: &[PhysicalRect],
    scale: f64,
) -> Option<PhysicalRect> {
    let cursor = cursor.filter(|(x, y)| x.is_finite() && y.is_finite());
    let monitor = cursor
        .and_then(|(x, y)| monitor_at_point(x, y, monitors))
        .or(primary_monitor)
        .or_else(|| monitors.first().copied())?;
    let scale = valid_scale(scale);
    let width = ((CAPTURE_WIDTH * scale).round().max(1.0) as u32).min(monitor.width.max(1));
    let height = ((CAPTURE_HEIGHT * scale).round().max(1.0) as u32).min(monitor.height.max(1));
    let margin = (CAPTURE_EDGE_MARGIN * scale).round() as i32;
    let (raw_x, raw_y) = match cursor {
        Some((x, y)) => (
            x.floor() as i64 - width as i64 / 2,
            y.floor() as i64 - height as i64 / 2,
        ),
        None => (
            monitor.x as i64 + (monitor.width as i64 - width as i64) / 2,
            monitor.y as i64 + (monitor.height as i64 - height as i64) / 2,
        ),
    };
    let min_x = monitor.x.saturating_add(margin);
    let max_x = monitor
        .x
        .saturating_add(monitor.width.saturating_sub(width) as i32)
        .saturating_sub(margin);
    let min_y = monitor.y.saturating_add(margin);
    let max_y = monitor
        .y
        .saturating_add(monitor.height.saturating_sub(height) as i32)
        .saturating_sub(margin);
    let clamp = |value: i64, min: i32, max: i32, fallback: i32| -> i32 {
        if min <= max {
            value.clamp(min as i64, max as i64) as i32
        } else {
            fallback
        }
    };
    Some(PhysicalRect {
        x: clamp(raw_x, min_x, max_x, monitor.x),
        y: clamp(raw_y, min_y, max_y, monitor.y),
        width,
        height,
    })
}

/// Plan the first open of the overview panel when no remembered panel rect is
/// used. A minimized main window reports (-32000,-32000), so its live rect is
/// skipped in favour of the last known normal rect; with neither, dock beside
/// the monitor under the cursor (falling back to the primary/only monitor)
/// instead of leaving the panel at an off-screen sentinel's top-left.
pub(crate) fn plan_panel_dock(
    live_main: Option<PhysicalRect>,
    main_minimized: bool,
    saved_normal_main: Option<PhysicalRect>,
    cursor: Option<(f64, f64)>,
    primary_monitor: Option<PhysicalRect>,
    monitors: &[PhysicalRect],
    scale: f64,
) -> Option<PhysicalRect> {
    let usable_live = live_main.filter(|rect| {
        !main_minimized
            && rect.width > 0
            && rect.height > 0
            && !is_offscreen_sentinel(*rect)
    });
    let anchor = if let Some(live) = usable_live {
        live
    } else if let Some(normal) = saved_normal_main.filter(|rect| {
        rect.width > 0 && rect.height > 0 && !is_offscreen_sentinel(*rect)
    }) {
        normal
    } else if let Some(monitor) =
        cursor.and_then(|(x, y)| monitor_at_point(x, y, monitors))
    {
        monitor
    } else if let Some(primary) = primary_monitor.or_else(|| monitors.first().copied()) {
        primary
    } else {
        return None;
    };
    dock_panel_rect(anchor, monitors, scale)
}

/// Clamp a remembered panel rectangle (physical pixels) onto its nearest
/// connected monitor. The saved width/height are kept in physical pixels but
/// bounded to the panel's logical minimum size and the monitor size.
pub(crate) fn clamp_panel_rect(
    rect: PhysicalRect,
    monitors: &[PhysicalRect],
    scale: f64,
) -> Option<PhysicalRect> {
    let monitor = nearest_monitor(rect, monitors)?;
    let scale = valid_scale(scale);
    let min_width = (PANEL_MIN_WIDTH * scale).round().max(1.0) as u32;
    let min_height = (PANEL_MIN_HEIGHT * scale).round().max(1.0) as u32;
    let width = rect.width.max(min_width).min(monitor.width.max(1));
    let height = rect.height.max(min_height).min(monitor.height.max(1));
    let max_x = monitor
        .x
        .saturating_add(monitor.width.saturating_sub(width) as i32);
    let max_y = monitor
        .y
        .saturating_add(monitor.height.saturating_sub(height) as i32);
    Some(PhysicalRect {
        x: rect.x.clamp(monitor.x, max_x),
        y: rect.y.clamp(monitor.y, max_y),
        width,
        height,
    })
}

/// Place a not-yet-positioned panel beside the main window's right edge on
/// the monitor holding the main window. All coordinates are physical pixels;
/// `scale` converts the logical design constants to physical pixels.
pub(crate) fn dock_panel_rect(
    main: PhysicalRect,
    monitors: &[PhysicalRect],
    scale: f64,
) -> Option<PhysicalRect> {
    let monitor = nearest_monitor(main, monitors)?;
    let scale = valid_scale(scale);
    let width = ((PANEL_WIDTH * scale).round().max(1.0) as u32).min(monitor.width.max(1));
    let height = ((PANEL_HEIGHT * scale).round().max(1.0) as u32).min(monitor.height.max(1));
    let margin = (PANEL_DOCK_MARGIN * scale).round() as i32;
    let gap = (PANEL_DOCK_GAP * scale).round() as i32;
    let top = (PANEL_DOCK_TOP * scale).round() as i32;
    let raw_x = main
        .x
        .saturating_add(main.width as i32)
        .saturating_sub(width as i32)
        .saturating_sub(gap);
    let raw_y = main.y.saturating_add(top);
    let min_x = monitor.x.saturating_add(margin);
    let max_x = monitor
        .x
        .saturating_add(monitor.width.saturating_sub(width) as i32)
        .saturating_sub(margin);
    let min_y = monitor.y.saturating_add(margin);
    let max_y = monitor
        .y
        .saturating_add(monitor.height.saturating_sub(height) as i32)
        .saturating_sub(margin);
    let x = if min_x <= max_x {
        raw_x.clamp(min_x, max_x)
    } else {
        monitor.x
    };
    let y = if min_y <= max_y {
        raw_y.clamp(min_y, max_y)
    } else {
        monitor.y
    };
    Some(PhysicalRect {
        x,
        y,
        width,
        height,
    })
}

/// Fold one hide/destroy observation into the persisted main-window placement.
/// A minimized window's off-screen restore position and a maximized window's
/// full-screen rectangle must never overwrite the normal restore rectangle.
pub(crate) fn record_main_placement(
    current: MainPlacementData,
    normal_rect: Option<PhysicalRect>,
    minimized: bool,
    maximized: bool,
) -> MainPlacementData {
    if minimized {
        return current;
    }
    MainPlacementData {
        normal: if maximized {
            current.normal
        } else {
            normal_rect.or(current.normal)
        },
        maximized,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MainRestorePlan {
    pub(crate) rect: Option<PhysicalRect>,
    pub(crate) maximize: bool,
}

/// Logical minimum size configured for the main window (tauri.conf.json).
const MAIN_MIN_WIDTH: f64 = 900.0;
const MAIN_MIN_HEIGHT: f64 = 680.0;

/// Decide what to apply when recreating the main window. The saved normal
/// rectangle (if any) is clamped into one chosen connected monitor: its size
/// respects the logical minimum when the monitor is large enough and never
/// exceeds the monitor, then its position is clamped so the whole window fits
/// inside that monitor. A maximized window is only maximized afterwards so
/// un-maximizing returns to the normal rectangle instead of the maximized size.
pub(crate) fn plan_main_restore(
    saved: MainPlacementData,
    monitors: &[PhysicalRect],
    scale: f64,
) -> MainRestorePlan {
    let rect = saved.normal.map(|rect| {
        let Some(monitor) = nearest_monitor(rect, monitors) else {
            return rect;
        };
        let scale = valid_scale(scale);
        let min_width = (MAIN_MIN_WIDTH * scale).round().max(1.0) as u32;
        let min_height = (MAIN_MIN_HEIGHT * scale).round().max(1.0) as u32;
        let width = rect.width.max(min_width).min(monitor.width.max(1));
        let height = rect.height.max(min_height).min(monitor.height.max(1));
        let max_x = monitor
            .x
            .saturating_add(monitor.width.saturating_sub(width) as i32);
        let max_y = monitor
            .y
            .saturating_add(monitor.height.saturating_sub(height) as i32);
        PhysicalRect {
            x: rect.x.clamp(monitor.x, max_x),
            y: rect.y.clamp(monitor.y, max_y),
            width,
            height,
        }
    });
    MainRestorePlan {
        rect,
        maximize: saved.maximized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_value_round_trips_all_fields() {
        let original = PanelPlacement {
            remember: true,
            x: Some(123),
            y: Some(-40),
            width: Some(480),
            height: Some(640),
        };
        let value = original.to_value();
        let restored = PanelPlacement::from_value(&value);
        assert!(restored.remember);
        assert_eq!(restored.x, Some(123));
        assert_eq!(restored.y, Some(-40));
        assert_eq!(restored.width, Some(480));
        assert_eq!(restored.height, Some(640));
    }

    #[test]
    fn missing_and_bad_fields_fall_back_to_defaults() {
        let value = serde_json::json!({ "remember": true, "x": "bad" });
        let restored = PanelPlacement::from_value(&value);
        assert!(restored.remember);
        assert_eq!(restored.x, None);
        assert_eq!(restored.y, None);
        assert_eq!(restored.width, None);
        assert_eq!(restored.height, None);
    }

    #[test]
    fn missing_preference_file_enables_remember_by_default() {
        let restored = PanelPlacement::from_value(&serde_json::json!({}));
        assert!(restored.remember);
        assert!(PanelPlacement::default().remember);
    }

    #[test]
    fn explicit_remember_false_is_kept() {
        let restored = PanelPlacement::from_value(&serde_json::json!({ "remember": false }));
        assert!(!restored.remember);
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysicalRect {
        PhysicalRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn remembered_panel_on_hidpi_stays_physical_when_main_is_absent() {
        let monitors = [rect(0, 0, 2880, 1800)];
        let saved = PanelPlacement {
            remember: true,
            x: Some(660),
            y: Some(120),
            width: Some(660),
            height: Some(930),
        };
        let clamped = clamp_panel_rect(saved.saved_rect().unwrap(), &monitors, 1.5).unwrap();
        assert_eq!(clamped, rect(660, 120, 660, 930));
    }

    #[test]
    fn remembered_panel_is_clamped_onto_negative_origin_secondary_monitor() {
        let monitors = [rect(0, 0, 1920, 1080), rect(-1920, 0, 1920, 1080)];
        let saved = rect(-2100, 1000, 800, 800);
        let clamped = clamp_panel_rect(saved, &monitors, 1.0).unwrap();
        assert_eq!(clamped, rect(-1920, 280, 800, 800));
        assert!(clamped.x >= -1920 && clamped.x < 0);
        assert!(clamped.y >= 0 && clamped.y + clamped.height as i32 <= 1080);
    }

    #[test]
    fn remembered_panel_from_disconnected_monitor_moves_to_remaining_monitor() {
        let monitors = [rect(0, 0, 1920, 1080)];
        let saved = rect(3000, 200, 600, 700);
        let clamped = clamp_panel_rect(saved, &monitors, 1.0).unwrap();
        assert_eq!(clamped, rect(1320, 200, 600, 700));
    }

    #[test]
    fn remembered_panel_enforces_logical_minimum_and_monitor_bounds() {
        let monitors = [rect(0, 0, 1920, 1080)];
        let tiny = clamp_panel_rect(rect(10, 10, 100, 100), &monitors, 1.0).unwrap();
        assert_eq!(tiny, rect(10, 10, 400, 560));
        let huge = clamp_panel_rect(rect(-500, -500, 5000, 5000), &monitors, 1.0).unwrap();
        assert_eq!(huge, rect(0, 0, 1920, 1080));
    }

    #[test]
    fn dock_targets_negative_origin_monitor_in_physical_pixels() {
        let monitors = [rect(0, 0, 1920, 1080), rect(-1920, 0, 1920, 1080)];
        let main = rect(-1600, 100, 1200, 800);
        let docked = dock_panel_rect(main, &monitors, 1.5).unwrap();
        assert_eq!(docked, rect(-1090, 126, 660, 930));
        assert!(docked.x < 0);
        assert!(docked.x >= -1920);
        assert!(docked.x + docked.width as i32 <= 0);
        assert!(docked.y >= 0 && docked.y + docked.height as i32 <= 1080);
    }

    #[test]
    fn maximized_hide_keeps_previous_normal_rect_and_maximize_flag() {
        let normal = rect(100, 100, 1440, 960);
        let current = MainPlacementData {
            normal: Some(normal),
            maximized: false,
        };
        let maximized =
            record_main_placement(current, Some(rect(0, 0, 1920, 1040)), false, true);
        assert_eq!(
            maximized,
            MainPlacementData {
                normal: Some(normal),
                maximized: true,
            }
        );
        let plan = plan_main_restore(maximized, &[rect(0, 0, 1920, 1080)], 1.0);
        assert_eq!(
            plan,
            MainRestorePlan {
                rect: Some(normal),
                maximize: true,
            }
        );
    }

    #[test]
    fn maximized_without_normal_rect_only_restores_maximized() {
        let saved = record_main_placement(MainPlacementData::default(), None, false, true);
        assert_eq!(
            saved,
            MainPlacementData {
                normal: None,
                maximized: true,
            }
        );
        let plan = plan_main_restore(saved, &[rect(0, 0, 1920, 1080)], 1.0);
        assert_eq!(
            plan,
            MainRestorePlan {
                rect: None,
                maximize: true,
            }
        );
    }

    #[test]
    fn minimized_hide_keeps_placement_and_normal_hide_updates_it() {
        let normal = rect(100, 100, 1440, 960);
        let current = MainPlacementData {
            normal: Some(normal),
            maximized: true,
        };
        let minimized = record_main_placement(current, None, true, false);
        assert_eq!(minimized, current);

        let next = rect(200, 150, 1200, 800);
        let updated = record_main_placement(current, Some(next), false, false);
        assert_eq!(
            updated,
            MainPlacementData {
                normal: Some(next),
                maximized: false,
            }
        );
    }

    #[test]
    fn restore_plan_clamps_normal_rect_fully_into_connected_monitor() {
        let saved = MainPlacementData {
            normal: Some(rect(3000, 200, 1440, 960)),
            maximized: false,
        };
        let plan = plan_main_restore(saved, &[rect(0, 0, 1920, 1080)], 1.0);
        assert_eq!(plan.rect, Some(rect(480, 120, 1440, 960)));
        assert!(!plan.maximize);
    }

    #[test]
    fn restore_plan_clamps_oversized_rect_to_monitor_size() {
        let saved = MainPlacementData {
            normal: Some(rect(100, 100, 2000, 1200)),
            maximized: false,
        };
        let plan = plan_main_restore(saved, &[rect(0, 0, 1366, 768)], 1.0);
        assert_eq!(plan.rect, Some(rect(0, 0, 1366, 768)));
    }

    #[test]
    fn restore_plan_applies_logical_minimum_only_when_it_fits() {
        let tiny = MainPlacementData {
            normal: Some(rect(100, 100, 500, 400)),
            maximized: false,
        };
        assert_eq!(
            plan_main_restore(tiny, &[rect(0, 0, 1280, 720)], 1.0).rect,
            Some(rect(100, 40, 900, 680))
        );
        assert_eq!(
            plan_main_restore(tiny, &[rect(0, 0, 2560, 1440)], 2.0).rect,
            Some(rect(100, 80, 1800, 1360))
        );
        assert_eq!(
            plan_main_restore(tiny, &[rect(0, 0, 800, 600)], 1.0).rect,
            Some(rect(0, 0, 800, 600))
        );
    }

    #[test]
    fn restore_plan_clamps_rect_onto_negative_origin_secondary_monitor() {
        let monitors = [rect(0, 0, 1920, 1080), rect(-1920, 0, 1920, 1080)];
        let saved = MainPlacementData {
            normal: Some(rect(-2500, 200, 1440, 960)),
            maximized: false,
        };
        let plan = plan_main_restore(saved, &monitors, 1.0);
        assert_eq!(plan.rect, Some(rect(-1920, 120, 1440, 960)));
        let restored = plan.rect.unwrap();
        assert!(restored.x >= -1920 && restored.x + restored.width as i32 <= 0);
        assert!(restored.y >= 0 && restored.y + restored.height as i32 <= 1080);
    }

    #[test]
    fn maximized_restore_keeps_maximize_after_clamping_normal_rect() {
        let saved = MainPlacementData {
            normal: Some(rect(3000, 200, 1440, 960)),
            maximized: true,
        };
        let plan = plan_main_restore(saved, &[rect(0, 0, 1920, 1080)], 1.0);
        assert_eq!(
            plan,
            MainRestorePlan {
                rect: Some(rect(480, 120, 1440, 960)),
                maximize: true,
            }
        );
    }

    #[test]
    fn concurrent_disable_and_worker_coordinate_update_keep_remember_false() {
        let root = std::env::temp_dir().join(format!(
            "flowdesk-panel-concurrent-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("panel-placement.json");
        let state = std::sync::Arc::new(PanelPlacementState::load(file.clone()));
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));

        let disable_state = state.clone();
        let disable_barrier = barrier.clone();
        let disable = std::thread::spawn(move || {
            disable_barrier.wait();
            disable_state
                .update(|placement| {
                    placement.remember = false;
                    placement.x = None;
                    placement.y = None;
                    placement.width = None;
                    placement.height = None;
                })
                .unwrap();
        });
        let worker_state = state.clone();
        let worker_barrier = barrier;
        let worker = std::thread::spawn(move || {
            worker_barrier.wait();
            worker_state
                .update(|placement| {
                    if placement.remember {
                        placement.x = Some(42);
                        placement.y = Some(24);
                        placement.width = Some(440);
                        placement.height = Some(620);
                    }
                })
                .unwrap();
        });
        disable.join().unwrap();
        worker.join().unwrap();

        let final_value = state.get();
        assert!(!final_value.remember);
        assert_eq!(final_value.saved_rect(), None);
        let text = std::fs::read_to_string(&file).unwrap();
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["remember"], Value::Bool(false));
        assert!(json["x"].is_null() && json["width"].is_null());
        assert!(!root.join("panel-placement.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_panel_updates_leave_memory_and_file_untouched_without_temp_files() {
        let root = std::env::temp_dir().join(format!(
            "flowdesk-panel-failure-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("panel-placement.json");
        let tmp = root.join("panel-placement.json.tmp");
        let state = PanelPlacementState::load(file.clone());
        state
            .update(|placement| {
                placement.x = Some(10);
                placement.y = Some(20);
                placement.width = Some(440);
                placement.height = Some(620);
            })
            .unwrap();
        let previous = state.get();
        let before = std::fs::read_to_string(&file).unwrap();

        // Rename failure: the target path is a non-empty directory that
        // replacement cannot overwrite.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("keep"), b"x").unwrap();
        let result = state.update(|placement| {
            placement.remember = false;
            placement.x = None;
        });
        assert!(result.is_err());
        assert_eq!(state.get(), previous);
        assert!(!tmp.exists(), "failed rename must clean up its temp file");
        assert!(file.join("keep").exists());

        // Write failure: the temp path is a directory, so the old file stays.
        std::fs::remove_dir_all(&file).unwrap();
        std::fs::write(&file, &before).unwrap();
        std::fs::create_dir(&tmp).unwrap();
        let result = state.update(|placement| {
            placement.x = Some(99);
            placement.width = Some(500);
        });
        assert!(result.is_err());
        assert_eq!(state.get(), previous);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(!tmp.is_file(), "no temp file may remain after a failed write");
        let _ = std::fs::remove_dir_all(&root);
    }
    #[test]
    fn minimized_panel_dock_prefers_saved_normal_main_rect() {
        let monitors = [rect(0, 0, 1920, 1080)];
        let normal = rect(100, 100, 1200, 800);
        let docked = plan_panel_dock(
            Some(rect(-32000, -32000, 160, 28)),
            true,
            Some(normal),
            Some((1800.0, 500.0)),
            Some(monitors[0]),
            &monitors,
            1.0,
        )
        .unwrap();
        assert_eq!(docked, dock_panel_rect(normal, &monitors, 1.0).unwrap());
        assert_eq!(docked, rect(840, 172, 440, 620));
    }

    #[test]
    fn minimized_panel_dock_without_normal_rect_uses_cursor_then_primary_monitor() {
        let monitors = [rect(0, 0, 1920, 1080), rect(1920, 0, 1920, 1080)];
        let offscreen = Some(rect(-32000, -32000, 160, 28));
        let on_second = plan_panel_dock(
            offscreen,
            true,
            None,
            Some((2400.0, 400.0)),
            Some(monitors[0]),
            &monitors,
            1.0,
        )
        .unwrap();
        assert_eq!(on_second, rect(3380, 72, 440, 620));
        assert!(on_second.x >= 1920);

        let on_primary = plan_panel_dock(
            offscreen,
            true,
            None,
            None,
            Some(monitors[0]),
            &monitors,
            1.0,
        )
        .unwrap();
        assert_eq!(on_primary, rect(1460, 72, 440, 620));
    }

    #[test]
    fn non_minimized_panel_dock_uses_live_main_rect() {
        let monitors = [rect(0, 0, 1920, 1080)];
        let live = rect(200, 150, 1000, 700);
        let docked = plan_panel_dock(
            Some(live),
            false,
            Some(rect(0, 0, 500, 500)),
            Some((1800.0, 900.0)),
            Some(monitors[0]),
            &monitors,
            1.0,
        )
        .unwrap();
        assert_eq!(docked, dock_panel_rect(live, &monitors, 1.0).unwrap());
        assert_eq!(docked, rect(740, 222, 440, 620));
    }

    #[test]
    fn capture_rect_centers_on_primary_without_cursor() {
        let monitor = rect(0, 0, 1920, 1080);
        let plan = plan_capture_rect(None, Some(monitor), &[monitor], 1.0).unwrap();
        assert_eq!(plan, rect(700, 260, 520, 560));
    }

    #[test]
    fn capture_rect_opens_near_cursor_on_its_own_monitor() {
        let monitors = [rect(0, 0, 1920, 1080), rect(1920, 0, 1920, 1080)];
        let plan = plan_capture_rect(Some((2500.0, 400.0)), Some(monitors[0]), &monitors, 1.0).unwrap();
        assert_eq!(plan, rect(2240, 120, 520, 560));
        assert!(plan.x >= 1920);
        // Near the bottom-right corner the popup clamps inside the monitor.
        let clamped = plan_capture_rect(Some((1900.0, 1070.0)), Some(monitors[0]), &monitors, 1.0).unwrap();
        assert_eq!(clamped, rect(1388, 508, 520, 560));
        assert!(clamped.x + clamped.width as i32 <= 1920 - 12);
        assert!(clamped.y + clamped.height as i32 <= 1080 - 12);
        // Negative-origin secondary monitor stays in physical coordinates.
        let negative = [rect(0, 0, 1920, 1080), rect(-1920, 0, 1920, 1080)];
        let plan = plan_capture_rect(Some((-960.0, 540.0)), Some(negative[0]), &negative, 1.0).unwrap();
        assert_eq!(plan, rect(-1220, 260, 520, 560));
    }

    #[test]
    fn capture_rect_scales_for_hidpi_and_fits_tiny_monitors() {
        let hidpi = rect(0, 0, 2880, 1800);
        let plan = plan_capture_rect(None, Some(hidpi), &[hidpi], 1.5).unwrap();
        assert_eq!(plan, rect(1050, 480, 780, 840));
        let tiny = rect(0, 0, 400, 300);
        let plan = plan_capture_rect(Some((390.0, 290.0)), Some(tiny), &[tiny], 1.0).unwrap();
        assert_eq!(plan, rect(0, 0, 400, 300));
    }

    #[test]
    fn offscreen_main_anchor_never_docks_on_leftmost_monitor_top_left() {
        let monitors = [rect(-1920, 0, 1920, 1080), rect(0, 0, 1920, 1080)];
        let docked = plan_panel_dock(
            Some(rect(-32000, -32000, 160, 28)),
            false,
            None,
            None,
            Some(monitors[1]),
            &monitors,
            1.0,
        )
        .unwrap();
        assert_eq!(docked, rect(1460, 72, 440, 620));
        assert!(docked.x >= 0);
        assert_ne!(docked, rect(-1920, 0, 440, 620));
    }

}
