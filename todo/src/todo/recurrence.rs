use super::*;
use flowdesk_common::recurrence::{
    CatchUpPolicy, MonthlyMode, RecurrenceBasis, RecurrenceFrequency, RecurrenceRule,
};

/// Day-of-month anchor for a monthly series; other rules carry none.
pub(super) fn monthly_anchor(rule: &Option<String>, due_date: Option<&str>) -> Option<u32> {
    if rule.as_deref() != Some("monthly") {
        return None;
    }
    let date = due_date?;
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()
        .map(|d| d.day())
}

/// Legacy helper retained for existing call sites/tests. New generation goes
/// through `TodoItem`/`TodoRecurrenceTemplate` and the shared rule engine.
#[cfg(test)]
pub(super) fn next_occurrence(date: &str, rule: &str, anchor_day: Option<u32>) -> Option<String> {
    let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let frequency = RecurrenceFrequency::parse(rule)?;
    let mut recurrence = RecurrenceRule::new(frequency);
    recurrence.anchor_day = anchor_day;
    let next = recurrence.occurrence_on_or_after(d, d.succ_opt()?)?;
    Some(next.format("%Y-%m-%d").to_string())
}

fn parse_date(value: Option<&str>) -> Option<NaiveDate> {
    value.and_then(|raw| flowdesk_common::date::parse_canonical_date(raw))
}

impl TodoRecurrenceTemplate {
    pub(super) fn from_item(item: &TodoItem) -> Self {
        Self {
            title: item.title.clone(),
            notes: item.notes.clone(),
            due_time: item.due_time.clone(),
            duration_minutes: item.duration_minutes,
            reminder_lead_seconds: item.reminder_lead_seconds,
            priority: item.priority,
            tags: item.tags.clone(),
            manual_complete: item.manual_complete,
            repeat_rule: item.repeat_rule.clone(),
            repeat_interval: item.repeat_interval,
            repeat_weekdays: item.repeat_weekdays.clone(),
            recurrence_anchor_day: item.recurrence_anchor_day,
            repeat_month_mode: item.repeat_month_mode.clone(),
            repeat_month_nth: item.repeat_month_nth,
            repeat_month_weekday: item.repeat_month_weekday,
            repeat_basis: item.repeat_basis.clone(),
            repeat_catch_up: item.repeat_catch_up.clone(),
            repeat_until: item.repeat_until.clone(),
            repeat_count: item.repeat_count,
            repeat_paused: item.repeat_paused,
        }
    }

    /// Copy the series rule from the owning item while keeping any content
    /// snapshot (which may differ after a "this only" edit of the current row).
    pub(super) fn sync_rule_from_item(&mut self, item: &TodoItem) {
        self.repeat_rule = item.repeat_rule.clone();
        self.repeat_interval = item.repeat_interval;
        self.repeat_weekdays = item.repeat_weekdays.clone();
        self.recurrence_anchor_day = item.recurrence_anchor_day;
        self.repeat_month_mode = item.repeat_month_mode.clone();
        self.repeat_month_nth = item.repeat_month_nth;
        self.repeat_month_weekday = item.repeat_month_weekday;
        self.repeat_basis = item.repeat_basis.clone();
        self.repeat_catch_up = item.repeat_catch_up.clone();
        self.repeat_until = item.repeat_until.clone();
        self.repeat_count = item.repeat_count;
        self.repeat_paused = item.repeat_paused;
    }
}

/// Build the shared recurrence rule from an item's stored fields. Invalid or
/// legacy-partial values fall back to the defaults used before v11.
pub(super) fn recurrence_rule(item: &TodoItem) -> Option<RecurrenceRule> {
    let frequency = RecurrenceFrequency::parse(item.repeat_rule.as_deref()?)?;
    let mut rule = RecurrenceRule::new(frequency);
    rule.interval = if item.repeat_interval == 0 {
        1
    } else {
        item.repeat_interval
    };
    rule.weekdays = item.repeat_weekdays.clone();
    rule.month_mode = item
        .repeat_month_mode
        .as_deref()
        .and_then(MonthlyMode::parse)
        .unwrap_or(MonthlyMode::Day);
    rule.anchor_day = item.recurrence_anchor_day;
    rule.month_nth = item.repeat_month_nth;
    rule.month_weekday = item.repeat_month_weekday;
    rule.basis = item
        .repeat_basis
        .as_deref()
        .and_then(RecurrenceBasis::parse)
        .unwrap_or(RecurrenceBasis::Due);
    rule.catch_up = item
        .repeat_catch_up
        .as_deref()
        .and_then(CatchUpPolicy::parse)
        .unwrap_or(CatchUpPolicy::KeepAll);
    rule.until = item.repeat_until.clone();
    rule.count = item.repeat_count;
    rule.paused = item.repeat_paused;
    Some(rule)
}

/// Next occurrence date for `item` using its schedule cursor and local today.
pub(super) fn next_due_for_item(item: &TodoItem, today: NaiveDate) -> Option<NaiveDate> {
    let rule = recurrence_rule(item)?;
    let cursor = parse_date(
        item.recurrence_cursor_date
            .as_deref()
            .or(item.due_date.as_deref()),
    )?;
    let index = item.recurrence_index.unwrap_or(1).max(1);
    rule.next_occurrence(cursor, cursor, index, today)
}

/// Upcoming dates for the detail preview (up to three by default).
#[cfg(test)]
pub(super) fn item_preview_dates(item: &TodoItem, today: NaiveDate, limit: usize) -> Vec<String> {
    let Some(rule) = recurrence_rule(item) else {
        return Vec::new();
    };
    let anchor = parse_date(
        item.recurrence_cursor_date
            .as_deref()
            .or(item.due_date.as_deref()),
    )
    .or_else(|| parse_date(item.due_date.as_deref()));
    let Some(anchor) = anchor else {
        return Vec::new();
    };
    let current_due = parse_date(item.due_date.as_deref());
    let index = item.recurrence_index.unwrap_or(1).max(1);
    rule.preview_occurrences(anchor, current_due, index, today, limit)
        .into_iter()
        .map(|date| date.format("%Y-%m-%d").to_string())
        .collect()
}

fn clean_month_layout(
    mode: Option<&str>,
    nth: Option<u8>,
    weekday: Option<u8>,
    is_monthly: bool,
) -> Result<(Option<String>, Option<u8>, Option<u8>), String> {
    let raw = mode.map(str::trim).filter(|value| !value.is_empty());
    let parsed = match raw {
        None | Some("day") => MonthlyMode::Day,
        Some("nth_weekday") => MonthlyMode::NthWeekday,
        Some("last_day") => MonthlyMode::LastDay,
        Some(_) => return Err("每月重复方式只能是按日/第 N 个周几/最后一天".to_string()),
    };
    if !is_monthly && (parsed != MonthlyMode::Day || nth.is_some() || weekday.is_some()) {
        return Err("每月重复选项只能用于每月重复待办".to_string());
    }
    match parsed {
        MonthlyMode::Day => {
            if is_monthly && (nth.is_some() || weekday.is_some()) {
                return Err("按日重复不能同时设置第 N 个周几".to_string());
            }
            Ok((None, None, None))
        }
        MonthlyMode::LastDay => {
            if nth.is_some() || weekday.is_some() {
                return Err("最后一天重复不能同时设置第 N 个周几".to_string());
            }
            Ok((Some("last_day".to_string()), None, None))
        }
        MonthlyMode::NthWeekday => {
            let nth = nth.ok_or_else(|| "每月第 N 个周几需要设置序号和星期".to_string())?;
            let weekday =
                weekday.ok_or_else(|| "每月第 N 个周几需要设置序号和星期".to_string())?;
            if !(1..=5).contains(&nth) {
                return Err("每月第 N 个周几的序号必须是 1 到 5".to_string());
            }
            if !(1..=7).contains(&weekday) {
                return Err("每月第 N 个周几的星期必须是周一到周日".to_string());
            }
            Ok((Some("nth_weekday".to_string()), Some(nth), Some(weekday)))
        }
    }
}

fn clean_basis(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("due") => Ok(None),
        Some("completion") => Ok(Some("completion".to_string())),
        Some(_) => Err("重复基准只能是按截止日期或按完成日".to_string()),
    }
}

fn clean_catch_up(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("keep_all") => Ok(None),
        Some("latest_only") => Ok(Some("latest_only".to_string())),
        Some("wait_done") => Ok(Some("wait_done".to_string())),
        Some(_) => Err("落后策略只能是保留全部、只保留最新或等完成再做".to_string()),
    }
}

fn clean_until(value: Option<&str>, due_date: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if flowdesk_common::date::parse_canonical_date(raw).is_none() {
        return Err("结束日期格式应为 YYYY-MM-DD".to_string());
    }
    if let Some(due) = due_date {
        if raw < due {
            return Err("结束日期不能早于截止日期".to_string());
        }
    }
    Ok(Some(raw.to_string()))
}

fn clean_repeat_count(value: Option<u32>) -> Result<Option<u32>, String> {
    match value {
        None => Ok(None),
        Some(count) if (1..=MAX_REPEAT_COUNT).contains(&count) => Ok(Some(count)),
        Some(_) => Err("重复次数必须是 1 到 999 的整数".to_string()),
    }
}

fn clean_interval(value: u32) -> Result<u32, String> {
    if (1..=MAX_REPEAT_INTERVAL).contains(&value) {
        Ok(value)
    } else {
        Err("重复间隔必须是 1 到 99 的整数".to_string())
    }
}

/// Normalize and validate every v11 recurrence field on an item. Also keeps
/// the nested series template's rule in sync and seeds missing series identity
/// for legacy repeating rows. Non-repeating rows clear all recurrence state.
pub(super) fn clean_recurrence_fields(item: &mut TodoItem) -> Result<(), String> {
    if item.repeat_rule.is_none() {
        item.recurrence_anchor_day = None;
        item.repeat_interval = 1;
        item.repeat_weekdays.clear();
        item.repeat_month_mode = None;
        item.repeat_month_nth = None;
        item.repeat_month_weekday = None;
        item.repeat_basis = None;
        item.repeat_catch_up = None;
        item.repeat_until = None;
        item.repeat_count = None;
        item.repeat_paused = false;
        item.recurrence_series_id = None;
        item.recurrence_index = None;
        item.recurrence_cursor_date = None;
        item.recurrence_template = None;
        return Ok(());
    }
    let rule = item.repeat_rule.as_deref().unwrap_or_default().to_string();
    let is_monthly = rule == "monthly";
    let is_weekly = rule == "weekly";
    item.repeat_interval = clean_interval(item.repeat_interval)?;

    if item.repeat_weekdays.iter().any(|day| !(1..=7).contains(day)) {
        return Err("每周重复日期必须是周一到周日".to_string());
    }
    if is_weekly {
        item.repeat_weekdays.sort_unstable();
        item.repeat_weekdays.dedup();
    } else if !item.repeat_weekdays.is_empty() {
        return Err("每周重复日期只能用于每周重复待办".to_string());
    }

    let (month_mode, month_nth, month_weekday) = clean_month_layout(
        item.repeat_month_mode.as_deref(),
        item.repeat_month_nth,
        item.repeat_month_weekday,
        is_monthly,
    )?;
    item.repeat_month_mode = month_mode;
    item.repeat_month_nth = month_nth;
    item.repeat_month_weekday = month_weekday;

    match item.repeat_month_mode.as_deref() {
        Some("nth_weekday") | Some("last_day") => {
            if item.recurrence_anchor_day.is_some() {
                return Err("按第 N 个周几或最后一天重复时不能设置锚点日期".to_string());
            }
        }
        _ => {
            if let Some(day) = item.recurrence_anchor_day {
                if !(1..=31).contains(&day) {
                    return Err("重复锚点日期无效".to_string());
                }
                if !is_monthly || item.due_date.is_none() {
                    return Err("重复锚点只能用于有截止日期的每月重复待办".to_string());
                }
            } else if is_monthly && item.due_date.is_some() {
                item.recurrence_anchor_day = monthly_anchor(&item.repeat_rule, item.due_date.as_deref());
            }
        }
    }

    item.repeat_basis = clean_basis(item.repeat_basis.as_deref())?;
    item.repeat_catch_up = clean_catch_up(item.repeat_catch_up.as_deref())?;
    item.repeat_until = clean_until(item.repeat_until.as_deref(), item.due_date.as_deref())?;
    item.repeat_count = clean_repeat_count(item.repeat_count)?;

    let series_id = item
        .recurrence_series_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| item.id.clone());
    item.recurrence_series_id = Some(series_id);
    let index = item.recurrence_index.unwrap_or(1);
    if !(1..=MAX_REPEAT_COUNT).contains(&index) {
        return Err("重复系列序号无效".to_string());
    }
    item.recurrence_index = Some(index);
    let cursor = match item
        .recurrence_cursor_date
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(raw) => {
            if flowdesk_common::date::parse_canonical_date(raw).is_none() {
                return Err("重复计划日期格式应为 YYYY-MM-DD".to_string());
            }
            raw.to_string()
        }
        None => item
            .due_date
            .clone()
            .ok_or_else(|| "重复任务必须有截止日期".to_string())?,
    };
    item.recurrence_cursor_date = Some(cursor);

    let mut template = item.recurrence_template.take();
    if let Some(template) = template.as_mut() {
        clean_template_content(template, item.due_date.as_deref())?;
        template.sync_rule_from_item(item);
    }
    item.recurrence_template = Some(template.unwrap_or_else(|| TodoRecurrenceTemplate::from_item(item)));
    Ok(())
}

/// Validate and normalize the content snapshot of a series template. Rule
/// fields are always synchronised from the owning item afterwards.
pub(super) fn clean_template_content(
    template: &mut TodoRecurrenceTemplate,
    due_date: Option<&str>,
) -> Result<(), String> {
    template.title = clean_title(&template.title)?;
    template.notes = clean_notes(&template.notes)?;
    template.tags = clean_tags(std::mem::take(&mut template.tags))?;
    check_priority(template.priority)?;
    template.duration_minutes = clean_duration(template.duration_minutes)?;
    template.reminder_lead_seconds = clean_reminder_lead(template.reminder_lead_seconds)?;
    template.due_time = clean_due_time(template.due_time.as_deref(), due_date)?;
    Ok(())
}

/// Build the next occurrence from the root's series template snapshot.
pub(super) fn build_generated_occurrence(
    root: &TodoItem,
    next_date: &str,
    next_index: u32,
    id: String,
    now: &str,
) -> TodoItem {
    let template = root
        .recurrence_template
        .clone()
        .unwrap_or_else(|| TodoRecurrenceTemplate::from_item(root));
    let series_id = root
        .recurrence_series_id
        .clone()
        .unwrap_or_else(|| root.id.clone());
    TodoItem {
        id,
        title: template.title.clone(),
        notes: template.notes.clone(),
        done: false,
        archived: false,
        created_at: now.to_string(),
        done_at: None,
        due_date: Some(next_date.to_string()),
        due_time: template.due_time.clone(),
        planned_date: None,
        repeat_rule: template.repeat_rule.clone(),
        recurrence_anchor_day: template.recurrence_anchor_day,
        repeat_interval: template.repeat_interval,
        repeat_weekdays: template.repeat_weekdays.clone(),
        repeat_month_mode: template.repeat_month_mode.clone(),
        repeat_month_nth: template.repeat_month_nth,
        repeat_month_weekday: template.repeat_month_weekday,
        repeat_basis: template.repeat_basis.clone(),
        repeat_catch_up: template.repeat_catch_up.clone(),
        repeat_until: template.repeat_until.clone(),
        repeat_count: template.repeat_count,
        repeat_paused: template.repeat_paused,
        recurrence_series_id: Some(series_id),
        recurrence_index: Some(next_index),
        recurrence_cursor_date: Some(next_date.to_string()),
        recurrence_template: Some(template.clone()),
        duration_minutes: template.duration_minutes,
        reminder_lead_seconds: template.reminder_lead_seconds,
        priority: template.priority,
        tags: template.tags.clone(),
        parent_id: None,
        sort_order: None,
        manual_complete: template.manual_complete,
        progress: Vec::new(),
    }
}

/// Copy series-level fields from `source` onto an existing pending future
/// occurrence without touching its identity, schedule date, done/created time
/// or progress.
pub(super) fn apply_series_fields(target: &mut TodoItem, source: &TodoItem) {
    let template = source
        .recurrence_template
        .clone()
        .unwrap_or_else(|| TodoRecurrenceTemplate::from_item(source));
    target.title = template.title.clone();
    target.notes = template.notes.clone();
    target.due_time = template.due_time.clone();
    target.duration_minutes = template.duration_minutes;
    target.reminder_lead_seconds = template.reminder_lead_seconds;
    target.priority = template.priority;
    target.tags = template.tags.clone();
    target.manual_complete = template.manual_complete;
    target.repeat_rule = source.repeat_rule.clone();
    target.recurrence_anchor_day = source.recurrence_anchor_day;
    target.repeat_interval = source.repeat_interval;
    target.repeat_weekdays = source.repeat_weekdays.clone();
    target.repeat_month_mode = source.repeat_month_mode.clone();
    target.repeat_month_nth = source.repeat_month_nth;
    target.repeat_month_weekday = source.repeat_month_weekday;
    target.repeat_basis = source.repeat_basis.clone();
    target.repeat_catch_up = source.repeat_catch_up.clone();
    target.repeat_until = source.repeat_until.clone();
    target.repeat_count = source.repeat_count;
    target.repeat_paused = source.repeat_paused;
    target.recurrence_template = Some(template);
}
