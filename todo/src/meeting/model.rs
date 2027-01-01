use super::*;

/// Content that belongs to one occurrence date only. Empty fields are omitted
/// when the occurrence has no content at all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingOccurrenceData {
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub summary: String,
    /// Linked todo ids, trimmed and deduplicated.
    #[serde(default)]
    pub todo_ids: Vec<String>,
}

impl MeetingOccurrenceData {
pub(super)     fn is_empty(&self) -> bool {
        self.location.is_empty()
            && self.notes.is_empty()
            && self.summary.is_empty()
            && self.todo_ids.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingItem {
    pub id: String,
    pub title: String,
    /// Start anchor in local wall-clock `YYYY-MM-DD`.
    pub date: String,
    /// Local wall-clock `HH:MM`.
    pub start_time: String,
    /// Planned duration in minutes, 1–1440.
    pub duration_minutes: u32,
    /// Per-meeting early reminder in seconds. None uses the global setting;
    /// 0 reminds only at the meeting start.
    #[serde(default)]
    pub reminder_lead_seconds: Option<u32>,
    /// `none` | `daily` | `weekly` | `monthly`.
    #[serde(default = "default_repeat")]
    pub repeat: String,
    /// Every N days/weeks/months. Always 1 when `repeat` is `none`.
    #[serde(default = "default_interval")]
    pub repeat_interval: u32,
    /// Monday=1 … Sunday=7. Sorted, deduplicated, non-empty only for weekly.
    #[serde(default)]
    pub repeat_weekdays: Vec<u8>,
    /// Inclusive last possible date for a repeating series.
    #[serde(default)]
    pub repeat_until: Option<String>,
    /// Per-occurrence content keyed by local `YYYY-MM-DD`. Dates that are not
    /// produced by the current repeat rule are kept so schedule edits never
    /// destroy content; they are simply not shown until the date occurs again.
    #[serde(default)]
    pub occurrences: BTreeMap<String, MeetingOccurrenceData>,
    pub created_at: String,
    pub updated_at: String,
}

impl MeetingItem {
    /// Whether the series produces an occurrence on local date `YYYY-MM-DD`.
    /// Invalid stored schedules or dates simply return `false` so read-only
    /// consumers such as the day timeline never fail on one bad item.
    pub fn occurs_on(&self, date: &str) -> bool {
        let Some(target) = parse_date(date).ok() else {
            return false;
        };
        let Some(series) = MeetingSeries::from_item(self) else {
            return false;
        };
        series.next_on_or_after(target) == Some(target)
    }
}

pub(super) fn default_repeat() -> String {
    "none".to_string()
}

pub(super) fn default_interval() -> u32 {
    1
}

/// Content for one occurrence date in a create/update request. Omitted fields
/// keep the stored value for the target occurrence (empty when none); an empty
/// string or list clears that field.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct MeetingOccurrenceInput {
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub todo_ids: Option<Vec<String>>,
}

/// Fields accepted when creating or replacing a meeting. `update` takes the
/// complete desired series state plus optional content for one occurrence so a
/// cancelled edit never sends a partial patch.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct MeetingInput {
    pub title: String,
    pub date: String,
    pub start_time: String,
    pub duration_minutes: u32,
    /// Per-meeting early reminder in seconds; omitted means follow global.
    #[serde(default)]
    pub reminder_lead_seconds: Option<u32>,
    /// Omitted means `none`.
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub repeat_interval: Option<u32>,
    #[serde(default)]
    pub repeat_weekdays: Option<Vec<u8>>,
    #[serde(default)]
    pub repeat_until: Option<String>,
    /// Occurrence whose content is being edited. Defaults to the first
    /// occurrence of the series (or the one-off's `date`).
    #[serde(default)]
    pub occurrence_date: Option<String>,
    /// Content for `occurrence_date`. Omitting it leaves stored occurrence
    /// content untouched, except that a one-off's content follows the meeting
    /// when it changes kind and collapsing a series to a one-off drops the
    /// other dates. Sending every field as empty removes the record.
    #[serde(default)]
    pub occurrence: Option<MeetingOccurrenceInput>,
}

#[derive(Deserialize)]
pub(super) struct MeetingFileHeader {
    pub(super) version: u32,
}

#[derive(Deserialize)]
pub(super) struct MeetingFileIn {
    pub(super) version: u32,
    #[serde(default)]
    pub(super) items: Vec<MeetingItemIn>,
}

/// Stored row as read from disk. Legacy versions carry `location`, `notes` and
/// `todo_ids` at the top level; version 3 carries `occurrences` instead;
/// version 4 adds the optional per-meeting `reminder_lead_seconds`.
#[derive(Deserialize)]
pub(super) struct MeetingItemIn {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) date: String,
    pub(super) start_time: String,
    pub(super) duration_minutes: u32,
    #[serde(default)]
    pub(super) reminder_lead_seconds: Option<u32>,
    #[serde(default)]
    pub(super) location: String,
    #[serde(default)]
    pub(super) notes: String,
    #[serde(default = "default_repeat")]
    pub(super) repeat: String,
    #[serde(default = "default_interval")]
    pub(super) repeat_interval: u32,
    #[serde(default)]
    pub(super) repeat_weekdays: Vec<u8>,
    #[serde(default)]
    pub(super) repeat_until: Option<String>,
    #[serde(default)]
    pub(super) todo_ids: Vec<String>,
    #[serde(default)]
    pub(super) occurrences: BTreeMap<String, MeetingOccurrenceData>,
    pub(super) created_at: String,
    pub(super) updated_at: String,
}

#[derive(Serialize)]
pub(super) struct MeetingFileOut<'a> {
    pub(super) version: u32,
    pub(super) items: &'a [MeetingItem],
}

impl MeetingFileOut<'_> {
pub(super)     fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }
}

pub(super) fn sort_items(items: &mut [MeetingItem]) {
    items.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.start_time.cmp(&b.start_time))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Validate an archive text and return (source schema version, item count,
/// normalized current-schema JSON). Legacy schemas 1/2 are upgraded in memory
/// with the same migration rules used when loading `meetings.json`.
pub fn normalize_archive_text(
    text: &str,
    today: chrono::NaiveDate,
) -> Result<(u32, usize, String), String> {
    let header: MeetingFileHeader = serde_json::from_str(text)
        .map_err(|_| "会议文件格式不正确".to_string())?;
    if !(1..=MEETING_SCHEMA_VERSION).contains(&header.version) {
        return Err(format!(
            "会议文件版本 {} 不受支持（本程序支持 1–{}）",
            header.version, MEETING_SCHEMA_VERSION
        ));
    }
    let parsed: MeetingFileIn =
        serde_json::from_str(text).map_err(|_| "会议文件格式不正确".to_string())?;
    let mut items = normalize_stored_items(&parsed.items, parsed.version, today)?;
    sort_items(&mut items);
    let json = MeetingFileOut {
        version: MEETING_SCHEMA_VERSION,
        items: &items,
    }
    .to_json()?;
    Ok((header.version, items.len(), json))
}
