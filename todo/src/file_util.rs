use std::fs;
use std::path::{Path, PathBuf};

/// Append a suffix to the full file name so siblings sit next to the source.
pub(crate) fn sibling(file: &Path, suffix: &str) -> PathBuf {
    let mut raw = file.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

/// Move corrupt content aside without clobbering an earlier `.bad` copy,
/// returning where the bad bytes were preserved. A failed rename leaves the
/// original in place, so load stays read-only and a later save cannot overwrite
/// it.
pub(crate) fn quarantine(file: &Path) -> Option<PathBuf> {
    let first = sibling(file, ".bad");
    if !first.exists() {
        return fs::rename(file, &first).ok().map(|()| first);
    }
    if first.is_dir() {
        // Preserve the historical safety contract: a directory occupying the
        // quarantine name is not skip-able corruption storage.
        return None;
    }
    for index in 1..=999u32 {
        let candidate = sibling(file, &format!(".bad.{index}"));
        if !candidate.exists() {
            return fs::rename(file, &candidate).ok().map(|()| candidate);
        }
    }
    None
}
