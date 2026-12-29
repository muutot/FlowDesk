use super::*;

pub(super) fn exe_dir() -> PathBuf {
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
