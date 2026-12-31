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
