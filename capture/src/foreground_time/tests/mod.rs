use super::*;

mod backup;
mod model;
mod sampler;
mod segments;
mod store;

/// Process-unique temporary directory removed on drop (even on panic).
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-{}-{}-{}",
            name,
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn session(app: &str, started: i64) -> OpenSession {
    OpenSession {
        app: app.into(),
        started,
        last_active: started,
    }
}

fn conn2() -> rusqlite::Connection {
    rusqlite::Connection::open_in_memory().unwrap()
}

fn test_store() -> UsageStore {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE daily_usage (local_date TEXT NOT NULL, process_name TEXT NOT NULL,
         seconds INTEGER NOT NULL, category TEXT NOT NULL,
         PRIMARY KEY(local_date, process_name)) WITHOUT ROWID;
         CREATE TABLE hourly_usage (local_date TEXT NOT NULL, local_hour INTEGER NOT NULL,
         process_name TEXT NOT NULL, seconds INTEGER NOT NULL,
         PRIMARY KEY(local_date, local_hour, process_name)) WITHOUT ROWID;
         CREATE TABLE app_category (process_name TEXT PRIMARY KEY,
         category_id TEXT NOT NULL);
         CREATE TABLE foreground_segments (
             local_date TEXT NOT NULL,
             start_secs INTEGER NOT NULL,
             end_secs INTEGER NOT NULL,
             process_name TEXT NOT NULL,
             PRIMARY KEY(local_date, start_secs, process_name)
         ) WITHOUT ROWID;",
    )
    .unwrap();
    UsageStore {
        conn: Mutex::new(conn),
        categories: Arc::new(crate::categories::CategoryStore::open(conn2()).unwrap()),
        segments_keep_days: std::sync::atomic::AtomicU32::new(180),
        segments_retention_enabled: std::sync::atomic::AtomicBool::new(false),
        last_prune_date: Mutex::new(String::new()),
    }
}

fn test_sampler() -> Arc<Sampler> {
    Sampler::new(Path::new(":memory:"), Arc::new(crate::app_monitor::AppMonitor::new())).unwrap()
}
