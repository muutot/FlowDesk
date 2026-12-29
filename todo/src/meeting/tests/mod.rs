use super::*;

mod crud;
mod migration;
mod store_health;

static TEST_UNIQUE: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-meeting-{}-{}-{}",
            std::process::id(),
            name,
            TEST_UNIQUE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("meetings.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn store(dir: &TempDir) -> MeetingStore {
    MeetingStore::load(dir.file())
}

fn input(title: &str) -> MeetingInput {
    MeetingInput {
        title: title.to_string(),
        date: "2026-12-21".to_string(),
        start_time: "10:00".to_string(),
        duration_minutes: 60,
        ..Default::default()
    }
}

fn occurrence(location: &str, notes: &str, summary: &str) -> MeetingOccurrenceInput {
    MeetingOccurrenceInput {
        location: Some(location.to_string()),
        notes: Some(notes.to_string()),
        summary: Some(summary.to_string()),
        todo_ids: None,
    }
}

fn cleared_occurrence() -> MeetingOccurrenceInput {
    MeetingOccurrenceInput {
        location: Some(String::new()),
        notes: Some(String::new()),
        summary: Some(String::new()),
        todo_ids: Some(Vec::new()),
    }
}

fn clean_series_for_test(
    date: &str,
    repeat: &str,
    interval: u32,
    weekdays: &[u8],
    until: Option<&str>,
) -> CleanMeeting {
    clean_series(
        "会议",
        date,
        "10:00",
        60,
        None,
        repeat,
        interval,
        weekdays,
        until,
    )
    .unwrap()
}

fn weekly_input(title: &str) -> MeetingInput {
    MeetingInput {
        repeat: Some("weekly".to_string()),
        repeat_interval: Some(1),
        repeat_weekdays: Some(vec![3, 1, 3]),
        repeat_until: Some("2027-01-31".to_string()),
        occurrence: Some(occurrence("  会议室 A  ", "  带上进度  ", "  本周结论  ")),
        ..input(title)
    }
}

fn occurrence_at<'a>(item: &'a MeetingItem, date: &str) -> &'a MeetingOccurrenceData {
    item.occurrences
        .get(date)
        .unwrap_or_else(|| panic!("missing occurrence {date}: {:?}", item.occurrences))
}
