use super::*;

/// Quarantine a file that failed to parse or normalize, logging the original
/// path and the preserved copy, and report the load outcome for `health()`.
pub(super) fn quarantine_failure(
    file: &Path,
    reason: &str,
) -> (Vec<MeetingItem>, bool, Option<String>, Option<String>) {
    let quarantined_to = quarantine(file).map(|path| path.display().to_string());
    match &quarantined_to {
        Some(path) => crate::twarn!(
            "meeting",
            "meetings.json 加载失败（{}），原路径 {} 已隔离到 {}",
            reason,
            file.display(),
            path
        ),
        None => crate::twarn!(
            "meeting",
            "meetings.json 加载失败（{}），原路径 {} 无法改名保留，已暂停写入",
            reason,
            file.display()
        ),
    }
    let read_only = quarantined_to.is_none();
    let message = if read_only {
        format!("会议文件内容无效（{reason}），且原文件无法改名保留，已暂停写入")
    } else {
        format!("会议文件内容无效（{reason}），损坏内容已改名保留")
    };
    (Vec::new(), read_only, Some(message), quarantined_to)
}

impl MeetingStore {
    /// Missing file = empty writable list. Corrupt content is moved aside to
    /// `meetings.json.bad`; if it cannot be preserved, or the file is from a
    /// newer schema or cannot be read, the store stays read-only.
    pub fn load(file: PathBuf) -> Self {
        Self::load_at(file, Local::now().date_naive())
    }

    /// `load` with an explicit "today" so legacy migration targets are
    /// deterministic in tests.
    pub(super) fn load_at(file: PathBuf, today: NaiveDate) -> Self {
        let (items, read_only, load_error, quarantined_to) =
            match fs::read_to_string(&file) {
                Ok(text) => match serde_json::from_str::<MeetingFileHeader>(&text) {
                    Ok(header) if (1..=MEETING_SCHEMA_VERSION).contains(&header.version) => {
                        match serde_json::from_str::<MeetingFileIn>(&text) {
                            Ok(parsed) => {
                                match normalize_stored_items(&parsed.items, parsed.version, today)
                                {
                                    Ok(normalized) => (normalized, false, None, None),
                                    Err(error) => quarantine_failure(&file, &error),
                                }
                            }
                            Err(error) => {
                                quarantine_failure(&file, &error.to_string())
                            }
                        }
                    }
                    Ok(header) => {
                        let message = format!(
                            "meetings.json 版本 {} 不受支持（本程序支持 1–{}）",
                            header.version,
                            MEETING_SCHEMA_VERSION
                        );
                        crate::twarn!(
                            "meeting",
                            "{}（原路径 {}），已跳过读取且暂停写入",
                            message,
                            file.display()
                        );
                        (Vec::new(), true, Some(message), None)
                    }
                    Err(error) => quarantine_failure(&file, &error.to_string()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    (Vec::new(), false, None, None)
                }
                Err(error) => {
                    let message = format!(
                        "会议文件无法读取（{}），已暂停写入以保护原文件",
                        error
                    );
                    crate::twarn!(
                        "meeting",
                        "meetings.json 无法读取（{}），原路径 {}，已跳过读取且暂停写入",
                        error,
                        file.display()
                    );
                    (Vec::new(), true, Some(message), None)
                }
            };
        Self {
            file,
            items: Mutex::new(items),
            seq: AtomicU64::new(0),
            changed: watch::channel(0u64).0,
            read_only: AtomicBool::new(read_only),
            load_error: Mutex::new(load_error),
            quarantined_to: Mutex::new(quarantined_to),
        }
    }

    /// Store health for the UI: read-only lock and load/quarantine diagnostics.
    pub fn health(&self) -> StoreHealth {
        StoreHealth {
            path: self.file.display().to_string(),
            read_only: self.read_only.load(Ordering::SeqCst),
            load_error: self.load_error.lock().clone(),
            quarantined_to: self.quarantined_to.lock().clone(),
        }
    }

    fn check_writable(&self) -> Result<(), String> {
        if self.read_only.load(Ordering::SeqCst) {
            Err(ERR_READ_ONLY.to_string())
        } else {
            Ok(())
        }
    }

    /// Return a deterministic copy sorted by start date, start time, then title.
    pub fn list(&self) -> Vec<MeetingItem> {
        let mut items = self.items.lock().clone();
        sort_items(&mut items);
        items
    }

    pub fn create(&self, input: MeetingInput) -> Result<MeetingItem, String> {
        self.check_writable()?;
        let clean = clean_series_input(&input)?;
        // Validated for wire symmetry, but creation content always belongs to
        // the first real occurrence so no hidden record can be invented on a
        // date the series never produces.
        let _ = clean_occurrence_date(input.occurrence_date.as_deref())?;
        let content = match input.occurrence.as_ref() {
            Some(occurrence) => Some(apply_occurrence(None, occurrence)?),
            None => None,
        };
        let first_date = first_occurrence_date(&clean)?;
        let mut occurrences = BTreeMap::new();
        if let Some(content) = content {
            if !content.is_empty() {
                occurrences.insert(first_date, content);
            }
        }
        let mut items = self.items.lock();
        if items.len() >= MAX_MEETINGS {
            return Err(ERR_FULL.to_string());
        }
        let now = Local::now();
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let stamp = now.to_rfc3339();
        let item = MeetingItem {
            id: format!("m{}-{}", now.timestamp_millis(), seq),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            reminder_lead_seconds: clean.reminder_lead_seconds,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            occurrences,
            created_at: stamp.clone(),
            updated_at: stamp,
        };
        let mut next = items.clone();
        next.push(item.clone());
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(item)
    }

    /// Replace one meeting's series fields and, when `occurrence` is supplied,
    /// the content of one occurrence, preserving the meeting id and creation
    /// time. Other occurrences keep their own content.
    pub fn update(&self, id: &str, input: MeetingInput) -> Result<MeetingItem, String> {
        self.check_writable()?;
        let clean = clean_series_input(&input)?;
        let requested_date = clean_occurrence_date(input.occurrence_date.as_deref())?;
        let first_date = first_occurrence_date(&clean)?;
        let mut items = self.items.lock();
        let index = items
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let old = &items[index];
        let old_repeat = old.repeat.as_str();
        let new_repeat = clean.repeat.as_str();
        // One-off meetings have a single occurrence: collapsing a series to a
        // one-off drops the other dates, and expanding a one-off seeds only the
        // first occurrence of the new series.
        let mut occurrences = if old_repeat == "none" || new_repeat == "none" {
            BTreeMap::new()
        } else {
            old.occurrences.clone()
        };
        let target_date = if new_repeat == "none" {
            clean.date.clone()
        } else if old_repeat == "none" {
            first_date
        } else {
            // Without an explicit occurrence date, recurring content belongs
            // to the first real occurrence, never to an anchor date that the
            // repeat rule does not produce. An explicit date is accepted when
            // it is a real occurrence of the new or old schedule, or already
            // holds a stored record (an orphan the user is editing/clearing);
            // arbitrary hidden records are rejected.
            match requested_date.clone() {
                Some(requested) => {
                    let old_clean = clean_series(
                        &old.title,
                        &old.date,
                        &old.start_time,
                        old.duration_minutes,
                        old.reminder_lead_seconds,
                        &old.repeat,
                        old.repeat_interval,
                        &old.repeat_weekdays,
                        old.repeat_until.as_deref(),
                    )
                    .ok();
                    let allowed = is_occurrence_date(&clean, &requested)
                        || old.occurrences.contains_key(&requested)
                        || old_clean
                            .as_ref()
                            .is_some_and(|spec| is_occurrence_date(spec, &requested));
                    if !allowed {
                        return Err(ERR_OCCURRENCE_OUT_OF_SERIES.to_string());
                    }
                    requested
                }
                None => first_date,
            }
        };
        // The stored record the edit applies to: a one-off's content moves
        // with the meeting, a recurring occurrence keeps its own record.
        let existing = if old_repeat == "none" {
            old.occurrences.get(&old.date)
        } else {
            old.occurrences.get(&target_date)
        };
        match input.occurrence.as_ref() {
            Some(occurrence) => {
                let content = apply_occurrence(existing, occurrence)?;
                if content.is_empty() {
                    occurrences.remove(&target_date);
                } else {
                    occurrences.insert(target_date, content);
                }
            }
            None => {
                // No occurrence payload: recurring occurrences stay untouched;
                // a one-off's content follows the meeting when it changes kind.
                if old_repeat == "none" {
                    if let Some(existing) = existing {
                        occurrences.insert(target_date, existing.clone());
                    }
                } else if new_repeat == "none" {
                    if let Some(existing) = old.occurrences.get(&clean.date) {
                        occurrences.insert(clean.date.clone(), existing.clone());
                    }
                }
            }
        }
        if occurrences.len() > MAX_OCCURRENCE_RECORDS {
            return Err(ERR_TOO_MANY_OCCURRENCES.to_string());
        }
        let updated = MeetingItem {
            id: old.id.clone(),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            reminder_lead_seconds: clean.reminder_lead_seconds,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            occurrences,
            created_at: old.created_at.clone(),
            updated_at: Local::now().to_rfc3339(),
        };
        let mut next = items.clone();
        next[index] = updated.clone();
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    /// Remove one meeting (its whole series when repeating). Returns 1.
    pub fn delete(&self, id: &str) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let before = items.len();
        let next: Vec<MeetingItem> = items.iter().filter(|item| item.id != id).cloned().collect();
        if next.len() == before {
            return Err(ERR_MISSING_ID.to_string());
        }
        self.commit(&mut items, next)?;
        Ok(1)
    }

    /// Persist first, then publish: a failed write leaves the previous list and
    /// file intact.
    fn commit(&self, items: &mut Vec<MeetingItem>, next: Vec<MeetingItem>) -> Result<(), String> {
        self.persist(&next)?;
        *items = next;
        self.changed.send_modify(|revision| *revision += 1);
        Ok(())
    }

    fn persist(&self, items: &[MeetingItem]) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = MeetingFileOut {
            version: MEETING_SCHEMA_VERSION,
            items,
        }
        .to_json()?;
        let tmp = sibling(&self.file, ".tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.file).map_err(|e| e.to_string())?;
        Ok(())
    }
}


/// Re-read `meetings.json` after an external atomic restore. Invalid content
/// leaves the live schedule untouched instead of quarantining a fresh file.
pub(super) fn reload_from_disk(store: &MeetingStore) -> Result<(), String> {
    let text = match fs::read_to_string(&store.file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    let header: MeetingFileHeader = serde_json::from_str(&text)
        .map_err(|_| "会议文件格式不正确".to_string())?;
    if !(1..=MEETING_SCHEMA_VERSION).contains(&header.version) {
        return Err(format!(
            "会议文件版本 {} 不受支持（本程序支持 1–{}）",
            header.version, MEETING_SCHEMA_VERSION
        ));
    }
    let parsed: MeetingFileIn =
        serde_json::from_str(&text).map_err(|_| "会议文件格式不正确".to_string())?;
    let next = normalize_stored_items(&parsed.items, parsed.version, Local::now().date_naive())?;
    let mut items = store.items.lock();
    *items = next;
    store.read_only.store(false, Ordering::SeqCst);
    *store.load_error.lock() = None;
    *store.quarantined_to.lock() = None;
    store.changed.send_modify(|revision| *revision += 1);
    Ok(())
}
