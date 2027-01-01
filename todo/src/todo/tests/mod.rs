use super::*;

mod import;
mod crud;
mod reorder;
mod completion;
mod archive;
mod planned;
mod sort;
mod scale;
mod recurrence;
mod store_health;
mod concurrency;

/// Workspace tests run in many processes and threads: make each helper
/// directory unique process-wide so no two workers share a Windows file.
static TEST_UNIQUE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Own temp dir per test: unique by name so parallel test threads never
/// share a todos.json, and removed when the test ends (also on panic).
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-todo-{}-{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("todos.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn store(dir: &TempDir) -> TodoStore {
    TodoStore::load(dir.file())
}

fn input(title: &str) -> TodoInput {
    TodoInput {
        title: title.to_string(),
        ..Default::default()
    }
}

fn child(store: &TodoStore, parent: &TodoItem, title: &str) -> TodoItem {
    store
        .create(TodoInput {
            title: title.to_string(),
            parent_id: Some(parent.id.clone()),
            ..Default::default()
        })
        .unwrap()
}

/// Build an export whose rows are already repaired, then check it against
/// a store that is left untouched.
fn export_of(count: usize) -> String {
    let dir = TempDir::new(&format!("export-source-{}-{}", count, TEST_UNIQUE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    for i in 0..count {
        child(&s, &parent, &format!("子 {i}"));
    }
    let text = s.export_json().unwrap();
    drop(s);
    // Drop the store before the directory so Windows can remove todos.json.
    text
}

/// A minimal row with every current `TodoItem` field, used for boundary
/// payloads that must be imported in one shot.
fn row(id: &str, title: &str, parent_id: Option<&str>) -> TodoItem {
    TodoItem {
        id: id.into(),
        title: title.into(),
        notes: String::new(),
        done: false,
        archived: false,
        created_at: "2026-12-15T09:00:00+08:00".into(),
        done_at: None,
        due_date: None,
        due_time: None,
        planned_date: None,
        repeat_rule: None,
        recurrence_anchor_day: None,
        repeat_interval: 1,
        repeat_weekdays: Vec::new(),
        repeat_month_mode: None,
        repeat_month_nth: None,
        repeat_month_weekday: None,
        repeat_basis: None,
        repeat_catch_up: None,
        repeat_until: None,
        repeat_count: None,
        repeat_paused: false,
        recurrence_series_id: None,
        recurrence_index: None,
        recurrence_cursor_date: None,
        recurrence_template: None,
        duration_minutes: None,
        reminder_lead_seconds: None,
        priority: 0,
        tags: Vec::new(),
        parent_id: parent_id.map(str::to_string),
        sort_order: None,
        manual_complete: false,
        progress: Vec::new(),
    }
}
