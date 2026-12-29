use super::*;

#[derive(Deserialize)]
pub(super) struct TodoFileIn {
    pub(super) version: u32,
    #[serde(default)]
    pub(super) items: Vec<TodoItem>,
}

/// Same shape for writing. Borrowing the items avoids cloning the whole list
/// into a throwaway payload on every save.
#[derive(Serialize)]
pub(super) struct TodoFileOut<'a> {
    pub(super) version: u32,
    pub(super) items: &'a [TodoItem],
}

impl TodoFileOut<'_> {
pub(super)     fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// Compact on-disk form: the same fields without pretty indentation.
pub(super)     fn to_compact_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

pub(super) fn sibling(file: &Path, suffix: &str) -> PathBuf {
    let mut raw = file.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

/// Rename an unreadable `todos.json` aside before a read-only snapshot restore
/// writes over it. A missing file has nothing to preserve; a failed rename
/// aborts the restore before the file is touched. Existing backups are never
/// overwritten: `.restore-backup` gets a numeric suffix when already present.
pub(super) fn backup_unreadable_file(file: &Path) -> Result<Option<PathBuf>, String> {
    let mut candidate = sibling(file, ".restore-backup");
    let mut seq = 1u32;
    while fs::symlink_metadata(&candidate).is_ok() {
        candidate = sibling(file, &format!(".restore-backup.{seq}"));
        seq += 1;
    }
    match fs::rename(file, &candidate) {
        Ok(()) => Ok(Some(candidate)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Move a corrupt file aside, returning where the bad bytes were preserved.
/// A failed rename means the original still sits at `file`; load must stay
/// read-only so a later save cannot replace it.
pub(super) fn quarantine(file: &Path) -> Option<PathBuf> {
    // A rename can fail (locked file, read-only volume); the caller keeps going
    // with an empty list either way, but refuses to write if it failed.
    let bad = sibling(file, ".bad");
    if fs::rename(file, &bad).is_ok() {
        Some(bad)
    } else {
        None
    }
}
