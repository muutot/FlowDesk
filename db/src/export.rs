use super::*;

/// Error returned by export backends when the caller cancelled the export.
pub(crate) const EXPORT_CANCELLED: &str = "export cancelled";

pub(crate) fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = std::fmt::Write::write_fmt(&mut *out, format_args!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(crate) fn update_export_progress(
    progress: &ExportProgress,
    current: u64,
    total: u64,
    last_pct: &mut i32,
) -> i32 {
    let pct = if total > 0 {
        (current
            .checked_mul(100)
            .and_then(|v| v.checked_div(total))
            .unwrap_or(0)) as i32
    } else {
        0
    };
    if pct != *last_pct {
        progress.current.store(current, Ordering::Relaxed);
        progress.notify(current, total, false);
        *last_pct = pct;
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        let cancel_after = progress.cancel_after.load(Ordering::Relaxed);
        if cancel_after > 0 && current >= cancel_after {
            progress.cancel();
        }
    }
    pct
}

pub struct ExportProgress {
    pub total: AtomicU64,
    pub current: AtomicU64,
    pub done: AtomicBool,
    /// Event-driven progress sink. When present, progress changes are pushed
    /// directly to subscribers instead of being polled by a timer. The mutex
    /// orders a terminal cancellation write against any in-flight progress
    /// update so a late update cannot overwrite the done sentinel.
    sink: Mutex<Option<watch::Sender<Option<(u64, u64, bool)>>>>,
    cancelled: AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    cancel_after: AtomicU64,
}

impl ExportProgress {
    pub fn new() -> Self {
        Self::with_sink(None)
    }

    /// Attach a watch sender so every progress change is pushed to SSE clients.
    pub fn with_sink(sink: Option<watch::Sender<Option<(u64, u64, bool)>>>) -> Self {
        Self {
            total: AtomicU64::new(0),
            current: AtomicU64::new(0),
            done: AtomicBool::new(false),
            sink: Mutex::new(sink),
            cancelled: AtomicBool::new(false),
            #[cfg(any(test, feature = "test-support"))]
            cancel_after: AtomicU64::new(0),
        }
    }

    pub(super) fn notify(&self, current: u64, total: u64, done: bool) {
        let sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        if self.cancelled.load(Ordering::Relaxed) {
            return;
        }
        if let Some(tx) = sink.as_ref() {
            let _ = tx.send(Some((current, total, done)));
        }
    }

    /// Ask an in-flight export to stop at the next row/document boundary.
    /// Backends check [`Self::is_cancelled`] in their loops and return an
    /// error promptly so the caller can release the database lock.
    pub fn cancel(&self) {
        let sink = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        self.cancelled.store(true, Ordering::Relaxed);
        self.done.store(true, Ordering::Relaxed);
        if let Some(tx) = sink.as_ref() {
            let _ = tx.send(Some((0, 0, true)));
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cancel_after_progress_for_test(&self, current: u64) {
        self.cancel_after.store(current, Ordering::Relaxed);
    }

    /// Publish the initial total; the export loop pushes subsequent updates.
    pub fn set_total(&self, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.notify(0, total, false);
    }

    /// Push an absolute progress value (used by backends that iterate docs).
    pub fn update_current(&self, current: u64) {
        self.current.store(current, Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        self.notify(current, total, false);
    }

    /// Mark the export finished and push the completion sentinel.
    pub fn finish(&self) {
        self.done.store(true, Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        self.notify(total, total, true);
    }
}
