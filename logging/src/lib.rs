use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate};
use tracing_subscriber::fmt;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::Registry;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogConfig {
    #[serde(default = "default_log_level")]
    pub level: String,
    #[serde(default = "default_log_file")]
    pub file: String,
    #[serde(default = "default_log_rotation")]
    pub rotation: String,
    #[serde(default = "default_log_console")]
    pub console: bool,
    /// Keep at most this many local calendar days of this application's logs.
    #[serde(default = "default_log_retention_days")]
    pub retention_days: u64,
    /// Rotate between complete events once a file reaches this byte budget.
    #[serde(default = "default_log_max_file_bytes")]
    pub max_file_bytes: u64,
    /// Remove the oldest owned log files when their combined size exceeds this.
    #[serde(default = "default_log_max_total_bytes")]
    pub max_total_bytes: u64,
}

fn default_log_level() -> String {
    "info".to_string()
}
fn default_log_file() -> String {
    "logs/monitor.log".to_string()
}
fn default_log_rotation() -> String {
    "daily".to_string()
}
fn default_log_console() -> bool {
    true
}
fn default_log_retention_days() -> u64 {
    30
}
fn default_log_max_file_bytes() -> u64 {
    10 * 1024 * 1024
}
fn default_log_max_total_bytes() -> u64 {
    50 * 1024 * 1024
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            file: default_log_file(),
            rotation: default_log_rotation(),
            console: default_log_console(),
            retention_days: default_log_retention_days(),
            max_file_bytes: default_log_max_file_bytes(),
            max_total_bytes: default_log_max_total_bytes(),
        }
    }
}

struct LocalTimer;
impl FormatTime for LocalTimer {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", Local::now().format("%Y-%m-%d %H:%M:%S%.3f"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rotation {
    Never,
    Minutely,
    Hourly,
    Daily,
}

fn parse_rotation(s: &str) -> Rotation {
    match s.to_lowercase().as_str() {
        "hourly" => Rotation::Hourly,
        "never" => Rotation::Never,
        "minutely" => Rotation::Minutely,
        _ => Rotation::Daily,
    }
}

fn date_suffix(rotation: Rotation) -> String {
    let now = Local::now();
    match rotation {
        Rotation::Never => String::new(),
        Rotation::Daily => format!(".{}", now.format("%Y-%m-%d")),
        Rotation::Hourly => format!(".{}", now.format("%Y-%m-%d-%H")),
        Rotation::Minutely => format!(".{}", now.format("%Y-%m-%d-%H-%M")),
    }
}

#[derive(Clone)]
struct RollingFileWriter {
    inner: std::sync::Arc<Mutex<RollingState>>,
}

struct RollingState {
    dir: PathBuf,
    stem: String,
    ext: String,
    rotation: Rotation,
    limits: LogLimits,
    file: Option<CurrentLog>,
    total_bytes: u64,
    last_cleanup_date: Option<NaiveDate>,
    cleanup_error_reported: bool,
    write_error_reported: bool,
    recent_errors: Vec<RecentError>,
}

const ERROR_CACHE_ENTRIES: usize = 64;
const ERROR_SIGNATURE_BYTES: usize = 4096;
const ERROR_REPEAT_WINDOW: Duration = Duration::from_secs(60);

struct RecentError {
    target: String,
    body: Vec<u8>,
    last_forwarded: Instant,
    last_seen: Instant,
    suppressed: u64,
}

impl RecentError {
    fn summary(&self) -> Vec<u8> {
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
struct EventFileWriter {
    writer: RollingFileWriter,
    error_target: Option<String>,
    buffer: Vec<u8>,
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

static LOGGER_WRITER: OnceLock<RollingFileWriter> = OnceLock::new();

/// Call on a graceful exit to preserve the final duplicate-error counts.
pub fn flush_logs() -> io::Result<()> {
    if let Some(writer) = LOGGER_WRITER.get() {
        writer.clone().flush()?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct LogLimits {
    retention_days: u64,
    file_bytes: u64,
    total_bytes: u64,
}

impl LogLimits {
    fn from_config(config: &LogConfig) -> Self {
        let total_bytes = config.max_total_bytes.max(1);
        Self {
            retention_days: config.retention_days.clamp(1, 36_500),
            file_bytes: config.max_file_bytes.max(1).min(total_bytes),
            total_bytes,
        }
    }
}

struct CurrentLog {
    suffix: String,
    path: PathBuf,
    file: fs::File,
    bytes: u64,
}

struct OwnedLog {
    suffix: String,
    part: u64,
    date: Option<NaiveDate>,
    path: PathBuf,
    bytes: u64,
    modified: std::time::SystemTime,
}

impl RollingFileWriter {
    fn new(rotation: Rotation, dir: PathBuf, stem: String, ext: String, limits: LogLimits) -> Self {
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

    fn write_record(&self, buf: &[u8], error_target: Option<&str>) -> io::Result<usize> {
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
    fn filename(&self, suffix: &str, part: u64) -> String {
        if part == 0 {
            format!("{}{}.{}", self.stem, suffix, self.ext)
        } else {
            format!("{}{}.part-{:06}.{}", self.stem, suffix, part, self.ext)
        }
    }

    /// Accept only our base name, canonical rotation dates, and our part names.
    /// In particular, a same-prefix backup, directory or symlink is not owned.
    fn parse_filename(&self, name: &str) -> Option<(String, u64, Option<NaiveDate>)> {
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

    fn owned_files(&self) -> io::Result<Vec<OwnedLog>> {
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

    fn cleanup(&mut self, today: NaiveDate) -> io::Result<()> {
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

    fn cleanup_and_report(&mut self, today: NaiveDate) {
        match self.cleanup(today) {
            Ok(()) => self.cleanup_error_reported = false,
            Err(error) if !self.cleanup_error_reported => {
                eprintln!("FlowDesk 日志清理失败（保留现有文件）：{error}");
                self.cleanup_error_reported = true;
            }
            Err(_) => {}
        }
    }

    fn open_for_suffix(&mut self, suffix: &str, incoming_bytes: u64) -> io::Result<()> {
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

    fn write_event(&mut self, buf: &[u8], suffix: &str, today: NaiveDate) -> io::Result<usize> {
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

    fn drain_error_summaries(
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

    fn write_record(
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

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn init_logger(config: &LogConfig) {
    let log_path = if Path::new(&config.file).is_relative() {
        exe_dir().join(&config.file)
    } else {
        PathBuf::from(&config.file)
    };

    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let rotation = parse_rotation(&config.rotation);
    let dir = log_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = log_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("monitor")
        .to_string();
    let ext = log_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("log")
        .to_string();

    let file_appender =
        RollingFileWriter::new(rotation, dir, stem, ext, LogLimits::from_config(config));
    let _ = LOGGER_WRITER.set(file_appender.clone());

    let use_app_only = config.level.to_lowercase() != "trace";
    let default_directive = if use_app_only { "info" } else { "trace" };
    let filter = EnvFilter::builder()
        .with_default_directive(default_directive.parse().unwrap())
        .from_env_lossy();
    let filter = if use_app_only {
        // A typo like "warning" must not panic during startup: fall back to
        // the app default instead. The valid set is tracing's own.
        let directive = format!("flowdesk={}", config.level);
        match directive.parse() {
            Ok(parsed) => filter.add_directive(parsed),
            Err(_) => {
                eprintln!(
                    "未知日志级别 \"{}\"（支持 off/error/warn/info/debug/trace），已回落为 info。",
                    config.level
                );
                filter.add_directive("flowdesk=info".parse().unwrap())
            }
        }
    } else {
        filter
    };

    let file_layer = fmt::layer()
        .with_timer(LocalTimer)
        .with_target(true)
        .with_writer(file_appender)
        .with_ansi(false)
        .with_filter(filter.clone());

    let subscriber = Registry::default().with(file_layer);

    if config.console {
        let console_layer = fmt::layer()
            .with_timer(LocalTimer)
            .with_target(false)
            .with_writer(std::io::stdout)
            .with_filter(filter);

        subscriber.with(console_layer).init();
    } else {
        subscriber.init();
    }
}

/// Default size cap for `db/crash.log`; the oldest records are trimmed first.
pub const CRASH_LOG_MAX_BYTES: u64 = 256 * 1024;

static PANIC_LOG_LOCK: Mutex<()> = Mutex::new(());

fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(text) = payload.downcast_ref::<&str>() {
        text
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.as_str()
    } else {
        "<non-string panic payload>"
    }
}

fn format_panic_record_at(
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
fn append_crash_record(path: &Path, record: &str, max_bytes: u64) -> io::Result<()> {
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

/// Record a runtime error through the library tracing pipeline. Exposed so the
/// desktop binary can log without depending on `tracing` directly.
pub fn log_error(module: &str, message: &str) {
    crate::terror!(module, "{}", message);
}

/// Record a runtime warning through the library tracing pipeline.
pub fn log_warn(module: &str, message: &str) {
    crate::twarn!(module, "{}", message);
}

#[macro_export]
macro_rules! tinfo {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::info!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! terror {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::error!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! twarn {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::warn!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! tdebug {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::debug!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! ttrace {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::trace!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "flowdesk-log-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            assert_eq!(self.0.parent(), Some(std::env::temp_dir().as_path()));
            assert!(self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("flowdesk-log-test-"));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn writer(directory: &TestDirectory, file_bytes: u64, total_bytes: u64) -> RollingFileWriter {
        RollingFileWriter::new(
            Rotation::Daily,
            directory.0.clone(),
            "monitor".into(),
            "log".into(),
            LogLimits {
                retention_days: 30,
                file_bytes,
                total_bytes,
            },
        )
    }

    fn contents(writer: &RollingFileWriter) -> String {
        let state = writer.inner.lock().unwrap();
        state
            .owned_files()
            .unwrap()
            .into_iter()
            .map(|log| fs::read_to_string(log.path).unwrap())
            .collect()
    }

    #[test]
    fn capacity_rotation_keeps_complete_lines_and_bounds_owned_files() {
        let directory = TestDirectory::new();
        let mut writer = writer(&directory, 12, 36);
        for number in 0..100 {
            writer
                .write_all(format!("event{number:02}\n").as_bytes())
                .unwrap();
        }
        writer.flush().unwrap();
        let state = writer.inner.lock().unwrap();
        let files = state.owned_files().unwrap();
        assert!(files.iter().map(|log| log.bytes).sum::<u64>() <= 36);
        assert!(files.iter().all(|log| log.bytes <= 12));
        for log in files {
            let text = fs::read_to_string(log.path).unwrap();
            assert!(text.ends_with('\n'));
            assert!(text
                .lines()
                .all(|line| line.starts_with("event") && line.len() == 7));
        }
    }

    #[test]
    fn oversize_event_is_preserved_whole_then_old_file_can_be_reclaimed() {
        let directory = TestDirectory::new();
        let mut writer = writer(&directory, 12, 24);
        let event = format!("{}\n", "x".repeat(80));
        writer.write_all(event.as_bytes()).unwrap();
        assert_eq!(contents(&writer), event);
        writer.write_all(b"ok\n").unwrap();
        assert_eq!(contents(&writer), "ok\n");
        assert!(writer.inner.lock().unwrap().total_bytes <= 24);
    }

    #[test]
    fn startup_retention_only_removes_strictly_owned_regular_files() {
        let directory = TestDirectory::new();
        let today = Local::now().date_naive();
        let old = today - chrono::Duration::days(35);
        let recent = today - chrono::Duration::days(5);
        let expired = format!("monitor.{old}.log");
        let expired_part = format!("monitor.{old}.part-000001.log");
        let retained = format!("monitor.{recent}.log");
        let unrelated = [
            format!("monitor.{old}.backup.log"),
            format!("monitor-foreign.{old}.log"),
            "monitor.2026-13-99.log".into(),
            format!("monitor.{old}-+1.log"),
            format!("monitor.{old}.part-1.log"),
            "database.sqlite-wal".into(),
        ];
        for name in [&expired, &expired_part, &retained]
            .into_iter()
            .chain(unrelated.iter())
        {
            fs::write(directory.0.join(name), b"existing\n").unwrap();
        }
        let owned_looking_directory = directory.0.join(format!("monitor.{old}-12.log"));
        fs::create_dir(&owned_looking_directory).unwrap();
        let _writer = writer(&directory, 100, 1000);
        assert!(!directory.0.join(expired).exists());
        assert!(!directory.0.join(expired_part).exists());
        assert!(directory.0.join(retained).exists());
        assert!(owned_looking_directory.is_dir());
        assert!(unrelated
            .iter()
            .all(|name| directory.0.join(name).is_file()));
    }

    #[test]
    fn startup_does_not_keep_an_expired_file_merely_because_it_is_newest() {
        let directory = TestDirectory::new();
        let old = Local::now().date_naive() - chrono::Duration::days(35);
        let path = directory.0.join(format!("monitor.{old}.log"));
        fs::write(&path, b"old\n").unwrap();
        let _writer = writer(&directory, 100, 1000);
        assert!(!path.exists());
    }

    #[test]
    fn reopen_appends_to_the_latest_part_without_overwriting_it() {
        let directory = TestDirectory::new();
        let mut first = writer(&directory, 8, 100);
        first.write_all(b"first\n").unwrap();
        first.write_all(b"second\n").unwrap();
        drop(first);
        let mut reopened = writer(&directory, 8, 100);
        reopened.write_all(b"third\n").unwrap();
        let text = contents(&reopened);
        assert!(text.contains("first\n"));
        assert!(text.contains("second\n"));
        assert!(text.contains("third\n"));
        assert_eq!(
            reopened.inner.lock().unwrap().owned_files().unwrap().len(),
            3
        );
    }

    #[test]
    fn failed_log_directory_returns_error_without_panicking_or_deleting_blocker() {
        let directory = TestDirectory::new();
        let path = directory.0.join("blocker");
        fs::write(&path, b"keep me").unwrap();
        let mut writer = RollingFileWriter::new(
            Rotation::Daily,
            path.clone(),
            "monitor".into(),
            "log".into(),
            LogLimits {
                retention_days: 30,
                file_bytes: 100,
                total_bytes: 1000,
            },
        );
        assert!(writer.write_all(b"event\n").is_err());
        assert_eq!(fs::read(path).unwrap(), b"keep me");
    }

    #[test]
    fn fragmented_format_writes_are_published_as_one_complete_event() {
        use tracing_subscriber::fmt::writer::MakeWriter;
        let directory = TestDirectory::new();
        let writer = writer(&directory, 10, 100);
        let mut event = writer.make_writer();
        event.write_all(b"fragment ").unwrap();
        event.write_all(b"line\n").unwrap();
        assert!(contents(&writer).is_empty());
        drop(event);
        assert_eq!(contents(&writer), "fragment line\n");
        assert_eq!(writer.inner.lock().unwrap().owned_files().unwrap().len(), 1);
    }

    #[test]
    fn duplicate_errors_keep_first_and_write_suppressed_count_on_flush() {
        let directory = TestDirectory::new();
        let mut writer = writer(&directory, 10_000, 100_000);
        let now = Instant::now();
        let today = Local::now().date_naive();
        let suffix = date_suffix(Rotation::Daily);
        let first = b"2026-12-14 12:00:00.000 ERROR test::a: failed\n";
        let repeated = b"2026-12-14 12:00:01.000 ERROR test::a: failed\n";
        {
            let mut state = writer.inner.lock().unwrap();
            state
                .write_record(first, Some("test::a"), &suffix, today, now)
                .unwrap();
            state
                .write_record(
                    repeated,
                    Some("test::a"),
                    &suffix,
                    today,
                    now + Duration::from_secs(1),
                )
                .unwrap();
            state
                .write_record(
                    repeated,
                    Some("test::a"),
                    &suffix,
                    today,
                    now + Duration::from_secs(2),
                )
                .unwrap();
        }
        assert_eq!(contents(&writer), String::from_utf8_lossy(first));
        writer.flush().unwrap();
        assert!(contents(&writer).contains("已合并 2 条重复 ERROR 日志"));
    }

    #[test]
    fn repeat_window_renews_and_different_targets_or_messages_are_preserved() {
        let directory = TestDirectory::new();
        let writer = writer(&directory, 10_000, 100_000);
        let now = Instant::now();
        let today = Local::now().date_naive();
        let suffix = date_suffix(Rotation::Daily);
        let event = b"ERROR failed\n";
        {
            let mut state = writer.inner.lock().unwrap();
            state
                .write_record(event, Some("a"), &suffix, today, now)
                .unwrap();
            state
                .write_record(
                    event,
                    Some("a"),
                    &suffix,
                    today,
                    now + Duration::from_secs(1),
                )
                .unwrap();
            state
                .write_record(
                    event,
                    Some("b"),
                    &suffix,
                    today,
                    now + Duration::from_secs(2),
                )
                .unwrap();
            state
                .write_record(
                    b"ERROR other\n",
                    Some("a"),
                    &suffix,
                    today,
                    now + Duration::from_secs(3),
                )
                .unwrap();
            state
                .write_record(
                    event,
                    Some("a"),
                    &suffix,
                    today,
                    now + Duration::from_secs(61),
                )
                .unwrap();
        }
        let text = contents(&writer);
        assert_eq!(
            text.lines().filter(|line| *line == "ERROR failed").count(),
            3
        );
        assert!(text.contains("ERROR other\n"));
        assert!(text.contains("已合并 1 条重复 ERROR 日志"));
    }

    #[test]
    fn error_cache_is_bounded_and_eviction_preserves_pending_summary() {
        let directory = TestDirectory::new();
        let writer = writer(&directory, 100_000, 1_000_000);
        let now = Instant::now();
        let today = Local::now().date_naive();
        let suffix = date_suffix(Rotation::Daily);
        {
            let mut state = writer.inner.lock().unwrap();
            state
                .write_record(b"ERROR zero\n", Some("a"), &suffix, today, now)
                .unwrap();
            state
                .write_record(b"ERROR zero\n", Some("a"), &suffix, today, now)
                .unwrap();
            for number in 1..=64 {
                state
                    .write_record(
                        format!("ERROR {number}\n").as_bytes(),
                        Some("a"),
                        &suffix,
                        today,
                        now + Duration::from_millis(number),
                    )
                    .unwrap();
            }
            assert_eq!(state.recent_errors.len(), ERROR_CACHE_ENTRIES);
        }
        assert!(contents(&writer).contains("已合并 1 条重复 ERROR 日志"));
    }

    #[test]
    fn tracing_metadata_only_deduplicates_same_error_level_target_and_message() {
        let directory = TestDirectory::new();
        let mut writer = writer(&directory, 100_000, 1_000_000);
        let subscriber = Registry::default().with(
            fmt::layer()
                .with_timer(LocalTimer)
                .with_ansi(false)
                .with_target(true)
                .with_writer(writer.clone()),
        );
        tracing::subscriber::with_default(subscriber, || {
            tracing::error!(target: "test::a", "same");
            tracing::error!(target: "test::a", "same");
            tracing::error!(target: "test::b", "same");
            tracing::info!(target: "test::a", "same");
        });
        writer.flush().unwrap();
        let text = contents(&writer);
        assert_eq!(
            text.lines()
                .filter(|line| line.contains("ERROR test::a:") && !line.contains("已合并"))
                .count(),
            1
        );
        assert_eq!(
            text.lines()
                .filter(|line| line.contains("ERROR test::b:") && !line.contains("已合并"))
                .count(),
            1
        );
        assert_eq!(
            text.lines()
                .filter(|line| line.contains("INFO test::a:"))
                .count(),
            1
        );
        assert!(text.contains("已合并 1 条重复 ERROR 日志"));
    }

    #[test]
    fn normal_logs_do_not_hide_pending_error_summary_from_explicit_flush() {
        let directory = TestDirectory::new();
        let mut writer = writer(&directory, 100_000, 1_000_000);
        writer.write_record(b"ERROR failure\n", Some("a")).unwrap();
        writer.write_record(b"ERROR failure\n", Some("a")).unwrap();
        writer.write_all(b"INFO normal message\n").unwrap();
        assert!(!contents(&writer).contains("已合并"));
        writer.flush().unwrap();
        let text = contents(&writer);
        assert!(text.contains("INFO normal message\n"));
        assert!(text.contains("已合并 1 条重复 ERROR 日志"));
        assert!(writer
            .inner
            .lock()
            .unwrap()
            .recent_errors
            .iter()
            .all(|entry| entry.suppressed == 0));
    }

    #[test]
    fn repeated_errors_near_file_capacity_do_not_force_summary_or_rotation() {
        let directory = TestDirectory::new();
        let mut writer = writer(&directory, 128, 100_000);
        let now = Instant::now();
        let today = Local::now().date_naive();
        let suffix = date_suffix(Rotation::Daily);
        {
            let mut state = writer.inner.lock().unwrap();
            state
                .write_record(b"ERROR failure\n", Some("a"), &suffix, today, now)
                .unwrap();
            state
                .write_record(&vec![b'x'; 110], None, &suffix, today, now)
                .unwrap();
            for _ in 0..100 {
                state
                    .write_record(b"ERROR failure\n", Some("a"), &suffix, today, now)
                    .unwrap();
            }
            assert_eq!(state.owned_files().unwrap().len(), 1);
        }
        assert!(!contents(&writer).contains("已合并"));
        writer.flush().unwrap();
        assert!(contents(&writer).contains("已合并 100 条重复 ERROR 日志"));
    }

    #[test]
    fn date_rotation_finishes_old_summary_and_keeps_first_error_in_new_file() {
        let directory = TestDirectory::new();
        let writer = writer(&directory, 10_000, 100_000);
        let today = Local::now().date_naive();
        let tomorrow = today + chrono::Duration::days(1);
        let first_suffix = format!(".{today}");
        let next_suffix = format!(".{tomorrow}");
        let now = Instant::now();
        {
            let mut state = writer.inner.lock().unwrap();
            state
                .write_record(b"ERROR failure\n", Some("a"), &first_suffix, today, now)
                .unwrap();
            state
                .write_record(
                    b"ERROR failure\n",
                    Some("a"),
                    &first_suffix,
                    today,
                    now + Duration::from_secs(1),
                )
                .unwrap();
            state
                .write_record(
                    b"ERROR failure\n",
                    Some("a"),
                    &next_suffix,
                    tomorrow,
                    now + Duration::from_secs(2),
                )
                .unwrap();
        }
        let previous =
            fs::read_to_string(directory.0.join(format!("monitor{first_suffix}.log"))).unwrap();
        let next =
            fs::read_to_string(directory.0.join(format!("monitor{next_suffix}.log"))).unwrap();
        assert!(previous.contains("已合并 1 条重复 ERROR 日志"));
        assert_eq!(next, "ERROR failure\n");
    }

    #[test]
    fn date_window_change_writes_pending_error_summary() {
        let directory = TestDirectory::new();
        let writer = writer(&directory, 100_000, 1_000_000);
        let today = Local::now().date_naive();
        let tomorrow = today + chrono::Duration::days(1);
        let now = Instant::now();
        {
            let mut state = writer.inner.lock().unwrap();
            state
                .write_record(
                    b"ERROR failure\n",
                    Some("a"),
                    &format!(".{today}"),
                    today,
                    now,
                )
                .unwrap();
            state
                .write_record(
                    b"ERROR failure\n",
                    Some("a"),
                    &format!(".{today}"),
                    today,
                    now,
                )
                .unwrap();
            state
                .write_record(
                    b"INFO next date\n",
                    None,
                    &format!(".{tomorrow}"),
                    tomorrow,
                    now,
                )
                .unwrap();
        }
        let previous = fs::read_to_string(directory.0.join(format!("monitor.{today}.log"))).unwrap();
        let next = fs::read_to_string(directory.0.join(format!("monitor.{tomorrow}.log"))).unwrap();
        assert!(previous.contains("已合并 1 条重复 ERROR 日志"));
        assert_eq!(next, "INFO next date\n");
    }

    #[test]
    fn large_errors_are_preserved_and_do_not_expand_signature_cache() {
        let directory = TestDirectory::new();
        let writer = writer(&directory, 100_000, 1_000_000);
        let event = format!("ERROR {}\n", "x".repeat(ERROR_SIGNATURE_BYTES));
        writer.write_record(event.as_bytes(), Some("a")).unwrap();
        writer.write_record(event.as_bytes(), Some("a")).unwrap();
        assert_eq!(contents(&writer), event.repeat(2));
        assert!(writer.inner.lock().unwrap().recent_errors.is_empty());
    }

    #[test]
    fn log_error_and_log_warn_emit_tracing_events() {
        #[derive(Clone, Default)]
        struct CaptureWriter(std::sync::Arc<Mutex<Vec<u8>>>);

        impl Write for CaptureWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        impl<'a> tracing_subscriber::fmt::writer::MakeWriter<'a> for CaptureWriter {
            type Writer = CaptureWriter;

            fn make_writer(&'a self) -> Self::Writer {
                self.clone()
            }
        }

        let capture = CaptureWriter::default();
        let subscriber = Registry::default().with(
            fmt::layer()
                .with_timer(LocalTimer)
                .with_ansi(false)
                .with_target(true)
                .with_writer(capture.clone()),
        );
        tracing::subscriber::with_default(subscriber, || {
            log_error("desktop", "toast registration failed");
            log_warn("desktop", "toast delivery degraded");
        });
        let text = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        assert!(text.contains("ERROR"), "{text}");
        assert!(text.contains("WARN"), "{text}");
        assert!(text.contains("[desktop] toast registration failed"), "{text}");
        assert!(text.contains("[desktop] toast delivery degraded"), "{text}");
    }

    #[test]
    fn panic_record_contains_timestamp_thread_location_payload_and_backtrace() {
        let record = format_panic_record_at(
            "2026-12-28 09:08:07.123",
            "worker-1",
            Some("src/demo.rs:42:9"),
            "boom",
            Some("frame one\nframe two\n"),
        );
        assert!(record.contains("[2026-12-28 09:08:07.123]"));
        assert!(record.contains("thread 'worker-1'"));
        assert!(record.contains("panicked at src/demo.rs:42:9:"));
        assert!(record.contains("\nboom\n"));
        assert!(record.contains("Backtrace:\nframe one\nframe two\n"));

        let live = format_panic_record("main", Some("src/lib.rs:1:1"), "live", None);
        let stamp = &live[1..24];
        assert_eq!(stamp.len(), 23);
        assert!(stamp.as_bytes()[4] == b'-' && stamp.as_bytes()[7] == b'-');
        assert!(stamp.as_bytes()[10] == b' ' && stamp.as_bytes()[13] == b':');
        assert!(stamp.as_bytes()[16] == b':' && stamp.as_bytes()[19] == b'.');
        assert!(live.contains("thread 'main'"));
        assert!(live.contains("panicked at src/lib.rs:1:1:"));
        assert!(live.contains("\nlive\n"));
        assert!(!live.contains("Backtrace:"));
    }

    #[test]
    fn crash_log_append_creates_parent_and_keeps_latest_records_within_cap() {
        let directory = TestDirectory::new();
        let path = directory.0.join("db").join("crash.log");
        let max_bytes = 256;
        let mut latest = String::new();
        for index in 0..20 {
            let record = format_panic_record_at(
                "2026-12-28 09:08:07.123",
                &format!("thread-{index}"),
                Some("src/demo.rs:42:9"),
                &format!("boom-{index}"),
                None,
            );
            append_crash_record(&path, &record, max_bytes).unwrap();
            latest = record;
        }
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.len() as u64 <= max_bytes);
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("boom-19"));
        assert!(text.ends_with(&latest));
        assert!(!text.contains("boom-0\n"));
        assert!(!text.contains("thread-0"));
    }
}
