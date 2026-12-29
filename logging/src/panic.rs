use super::*;

/// Default size cap for `db/crash.log`; the oldest records are trimmed first.
pub const CRASH_LOG_MAX_BYTES: u64 = 256 * 1024;

pub(super) static PANIC_LOG_LOCK: Mutex<()> = Mutex::new(());

pub(super) fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(text) = payload.downcast_ref::<&str>() {
        text
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.as_str()
    } else {
        "<non-string panic payload>"
    }
}

pub(super) fn format_panic_record_at(
    timestamp: &str,
    thread: &str,
    location: Option<&str>,
    payload: &str,
    backtrace: Option<&str>,
) -> String {
    let mut record = format!(
        "[{timestamp}] thread '{thread}' panicked at {}:\n{payload}\n",
        location.unwrap_or("<unknown>")
    );
    if let Some(backtrace) = backtrace.map(str::trim_end).filter(|text| !text.is_empty()) {
        record.push_str("Backtrace:\n");
        record.push_str(backtrace);
        record.push('\n');
    }
    record.push('\n');
    record
}

/// Format one panic record with a local wall-clock timestamp and the optional
/// backtrace captured by the hook. Kept pure so the layout is unit-testable.
pub fn format_panic_record(
    thread: &str,
    location: Option<&str>,
    payload: &str,
    backtrace: Option<&str>,
) -> String {
    let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string();
    format_panic_record_at(&timestamp, thread, location, payload, backtrace)
}

/// Append one crash record, trimming the oldest bytes so the file never grows
/// past `max_bytes`. Trimming starts at the next record boundary when one is
/// available so the newest complete entries survive.
pub(super) fn append_crash_record(path: &Path, record: &str, max_bytes: u64) -> io::Result<()> {
    let max_bytes = max_bytes.max(1) as usize;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        file.write_all(record.as_bytes())?;
    }
    let length = fs::metadata(path)?.len() as usize;
    if length <= max_bytes {
        return Ok(());
    }
    let bytes = fs::read(path)?;
    let mut start = bytes.len().saturating_sub(max_bytes);
    if start > 0 {
        let at_boundary = start >= 2 && &bytes[start - 2..start] == &b"\n\n"[..];
        if !at_boundary {
            if let Some(offset) = bytes[start..]
                .windows(2)
                .position(|window| window == &b"\n\n"[..])
            {
                start += offset + 2;
            }
        }
        if start >= bytes.len() {
            start = bytes.len().saturating_sub(max_bytes);
        }
    }
    fs::write(path, &bytes[start..])
}

/// Install a panic hook that appends timestamped records to `path` and then
/// chains to the previous hook. The file is capped at `max_bytes`.
pub fn install_panic_logger(path: &Path, max_bytes: u64) {
    let path = path.to_path_buf();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        let location = info.location().map(|location| location.to_string());
        let payload = panic_payload_text(info.payload());
        let backtrace = std::backtrace::Backtrace::capture();
        let backtrace = (backtrace.status() == std::backtrace::BacktraceStatus::Captured)
            .then(|| backtrace.to_string());
        let record = format_panic_record(
            thread_name,
            location.as_deref(),
            payload,
            backtrace.as_deref(),
        );
        {
            let _guard = PANIC_LOG_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ = append_crash_record(&path, &record, max_bytes);
        }
        default_hook(info);
    }));
}
