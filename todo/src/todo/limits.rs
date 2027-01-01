/// Hard cap on active (non-archived) top-level items; keeps the JSON rewrite
/// cost bounded. Archived rows stay out of this quota but still count toward
/// `MAX_TOTAL_ITEMS`.
pub const MAX_ITEMS: usize = 500;

/// One top-level row plus a full set of direct children each: the whole-list
/// cap that create, import, restore and recurrence all share. Nesting deeper
/// stays bounded by this same total.
pub const MAX_TOTAL_ITEMS: usize = MAX_ITEMS * (MAX_CHILDREN + 1);

/// `char`-based (not byte) caps so CJK text counts the way the user sees it.
pub const MAX_TITLE_CHARS: usize = 200;

pub const MAX_NOTES_CHARS: usize = 2000;

pub const MAX_TAG_CHARS: usize = 24;

pub const MAX_TAGS: usize = 8;

pub const MAX_CHILDREN: usize = 100;

/// Deepest a single tree may go, counting the top-level item as level 1.
pub const MAX_DEPTH: usize = 5;

pub const MAX_PROGRESS_ENTRIES: usize = 200;

pub const MAX_PROGRESS_CHARS: usize = 500;

/// Highest stamp any released build has written (the 3.4.0 export used 5).
pub(super) const MAX_KNOWN_TODO_VERSION: u32 = 11;

/// Same bounds as `flowdesk_common::recurrence`; kept here for error text and
/// validation without exposing the common module through the public API.
pub(super) const MAX_REPEAT_INTERVAL: u32 = 99;
pub(super) const MAX_REPEAT_COUNT: u32 = 999;

/// Largest per-task early reminder, in seconds (one day). Shared by input
/// validation and by the repair of values an earlier build corrupted.
pub(super) const MAX_REMINDER_LEAD_SECONDS: u32 = 86_400;

pub(super) const ERR_EMPTY_TITLE: &str = "待办内容不能为空";

pub(super) const ERR_TITLE_TOO_LONG: &str = "待办内容最多 200 个字符";

pub(super) const ERR_FULL: &str = "活跃待办已达上限 500 条（归档待办不占此配额）";

pub(super) const ERR_MISSING_ID: &str = "待办不存在";

pub(super) const ERR_NOT_DONE: &str = "只有已完成的待办才能归档";

pub(super) const ERR_NOTES_TOO_LONG: &str = "备注最多 2000 个字符";

pub(super) const ERR_BAD_DATE: &str = "截止日期格式应为 YYYY-MM-DD";

pub(super) const ERR_BAD_PLANNED_DATE: &str = "计划日期格式应为 YYYY-MM-DD";

pub(super) const ERR_BAD_TIME: &str = "截止时间格式应为 HH:MM 或 HH:MM:SS";

pub(super) const ERR_TIME_NEEDS_DATE: &str = "截止时间必须配合截止日期";

pub(super) const ERR_BAD_PRIORITY: &str = "优先级必须是 0 到 3";

pub(super) const ERR_TOO_MANY_TAGS: &str = "标签最多 8 个";

pub(super) const ERR_TAG_TOO_LONG: &str = "单个标签最多 24 个字符";

pub(super) const ERR_MISSING_PARENT: &str = "父待办不存在";

/// A completed or archived row cannot take new children: an active child under
/// it would surface as a top-level row and turn into an orphan once the parent
/// is cleared.
pub(super) const ERR_FINISHED_PARENT: &str = "已完成或已归档的待办不能添加子项";

pub(super) const ERR_FINISHED_NEW_PARENT: &str = "已完成或已归档的待办不能作为父项";

pub(super) const ERR_TOO_DEEP: &str = "待办层级最多 5 层（含顶层）";

pub(super) const ERR_CYCLE: &str = "待办文件存在循环引用";

pub(super) const ERR_TOO_MANY_CHILDREN: &str = "同一父待办下最多 100 个子项";

pub(super) const ERR_PARENT_LOOP: &str = "不能把待办移到它自己或它的子项下";

pub(super) const ERR_REPEAT_CHILD: &str = "子项不支持独立重复规则";

pub(super) const ERR_REPEAT_NEEDS_DATE: &str = "重复任务必须有截止日期";

pub(super) const ERR_BAD_ORDER: &str = "子项顺序必须包含该父项下的全部子项，且不重复";

pub(super) const ERR_BAD_ROOT_ORDER: &str = "顶层顺序必须包含全部未完成顶层待办，且不重复";

pub(super) const ERR_EMPTY_PROGRESS: &str = "进展内容不能为空";

pub(super) const ERR_PROGRESS_TOO_LONG: &str = "进展内容最多 500 个字符";

pub(super) const ERR_TOO_MANY_PROGRESS: &str = "进展记录最多 200 条";

pub(super) const ERR_MISSING_PROGRESS: &str = "进展记录不存在";

/// The on-disk file could not be safely read. Until the user explicitly imports
/// a replacement, every mutation is refused so a future version or damaged file
/// is never overwritten with a list this build invented.
pub(super) const ERR_READ_ONLY: &str = "待办文件无法读取，为了保护原有数据已暂停写入；请导入备份后再继续";
