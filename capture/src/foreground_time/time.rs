use super::*;

pub(super) fn date_of(epoch_secs: i64) -> String {
    Local
        .timestamp_opt(epoch_secs, 0)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Split a sealed session at local date/hour boundaries. `add_at` attributes
/// a whole segment to one local date and hour, so passing the session start
/// for an interval that crosses midnight would put every second on the old day.
/// Local hour boundaries are resolved with DST-safe result selection; ambiguous
/// times use the earlier instant and skipped times use the offset before the
/// gap. Returns `(segment_start_epoch, seconds)` pairs.
pub(super) fn local_hour_boundary(t: &chrono::DateTime<Local>) -> Option<i64> {
    let naive = if t.hour() == 23 {
        (t.date_naive() + chrono::Duration::days(1)).and_hms_opt(0, 0, 0)?
    } else {
        t.date_naive().and_hms_opt(t.hour() as u32 + 1, 0, 0)?
    };
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(at) => Some(at.timestamp()),
        chrono::LocalResult::Ambiguous(earlier, _) => Some(earlier.timestamp()),
        chrono::LocalResult::None => {
            // Spring-forward: `naive` is skipped. The pre-gap offset maps it
            // to the real instant where the previous local hour ends.
            t.offset()
                .from_local_datetime(&naive)
                .single()
                .map(|at| at.timestamp())
        }
    }
}

pub(super) fn split_session_segments(started: i64, sealed: i64) -> Vec<(i64, i64)> {
    if sealed <= started {
        return Vec::new();
    }
    let mut segments = Vec::new();
    let mut cursor = started;
    while cursor < sealed {
        let boundary = Local
            .timestamp_opt(cursor, 0)
            .single()
            .and_then(|t| local_hour_boundary(&t))
            .filter(|boundary| *boundary > cursor && *boundary <= sealed)
            .unwrap_or(sealed);
        let end = boundary;
        segments.push((cursor, end - cursor));
        cursor = end;
    }
    segments
}

pub fn now_secs() -> i64 {
    chrono::Local::now().timestamp()
}

/// Keyboard/mouse idle seconds via GetLastInputInfo. Returns a large value on
/// failure so a broken query never inflates usage.
#[cfg(windows)]
pub fn idle_seconds() -> i64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut li: LASTINPUTINFO = std::mem::zeroed();
        li.cbSize = std::mem::size_of::<LASTINPUTINFO>() as u32;
        if GetLastInputInfo(&mut li) == 0 {
            return i64::MAX / 4;
        }
        let now = GetTickCount();
        now.wrapping_sub(li.dwTime) as i64 / 1000
    }
}

#[cfg(not(windows))]
pub fn idle_seconds() -> i64 {
    0
}
