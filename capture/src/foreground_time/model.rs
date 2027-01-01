use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UsageRow {
    pub app: String,
    pub seconds: u64,
}

/// Category assignment for a foreground row, persisted at seal time so a
/// later mapping change does not retroactively rewrite old data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    Code,
    Browse,
    Office,
    Talk,
    Design,
    Video,
    Game,
    Other,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Code => "code",
            Category::Browse => "browse",
            Category::Office => "office",
            Category::Talk => "talk",
            Category::Design => "design",
            Category::Video => "video",
            Category::Game => "game",
            Category::Other => "other",
        }
    }
}

/// Clean-room built-in process-name → category rules. Written from scratch;
/// only well-known executable basenames, matching case-insensitively. Prefix
/// rules cover versioned names (e.g. `code-insiders.exe`).
pub fn categorize(app: &str) -> Category {
    let name = app.to_ascii_lowercase();
    let has = |needle: &str| name.contains(needle);
    // Order matters: the more specific a rule, the earlier it goes.
    if has("game") || has("steam") || has("epic") || has("minecraft") || has("godot") {
        return Category::Game;
    }
    if has("code") || has("cursor") || has("zed") || has("idea") || has("pycharm")
        || has("webstorm") || has("goland") || has("rustrover") || has("androidstudio")
        || has("dev-container") || has("terminal") || has("powershell") || has("cmd")
        || has("wsl") || has("git") || has("vim") || has("emacs") || has("xcode")
        || has("sublime") || has("atom") || has("notepad++")
    {
        return Category::Code;
    }
    if has("figma") || has("photoshop") || has("illustrator") || has("sketch")
        || has("blender") || has("canva") || has("gimp") || has("designer")
    {
        return Category::Design;
    }
    if has("chrome") || has("msedge") || has("firefox") || has("brave")
        || has("opera") || has("vivaldi") || has("safari") || has("webkit")
    {
        return Category::Browse;
    }
    if has("teams") || has("zoom") || has("slack") || has("discord")
        || has("skype") || has("wechat") || has("qq") || has("dingtalk")
        || has("feishu") || has("lark") || has("telegram") || has("whatsapp")
        || has("outlook")
    {
        return Category::Talk;
    }
    if has("vlc") || has("mpv") || has("spotify") || has("itunes")
        || has("netflix") || has("youtube") || has("potplayer") || has("wmplayer")
    {
        return Category::Video;
    }
    if has("excel") || has("word") || has("powerpnt") || has("libreoffice")
        || has("soffice") || has("wps") || has("numbers") || has("pages")
        || has("notion") || has("obsidian") || has("acrobat") || has("pdf")
    {
        return Category::Office;
    }
    Category::Other
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CategoryRow {
    pub category: String,
    pub seconds: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DayUsage {
    pub date: String,
    pub categories: Vec<CategoryRow>,
}

/// One hour slot for the 24h stacked bar: seconds per category.
#[derive(Clone, Debug, Default, Serialize)]
pub struct HourBucket {
    pub hour: usize,
    pub categories: Vec<CategoryRow>,
}

/// Compact backup row: foreground seconds for one app on one date. Preserves
/// both app identity and date distribution without exporting every 30s session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBackupRow {
    pub date: String,
    pub app: String,
    pub seconds: u64,
}

/// One hour-of-day bucket in the complete local archive. Daily totals remain
/// in `UsageBackupRow`; this preserves the 24-hour chart exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourlyBackupRow {
    pub date: String,
    pub hour: u8,
    pub app: String,
    pub seconds: u64,
}

/// Precise foreground segment for one app: `[start_secs, end_secs)` in unix
/// seconds. Adjacent segments of the same app on the same local day are
/// merged; segments never cross a local date boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForegroundSegment {
    pub start_secs: i64,
    pub end_secs: i64,
    pub app: String,
}

/// Archive/backup row for a precise foreground segment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentBackupRow {
    pub date: String,
    pub start_secs: i64,
    pub end_secs: i64,
    pub app: String,
}
