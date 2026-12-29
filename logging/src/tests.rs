use super::*;
use super::panic::*;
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
