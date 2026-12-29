use super::*;

pub(super) struct LocalTimer;

impl FormatTime for LocalTimer {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", Local::now().format("%Y-%m-%d %H:%M:%S%.3f"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rotation {
    Never,
    Minutely,
    Hourly,
    Daily,
}

pub(super) fn parse_rotation(s: &str) -> Rotation {
    match s.to_lowercase().as_str() {
        "hourly" => Rotation::Hourly,
        "never" => Rotation::Never,
        "minutely" => Rotation::Minutely,
        _ => Rotation::Daily,
    }
}

pub(super) fn date_suffix(rotation: Rotation) -> String {
    let now = Local::now();
    match rotation {
        Rotation::Never => String::new(),
        Rotation::Daily => format!(".{}", now.format("%Y-%m-%d")),
        Rotation::Hourly => format!(".{}", now.format("%Y-%m-%d-%H")),
        Rotation::Minutely => format!(".{}", now.format("%Y-%m-%d-%H-%M")),
    }
}

#[derive(Clone)]
pub(super) struct RollingFileWriter {
    pub(super) inner: std::sync::Arc<Mutex<RollingState>>,
}

pub(super) struct RollingState {
    pub(super) dir: PathBuf,
    pub(super) stem: String,
    pub(super) ext: String,
    pub(super) rotation: Rotation,
    pub(super) limits: LogLimits,
    pub(super) file: Option<CurrentLog>,
    pub(super) total_bytes: u64,
    pub(super) last_cleanup_date: Option<NaiveDate>,
    pub(super) cleanup_error_reported: bool,
    pub(super) write_error_reported: bool,
    pub(super) recent_errors: Vec<RecentError>,
}

pub(super) const ERROR_CACHE_ENTRIES: usize = 64;

pub(super) const ERROR_SIGNATURE_BYTES: usize = 4096;

pub(super) const ERROR_REPEAT_WINDOW: Duration = Duration::from_secs(60);

pub(super) struct RecentError {
    pub(super) target: String,
    pub(super) body: Vec<u8>,
    pub(super) last_forwarded: Instant,
    pub(super) last_seen: Instant,
    pub(super) suppressed: u64,
}

impl RecentError {
pub(super)     fn summary(&self) -> Vec<u8> {
        format!(
            "{} WARN flowdesk::log: 已合并 {} 条重复 ERROR 日志（target={}）：{}\n",
            Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
            self.suppressed,
            self.target,
            String::from_utf8_lossy(&self.body).trim_end(),
        )
        .into_bytes()
    }
}

/// One writer is obtained per tracing event. Collect format fragments here so
/// neither size rotation nor duplicate detection can split a formatted event.
pub(super) struct EventFileWriter {
    pub(super) writer: RollingFileWriter,
    pub(super) error_target: Option<String>,
    pub(super) buffer: Vec<u8>,
}

impl Write for EventFileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer
            .try_reserve(buf.len())
            .map_err(io::Error::other)?;
        self.buffer.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // The event may still be formatting. Explicit logger flushes below
        // drain completed events and duplicate summaries.
        Ok(())
    }
}

impl Drop for EventFileWriter {
    fn drop(&mut self) {
        let _ = self
            .writer
            .write_record(&self.buffer, self.error_target.as_deref());
    }
}

impl<'a> tracing_subscriber::fmt::writer::MakeWriter<'a> for RollingFileWriter {
    type Writer = EventFileWriter;

    fn make_writer(&'a self) -> Self::Writer {
        EventFileWriter {
            writer: self.clone(),
            error_target: None,
            buffer: Vec::new(),
        }
    }

    fn make_writer_for(&'a self, metadata: &tracing::Metadata<'_>) -> Self::Writer {
        EventFileWriter {
            writer: self.clone(),
            error_target: (metadata.level() == &tracing::Level::ERROR)
                .then(|| metadata.target().to_string()),
            buffer: Vec::new(),
        }
    }
}

pub(super) static LOGGER_WRITER: OnceLock<RollingFileWriter> = OnceLock::new();

/// Call on a graceful exit to preserve the final duplicate-error counts.
pub fn flush_logs() -> io::Result<()> {
    if let Some(writer) = LOGGER_WRITER.get() {
        writer.clone().flush()?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct LogLimits {
    pub(super) retention_days: u64,
    pub(super) file_bytes: u64,
    pub(super) total_bytes: u64,
}

impl LogLimits {
pub(super)     fn from_config(config: &LogConfig) -> Self {
        let total_bytes = config.max_total_bytes.max(1);
        Self {
            retention_days: config.retention_days.clamp(1, 36_500),
            file_bytes: config.max_file_bytes.max(1).min(total_bytes),
            total_bytes,
        }
    }
}

pub(super) struct CurrentLog {
    pub(super) suffix: String,
    pub(super) path: PathBuf,
    pub(super) file: fs::File,
    pub(super) bytes: u64,
}

pub(super) struct OwnedLog {
    pub(super) suffix: String,
    pub(super) part: u64,
    pub(super) date: Option<NaiveDate>,
    pub(super) path: PathBuf,
    pub(super) bytes: u64,
    pub(super) modified: std::time::SystemTime,
}

impl RollingFileWriter {
pub(super)     fn new(rotation: Rotation, dir: PathBuf, stem: String, ext: String, limits: LogLimits) -> Self {
        let mut state = RollingState {
            dir,
            stem,
            ext,
            rotation,
            limits,
            file: None,
            total_bytes: 0,
            last_cleanup_date: None,
            cleanup_error_reported: false,
            write_error_reported: false,
            recent_errors: Vec::new(),
        };
        // Maintenance is tied to startup and actual writes, never a timer.
        state.cleanup_and_report(Local::now().date_naive());
        Self {
            inner: std::sync::Arc::new(Mutex::new(state)),
        }
    }

pub(super)     fn write_record(&self, buf: &[u8], error_target: Option<&str>) -> io::Result<usize> {
        let mut state = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("日志锁不可用"))?;
        let suffix = date_suffix(state.rotation);
        let result = state.write_record(
            buf,
            error_target,
            &suffix,
            Local::now().date_naive(),
            Instant::now(),
        );
        match &result {
            Err(error) if !state.write_error_reported => {
                // Drop cannot return an I/O error to tracing. Report once until
                // a successful write, instead of recursively logging it.
                eprintln!("FlowDesk 日志写入失败：{error}");
                state.write_error_reported = true;
            }
            _ => {}
        }
        result
    }
}

impl RollingState {
pub(super)     fn filename(&self, suffix: &str, part: u64) -> String {
        if part == 0 {
            format!("{}{}.{}", self.stem, suffix, self.ext)
        } else {
            format!("{}{}.part-{:06}.{}", self.stem, suffix, part, self.ext)
        }
    }

    /// Accept only our base name, canonical rotation dates, and our part names.
    /// In particular, a same-prefix backup, directory or symlink is not owned.
pub(super)     fn parse_filename(&self, name: &str) -> Option<(String, u64, Option<NaiveDate>)> {
        let body = name
            .strip_prefix(&self.stem)?
            .strip_suffix(&format!(".{}", self.ext))?;
        let (suffix, part) = if let Some((suffix, digits)) = body.rsplit_once(".part-") {
            let part = digits.parse::<u64>().ok()?;
            if part == 0 || format!("{part:06}") != digits {
                return None;
            }
            (suffix, part)
        } else {
            (body, 0)
        };
        if suffix.is_empty() {
            return Some((String::new(), part, None));
        }
        let value = suffix.strip_prefix('.')?;
        if !value.is_ascii() || !matches!(value.len(), 10 | 13 | 16) {
            return None;
        }
        let date = NaiveDate::parse_from_str(&value[..10], "%Y-%m-%d").ok()?;
        if date.format("%Y-%m-%d").to_string() != value[..10] {
            return None;
        }
        if value.len() >= 13
            && (&value[10..11] != "-"
                || !value[11..13].bytes().all(|byte| byte.is_ascii_digit())
                || value[11..13].parse::<u8>().ok()? > 23)
        {
            return None;
        }
        if value.len() == 16
            && (&value[13..14] != "-"
                || !value[14..16].bytes().all(|byte| byte.is_ascii_digit())
                || value[14..16].parse::<u8>().ok()? > 59)
        {
            return None;
        }
        Some((suffix.to_string(), part, Some(date)))
    }

pub(super)     fn owned_files(&self) -> io::Result<Vec<OwnedLog>> {
        let mut logs = Vec::new();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(logs),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name();
            let Some((suffix, part, date)) =
                name.to_str().and_then(|name| self.parse_filename(name))
            else {
                continue;
            };
            let metadata = entry.metadata()?;
            logs.push(OwnedLog {
                suffix,
                part,
                date,
                path: entry.path(),
                bytes: metadata.len(),
                modified: metadata.modified()?,
            });
        }
        Ok(logs)
    }

pub(super)     fn cleanup(&mut self, today: NaiveDate) -> io::Result<()> {
        self.last_cleanup_date = Some(today);
        let cutoff = today - chrono::Duration::days(self.limits.retention_days as i64 - 1);
        let mut logs = self.owned_files()?;
        logs.sort_by_key(|log| (log.modified, log.part));
        // Keep the current file, or the newest file at startup. A single huge
        // event may exceed a budget; preserve it whole instead of truncating it.
        let protected = self
            .file
            .as_ref()
            .map(|current| current.path.clone())
            .or_else(|| logs.last().map(|log| log.path.clone()));
        let mut total = logs
            .iter()
            .fold(0_u64, |sum, log| sum.saturating_add(log.bytes));
        let mut first_error = None;
        for log in &logs {
            let date = log
                .date
                .unwrap_or_else(|| chrono::DateTime::<Local>::from(log.modified).date_naive());
            if self
                .file
                .as_ref()
                .is_some_and(|current| current.path == log.path)
            {
                continue;
            }
            if date < cutoff
                || (total > self.limits.total_bytes && protected.as_ref() != Some(&log.path))
            {
                match fs::remove_file(&log.path) {
                    Ok(()) => total = total.saturating_sub(log.bytes),
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
        }
        self.total_bytes = total;
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

pub(super)     fn cleanup_and_report(&mut self, today: NaiveDate) {
        match self.cleanup(today) {
            Ok(()) => self.cleanup_error_reported = false,
            Err(error) if !self.cleanup_error_reported => {
                eprintln!("FlowDesk 日志清理失败（保留现有文件）：{error}");
                self.cleanup_error_reported = true;
            }
            Err(_) => {}
        }
    }

pub(super)     fn open_for_suffix(&mut self, suffix: &str, incoming_bytes: u64) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let latest = self
            .owned_files()?
            .into_iter()
            .filter(|log| log.suffix == suffix)
            .max_by_key(|log| log.part);
        let part = match latest {
            Some(log)
                if log.bytes > 0
                    && log.bytes.saturating_add(incoming_bytes) > self.limits.file_bytes =>
            {
                log.part
                    .checked_add(1)
                    .ok_or_else(|| io::Error::other("日志分片编号过大"))?
            }
            Some(log) => log.part,
            None => 0,
        };
        let path = self.dir.join(self.filename(suffix, part));
        // Do not follow an unrelated link or treat a directory as a log file.
        let exists = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => true,
            Ok(_) => return Err(io::Error::other("日志路径不是普通文件")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        let file = fs::OpenOptions::new()
            .append(true)
            .create_new(!exists)
            .open(&path)?;
        let bytes = file.metadata()?.len();
        self.file = Some(CurrentLog {
            suffix: suffix.to_string(),
            path,
            file,
            bytes,
        });
        Ok(())
    }

pub(super)     fn write_event(&mut self, buf: &[u8], suffix: &str, today: NaiveDate) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let incoming = buf.len() as u64;
        let rotate = self.file.as_ref().is_none_or(|current| {
            current.suffix != suffix
                || (current.bytes > 0
                    && current.bytes.saturating_add(incoming) > self.limits.file_bytes)
        });
        if rotate {
            // Close first so expired files can be removed on Windows.
            self.file = None;
            self.open_for_suffix(suffix, incoming)?;
            self.cleanup_and_report(today);
        }
        let current = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("日志文件未打开"))?;
        // tracing formats a complete event before passing it to its writer.
        // Rotate only between those writes; never split or truncate an event.
        if let Err(error) = current.file.write_all(buf) {
            if let Ok(metadata) = current.file.metadata() {
                self.total_bytes = self
                    .total_bytes
                    .saturating_add(metadata.len().saturating_sub(current.bytes));
                current.bytes = metadata.len();
            }
            return Err(error);
        }
        current.bytes = current.bytes.saturating_add(incoming);
        self.total_bytes = self.total_bytes.saturating_add(incoming);
        self.write_error_reported = false;
        if self.total_bytes > self.limits.total_bytes || self.last_cleanup_date != Some(today) {
            self.cleanup_and_report(today);
        }
        Ok(buf.len())
    }

pub(super)     fn drain_error_summaries(
        &mut self,
        suffix: &str,
        today: NaiveDate,
        now: Instant,
        all: bool,
    ) -> io::Result<()> {
        for index in 0..self.recent_errors.len() {
            let entry = &self.recent_errors[index];
            if entry.suppressed > 0
                && (all
                    || now.saturating_duration_since(entry.last_forwarded) >= ERROR_REPEAT_WINDOW)
            {
                let summary = entry.summary();
                self.write_event(&summary, suffix, today)?;
                // Failed writes leave the count pending for a later retry.
                self.recent_errors[index].suppressed = 0;
            }
        }
        Ok(())
    }

pub(super)     fn write_record(
        &mut self,
        buf: &[u8],
        error_target: Option<&str>,
        suffix: &str,
        today: NaiveDate,
        now: Instant,
    ) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(previous_suffix) = self
            .file
            .as_ref()
            .filter(|current| current.suffix != suffix)
            .map(|current| current.suffix.clone())
        {
            // Complete the old rotation period before opening the next one.
            // Its first ERROR must remain visible even within the repeat window.
            self.drain_error_summaries(&previous_suffix, today, now, true)?;
            self.recent_errors.clear();
        }
        // Suppressed events consume no file space. Predicting a size rotation
        // before duplicate detection would flush a summary on every repeat
        // once the current file is almost full, defeating the repeat limit.
        self.drain_error_summaries(suffix, today, now, false)?;
        // The first 24 bytes are our fixed-width local timestamp and space.
        // All remaining formatted fields participate in an exact comparison.
        let body = if buf.len() >= 24
            && buf[4] == b'-'
            && buf[7] == b'-'
            && buf[10] == b' '
            && buf[13] == b':'
            && buf[16] == b':'
            && buf[19] == b'.'
            && buf[23] == b' '
        {
            &buf[24..]
        } else {
            buf
        };
        if let Some(target) =
            error_target.filter(|target| target.len() + body.len() <= ERROR_SIGNATURE_BYTES)
        {
            if let Some(index) = self
                .recent_errors
                .iter()
                .position(|entry| entry.target == target && entry.body == body)
            {
                let entry = &mut self.recent_errors[index];
                if now.saturating_duration_since(entry.last_forwarded) < ERROR_REPEAT_WINDOW {
                    entry.suppressed = entry.suppressed.saturating_add(1);
                    entry.last_seen = now;
                    return Ok(buf.len());
                }
                self.write_event(buf, suffix, today)?;
                let entry = &mut self.recent_errors[index];
                entry.last_forwarded = now;
                entry.last_seen = now;
                return Ok(buf.len());
            }
            if self.recent_errors.len() == ERROR_CACHE_ENTRIES {
                let index = self
                    .recent_errors
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, entry)| entry.last_seen)
                    .map(|(index, _)| index)
                    .unwrap_or(0);
                if self.recent_errors[index].suppressed > 0 {
                    let summary = self.recent_errors[index].summary();
                    self.write_event(&summary, suffix, today)?;
                }
                self.recent_errors.remove(index);
            }
            self.write_event(buf, suffix, today)?;
            self.recent_errors.push(RecentError {
                target: target.to_string(),
                body: body.to_vec(),
                last_forwarded: now,
                last_seen: now,
                suppressed: 0,
            });
            return Ok(buf.len());
        }
        self.write_event(buf, suffix, today)
    }
}

impl Write for RollingFileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_record(buf, None)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut state = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("日志锁不可用"))?;
        let suffix = date_suffix(state.rotation);
        state.drain_error_summaries(&suffix, Local::now().date_naive(), Instant::now(), true)?;
        if let Some(current) = state.file.as_mut() {
            current.file.flush()
        } else {
            Ok(())
        }
    }
}
