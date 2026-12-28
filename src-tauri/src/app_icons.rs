//! Resolve display icons for foreground apps by extracting the executable's
//! shell icon and encoding it as a PNG data URL. Only currently-running
//! processes can be freshly resolved: the database stores exe basenames,
//! never full paths (reading or persisting paths would widen the privacy
//! surface). Apps that are not running, or whose icon extraction fails,
//! return None and the frontend keeps its letter avatar.
//!
//! Persistent storage is a plain PNG cache directory (`<data_dir>/icons/`,
//! one `<sanitized exe>-<hash>.png` per app), deliberately NOT the database:
//! icons are regenerated content with no query semantics, both DB backends
//! (SQLite + encrypted MongoDB) would need parallel implementations, and
//! every backup/export would carry megabytes of re-derivable data. The
//! directory doubles as the invalidation switch — delete it and every icon
//! re-resolves. Lookup order per exe name: running process (source of truth,
//! always re-extracted so a changed icon self-heals; the result back-fills
//! both layers) -> this-run memory -> disk cache (the only way an icon
//! exists for a not-running app). Unresolved names are remembered in a short
//! negative cache so a report containing a closed app does not re-enumerate
//! every process and probe the disk on every refresh; once the TTL expires
//! (or the memory cache is cleared), the next refresh retries so an app
//! launched later still picks up its icon without restarting FlowDesk.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Extracted icons are displayed at 26 CSS px; 48 device px keeps them crisp
/// on 2x displays without extracting the (much larger) 256px variant.
const ICON_SIZE: i32 = 48;

/// Anything larger cannot be one of our 48px PNGs; a corrupt or planted
/// oversize file is dropped instead of being decoded on every refresh.
const MAX_CACHE_FILE_BYTES: usize = 512 * 1024;

const DATA_URL_PREFIX: &str = "data:image/png;base64,";
const MAX_MEMORY_ICONS: usize = 256;
const MAX_MEMORY_ICON_BYTES: usize = 2 * 1024 * 1024;
/// How long an app that could not be resolved is skipped before process
/// enumeration and disk lookup are retried for it.
const UNRESOLVED_TTL_MS: u64 = 15_000;
/// Upper bound on remembered unresolved app names.
const MAX_UNRESOLVED_ENTRIES: usize = 1024;

struct CachedIcon {
    url: String,
    touched: u64,
}

/// Count and byte limits also cover unexpectedly large executable names/icons.
/// A small bounded map makes finding the least recently used entry inexpensive.
struct MemoryIconCache {
    entries: HashMap<String, CachedIcon>,
    /// Unresolved exe names -> monotonic-millisecond expiry (see
    /// `UNRESOLVED_TTL_MS`). Cleared with the cache and tied to `generation`.
    unresolved: HashMap<String, u64>,
    bytes: usize,
    clock: u64,
    generation: u64,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for MemoryIconCache {
    fn default() -> Self {
        Self::with_limits(MAX_MEMORY_ICONS, MAX_MEMORY_ICON_BYTES)
    }
}

impl MemoryIconCache {
    fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            unresolved: HashMap::new(),
            bytes: 0,
            clock: 0,
            generation: 0,
            max_entries,
            max_bytes,
        }
    }

    fn get(&mut self, name: &str) -> Option<&String> {
        let entry = self.entries.get_mut(name)?;
        self.clock = self.clock.wrapping_add(1);
        entry.touched = self.clock;
        Some(&entry.url)
    }

    fn insert(&mut self, name: String, url: String) {
        let bytes = name.len().saturating_add(url.len());
        if self.max_entries == 0 || bytes > self.max_bytes {
            return;
        }
        if let Some(old) = self.entries.remove(&name) {
            self.bytes -= name.len() + old.url.len();
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(
            name,
            CachedIcon {
                url,
                touched: self.clock,
            },
        );
        self.bytes += bytes;
        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, icon)| icon.touched)
                .map(|(name, _)| name.clone());
            let Some(oldest) = oldest else { break };
            let old = self.entries.remove(&oldest).unwrap();
            self.bytes -= oldest.len() + old.url.len();
        }
    }

    fn insert_for_generation(&mut self, generation: u64, name: String, url: String) {
        if self.generation == generation {
            self.unresolved.remove(&name);
            self.insert(name, url);
        }
    }

    /// True while `name` is negatively cached and its TTL has not elapsed.
    /// Expired entries are dropped on read so a retry can happen immediately.
    fn is_unresolved_recently(&mut self, name: &str, now_ms: u64) -> bool {
        if let Some(&expires_at) = self.unresolved.get(name) {
            if now_ms < expires_at {
                return true;
            }
        }
        self.unresolved.remove(name);
        false
    }

    fn note_unresolved(&mut self, generation: u64, name: String, now_ms: u64) {
        if self.generation != generation {
            return;
        }
        if self.unresolved.len() >= MAX_UNRESOLVED_ENTRIES && !self.unresolved.contains_key(&name)
        {
            self.unresolved.retain(|_, expires_at| *expires_at > now_ms);
            if self.unresolved.len() >= MAX_UNRESOLVED_ENTRIES {
                self.unresolved.clear();
            }
        }
        self.unresolved
            .insert(name, now_ms.saturating_add(UNRESOLVED_TTL_MS));
    }

    fn clear(&mut self) {
        self.entries = HashMap::new();
        self.unresolved = HashMap::new();
        self.bytes = 0;
        self.clock = 0;
        self.generation = self.generation.wrapping_add(1);
    }

    #[cfg(test)]
    fn contains_key(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }
}

/// Process-memory layer: a hit means the icon was freshly extracted (or disk
/// loaded) in this run, so later refreshes skip both process enumeration and
/// disk reads for that exe.
static ICON_CACHE: OnceLock<Mutex<MemoryIconCache>> = OnceLock::new();

fn cache() -> &'static Mutex<MemoryIconCache> {
    ICON_CACHE.get_or_init(|| Mutex::new(MemoryIconCache::default()))
}

/// Release the process-memory layer when the last WebView closes. The disk
/// layer remains available on reopening; in-flight requests cannot refill it.
pub fn clear_memory_cache() {
    if let Some(cache) = ICON_CACHE.get() {
        cache.lock().unwrap().clear();
    }
}

/// Uniqueness for temp files during atomic cache writes; concurrent callers
/// for the same exe must not overwrite each other's temp file.
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// PNG data URLs for every app in `apps` that can be resolved, keyed by
/// lowercase exe name; an absent name means "no icon available".
///
/// One process snapshot serves the whole batch. Resolving each app on its own
/// re-enumerates every running process — about 11 ms with a few hundred
/// processes — once per unresolved app, on every report refresh.
pub fn resolve_many(apps: &[String], cache_dir: Option<&Path>) -> HashMap<String, String> {
    resolve_many_with(
        apps,
        cache_dir,
        monotonic_millis(),
        running_process_paths,
        |key| read_disk_cache(cache_dir, key),
    )
}

/// Monotonic millisecond clock used only for the unresolved-name TTL.
fn monotonic_millis() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// Core of `resolve_many` with an injectable clock, process enumerator and disk
/// reader so the negative-cache TTL can be tested without sleeping or touching
/// the real process table.
fn resolve_many_with<E, R>(
    apps: &[String],
    cache_dir: Option<&Path>,
    now_ms: u64,
    enumerate: E,
    mut read_cache: R,
) -> HashMap<String, String>
where
    E: FnOnce(&[String]) -> HashMap<String, String>,
    R: FnMut(&str) -> Option<String>,
{
    let mut resolved = HashMap::new();
    let mut wanted: Vec<String> = Vec::new();
    let generation = {
        let mut memory = cache().lock().unwrap();
        for app in apps {
            if app.is_empty() {
                continue;
            }
            let key = app.to_ascii_lowercase();
            let cached = memory.get(&key).cloned();
            if let Some(hit) = cached {
                resolved.insert(key, hit);
            } else if !memory.is_unresolved_recently(&key, now_ms) {
                wanted.push(key);
            }
        }
        memory.generation
    };
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        return resolved;
    }
    let running = enumerate(&wanted);
    for key in wanted {
        let url = match running.get(&key) {
            Some(path) => extract_icon_data_url(path).inspect(|url| {
                write_disk_cache(cache_dir, &key, url);
            }),
            // Not running: the disk cache is the only way an icon exists at all.
            None => read_cache(&key),
        };
        match url {
            Some(url) => {
                cache()
                    .lock()
                    .unwrap()
                    .insert_for_generation(generation, key.clone(), url.clone());
                resolved.insert(key, url);
            }
            None => {
                cache()
                    .lock()
                    .unwrap()
                    .note_unresolved(generation, key, now_ms);
            }
        }
    }
    resolved
}

/// PNG data URL for one app's icon, or None when unavailable. The app itself
/// resolves in batches through `resolve_many`; this single-name form exists
/// for the tests.
#[cfg(test)]
pub fn resolve(app: &str, cache_dir: Option<&Path>) -> Option<String> {
    resolve_many(&[app.to_string()], cache_dir).remove(&app.to_ascii_lowercase())
}

/// Map an exe name to a safe, stable cache-file stem inside `cache_dir`
/// (callers always append `.png`). Only `[A-Za-z0-9._-]` survive (the rest
/// becomes `_`), a Windows reserved device stem is escaped, everything is
/// truncated (MAX_STEM_CHARS) to stay within the NTFS 255-char component
/// limit, and a hash of the original name is appended so two exes that
/// sanitize identically (e.g. two differently-named CJK exes, or one
/// truncated name) never alias one file. The hash suffix also means the
/// component can never be exactly "." or "..".
fn cache_file_stem(exe_name: &str) -> Option<String> {
    const WINDOWS_RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    const MAX_STEM_CHARS: usize = 80;
    let sanitized: String = exe_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        return None;
    }
    let base = sanitized.split('.').next().unwrap_or_default();
    let stem = if WINDOWS_RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(base))
    {
        format!("_{sanitized}")
    } else {
        sanitized
    };
    let stem: String = stem.chars().take(MAX_STEM_CHARS).collect();
    Some(format!("{stem}-{:08x}", fnv1a(exe_name)))
}

/// 32-bit FNV-1a: dependency-free hash keeping distinct exe names on
/// distinct cache files even when sanitization collides.
fn fnv1a(text: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn cache_path(cache_dir: &Path, exe_name: &str) -> Option<PathBuf> {
    Some(cache_dir.join(format!("{}.png", cache_file_stem(exe_name)?)))
}

fn read_disk_cache(cache_dir: Option<&Path>, exe_name: &str) -> Option<String> {
    use std::io::Read;
    let path = cache_dir.and_then(|dir| cache_path(dir, exe_name))?;
    // Check the size before reading so a planted or corrupt huge file is
    // rejected without loading it into memory; the bounded read also guards
    // against the file growing between the metadata check and the read.
    if std::fs::metadata(&path).ok()?.len() > MAX_CACHE_FILE_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    let mut file = std::fs::File::open(&path)
        .ok()?
        .take((MAX_CACHE_FILE_BYTES + 1) as u64);
    file.read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_CACHE_FILE_BYTES {
        return None;
    }
    // Decode validates the file is a real PNG: a corrupt or hand-edited
    // cache file must be ignored, not served to the UI.
    data_url_from_png_bytes(&bytes)
}

/// Publish one cached icon atomically: write the temp file, then rename it
/// over the target. Any failure removes the temp file so nothing is left
/// behind, and an existing cache file is never truncated.
fn publish_cache_file(tmp: &Path, path: &Path, png: &[u8]) {
    if std::fs::write(tmp, png).is_err() {
        let _ = std::fs::remove_file(tmp);
        return;
    }
    if std::fs::rename(tmp, path).is_err() {
        let _ = std::fs::remove_file(tmp);
    }
}

fn write_disk_cache(cache_dir: Option<&Path>, exe_name: &str, url: &str) {
    let Some(dir) = cache_dir else { return };
    let Some(path) = cache_path(dir, exe_name) else {
        return;
    };
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let Some(png) = png_bytes_from_data_url(url) else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Atomic publish: readers only ever see a complete PNG, and a crash
    // mid-write leaves a stray temp file instead of a truncated icon.
    let tmp = dir.join(format!(
        "{name}.tmp{}",
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    publish_cache_file(&tmp, &path, &png);
}

fn data_url_from_png_bytes(bytes: &[u8]) -> Option<String> {
    use base64::Engine;
    image::load_from_memory(bytes).ok()?;
    Some(format!(
        "{DATA_URL_PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn png_bytes_from_data_url(url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let b64 = url.strip_prefix(DATA_URL_PREFIX)?;
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

/// Enumerate running processes once and return the full image path of the
/// first process whose executable name matches each wanted name
/// (case-insensitively). Wanted names that are not running are absent.
fn running_process_paths(wanted: &[String]) -> HashMap<String, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut found: HashMap<String, String> = HashMap::new();
    if wanted.is_empty() {
        return found;
    }
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return found;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    unsafe {
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name = String::from_utf16_lossy(&entry.szExeFile);
                let name = name.trim_end_matches('\0').to_ascii_lowercase();
                if wanted.binary_search(&name).is_ok() && !found.contains_key(&name) {
                    if let Some(path) = query_image_path(entry.th32ProcessID) {
                        found.insert(name, path);
                    }
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    found
}

/// Query the full image path of a process. `PROCESS_QUERY_LIMITED_INFORMATION`
/// is enough for QueryFullProcessImageNameW and does not fail for elevated
/// processes, so UWP/terminal-admin windows still resolve.
unsafe fn query_image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
    CloseHandle(handle);
    if ok != 0 && size > 0 {
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    } else {
        None
    }
}

/// Extract the executable's shell icon at ICON_SIZE and encode it as a PNG
/// data URL (`data:image/png;base64,...`) ready for <img src>.
fn extract_icon_data_url(exe_path: &str) -> Option<String> {
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO,
        BITMAPINFOHEADER, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::Shell::SHDefExtractIconW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hicon: HICON = std::ptr::null_mut();
    let ok = unsafe {
        SHDefExtractIconW(
            wide.as_ptr(),
            0,
            0,
            &mut hicon,
            std::ptr::null_mut(),
            ICON_SIZE as u32,
        )
    };
    if ok != 0 || hicon.is_null() {
        return None;
    }
    let result = (|| {
        let mut info: ICONINFO = unsafe { std::mem::zeroed() };
        if unsafe { GetIconInfo(hicon, &mut info) } == 0 {
            return None;
        }
        let drop_bitmaps = || unsafe {
            if !info.hbmColor.is_null() {
                DeleteObject(info.hbmColor);
            }
            if !info.hbmMask.is_null() {
                DeleteObject(info.hbmMask);
            }
        };
        // Monochrome icons have no color bitmap; nothing useful to show.
        if info.hbmColor.is_null() {
            drop_bitmaps();
            return None;
        }
        // Read the color bitmap as 32-bit top-down BGRA. Every early return
        // below must release both DCs; a guard avoids leaking a screen DC when
        // CreateCompatibleDC or GetDIBits fails.
        struct DcGuard {
            hdc: windows_sys::Win32::Graphics::Gdi::HDC,
            screen: windows_sys::Win32::Graphics::Gdi::HDC,
        }
        impl Drop for DcGuard {
            fn drop(&mut self) {
                unsafe {
                    if !self.hdc.is_null() {
                        DeleteDC(self.hdc);
                    }
                    if !self.screen.is_null() {
                        ReleaseDC(std::ptr::null_mut(), self.screen);
                    }
                }
            }
        }
        let screen = unsafe { GetDC(std::ptr::null_mut()) };
        if screen.is_null() {
            drop_bitmaps();
            return None;
        }
        let dcs = DcGuard {
            hdc: unsafe { CreateCompatibleDC(screen) },
            screen,
        };
        if dcs.hdc.is_null() {
            drop_bitmaps();
            return None;
        }
        let mut pixels = vec![0u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: ICON_SIZE,
                biHeight: -ICON_SIZE, // negative = top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0, // BI_RGB
                ..unsafe { std::mem::zeroed() }
            },
            ..unsafe { std::mem::zeroed() }
        };
        let got = unsafe {
            GetDIBits(
                dcs.hdc,
                info.hbmColor,
                0,
                ICON_SIZE as u32,
                pixels.as_mut_ptr().cast(),
                &mut bi,
                DIB_RGB_COLORS,
            )
        };
        drop(dcs);
        drop_bitmaps();
        if got == 0 {
            return None;
        }
        // GDI delivers BGRA; PNG wants RGBA.
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        encode_png_data_url(&pixels, ICON_SIZE as u32, ICON_SIZE as u32)
    })();
    unsafe { DestroyIcon(hicon) };
    result
}

fn encode_png_data_url(rgba: &[u8], width: u32, height: u32) -> Option<String> {
    use base64::Engine;
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())?;
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(format!(
        "{DATA_URL_PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(png.into_inner())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that read or clear the process-global memory cache run serially so
    /// one test's `clear_memory_cache()` cannot invalidate another's TTL check.
    static CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn memory_cache_evicts_least_recently_used_and_limits_bytes() {
        let mut memory = MemoryIconCache::with_limits(2, 20);
        memory.insert("a".into(), "12345".into());
        memory.insert("b".into(), "12345".into());
        assert_eq!(memory.get("a").map(String::as_str), Some("12345"));
        memory.insert("c".into(), "12345".into());
        assert!(memory.contains_key("a"));
        assert!(!memory.contains_key("b"));
        memory.insert("a".into(), "123456789012345".into());
        assert_eq!(memory.entries.len(), 1, "byte limit evicts another icon");
        assert_eq!(memory.bytes, 16);
        memory.insert("oversize".into(), "x".repeat(30));
        assert_eq!(memory.entries.len(), 1, "an oversized icon is not retained");
    }

    #[test]
    fn memory_clear_releases_allocation_and_blocks_in_flight_refill() {
        let mut memory = MemoryIconCache::default();
        let before = memory.generation;
        memory.insert("a".into(), "12345".into());
        memory.clear();
        memory.insert_for_generation(before, "stale".into(), "12345".into());
        assert!(memory.entries.is_empty());
        assert_eq!(memory.entries.capacity(), 0);
        assert_eq!(memory.bytes, 0);
        memory.insert_for_generation(memory.generation, "fresh".into(), "12345".into());
        assert!(memory.contains_key("fresh"));
    }

    #[test]
    fn cache_stem_blocks_path_traversal_and_windows_traps() {
        // Separators never survive sanitization, whatever the exe name.
        for evil in ["..\\..\\evil.exe", "../../evil.exe", "a/b\\c.exe"] {
            let stem = cache_file_stem(evil).unwrap();
            assert!(
                !stem.contains('\\') && !stem.contains('/'),
                "{evil} -> {stem}"
            );
        }
        // A drive-relative name ("c:...") already loses its colon to
        // sanitization, so it stays inside the cache dir as a plain name.
        assert!(cache_file_stem("c:evil.exe").unwrap().starts_with("c_"));
        // Reserved device stems are escaped.
        assert!(cache_file_stem("nul.exe").unwrap().starts_with('_'));
        assert!(cache_file_stem("COM1.exe").unwrap().starts_with('_'));
        // Oversize names are truncated but keep their unique hash suffix.
        let long = format!("{}.exe", "x".repeat(400));
        assert_eq!(cache_file_stem(&long).unwrap().chars().count(), 80 + 9);
        // Stable for identical input, distinct for distinct inputs (the hash
        // also keeps CJK-only names from aliasing one file).
        assert_eq!(
            cache_file_stem("code.exe").unwrap(),
            cache_file_stem("code.exe").unwrap()
        );
        assert_ne!(
            cache_file_stem("a.exe").unwrap(),
            cache_file_stem("b.exe").unwrap()
        );
        assert_ne!(
            cache_file_stem("微信.exe").unwrap(),
            cache_file_stem("钉钉.exe").unwrap()
        );
    }

    #[test]
    fn png_data_url_roundtrip_validates_content() {
        let img = image::RgbaImage::from_raw(1, 1, vec![1, 2, 3, 4]).unwrap();
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let url = data_url_from_png_bytes(png.get_ref()).unwrap();
        assert!(url.starts_with(DATA_URL_PREFIX));
        assert_eq!(png_bytes_from_data_url(&url).unwrap(), png.into_inner());
        // Junk in either direction is rejected instead of poisoning a layer.
        assert!(data_url_from_png_bytes(b"not a png").is_none());
        assert!(png_bytes_from_data_url("data:image/png;base64,####").is_none());
        assert!(png_bytes_from_data_url("https://example.org/icon.png").is_none());
    }

    #[test]
    fn disk_cache_roundtrip_and_corruption_fallback() {
        let dir = std::env::temp_dir().join(format!("flowdesk-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let name = "km-cache-probe.exe";
        // Nothing written yet: a miss is None, not an error.
        assert!(read_disk_cache(Some(&dir), name).is_none());

        let img = image::RgbaImage::from_raw(2, 2, vec![10u8; 16]).unwrap();
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let url = data_url_from_png_bytes(png.get_ref()).unwrap();
        write_disk_cache(Some(&dir), name, &url);
        assert_eq!(
            read_disk_cache(Some(&dir), name).as_deref(),
            Some(url.as_str())
        );

        // A corrupt file reads back as None (fresh extraction wins next).
        let path = cache_path(&dir, name).unwrap();
        std::fs::write(&path, b"junk").unwrap();
        assert!(read_disk_cache(Some(&dir), name).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_cache_rejects_oversize_files_and_cleans_up_temp_files() {
        let dir = std::env::temp_dir().join(format!("flowdesk-icons-f-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // A huge sparse file is rejected from metadata before being read.
        let name = "km-oversize-probe.exe";
        let path = cache_path(&dir, name).unwrap();
        let sparse = std::fs::File::create(&path).unwrap();
        sparse.set_len(MAX_CACHE_FILE_BYTES as u64 + 1).unwrap();
        drop(sparse);
        assert!(read_disk_cache(Some(&dir), name).is_none());
        std::fs::remove_file(&path).unwrap();

        // Failure to write the temp file leaves the existing cache untouched
        // and creates no temp file.
        let img = image::RgbaImage::from_raw(1, 1, vec![4, 5, 6, 7]).unwrap();
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let url = data_url_from_png_bytes(png.get_ref()).unwrap();
        write_disk_cache(Some(&dir), name, &url);
        let before = std::fs::read(&path).unwrap();
        let missing_tmp = dir.join("missing").join("probe.tmp");
        publish_cache_file(&missing_tmp, &path, b"replacement");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!missing_tmp.exists());

        // Failure to rename the temp file over a directory removes the temp.
        let tmp = dir.join("rename-probe.tmp");
        let target_dir = dir.join("rename-target");
        std::fs::create_dir_all(&target_dir).unwrap();
        publish_cache_file(&tmp, &target_dir, b"replacement");
        assert!(!tmp.exists());
        let leftover_tmp = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .any(|entry| entry.file_name().to_string_lossy().contains(".tmp"));
        assert!(!leftover_tmp, "no temp file may remain after a failed publish");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_layers_memory_then_disk_then_none() {
        let _lock = CACHE_TEST_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("flowdesk-icons-r-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let name = "km-resolve-probe.exe"; // not a running process
                                           // Not running and no disk file: None, and nothing is cached.
        assert!(resolve(name, Some(&dir)).is_none());
        assert!(!cache().lock().unwrap().contains_key(name));

        // The miss is negatively cached so repeated refreshes skip enumeration;
        // clear it before seeding the disk to simulate the retry after expiry.
        clear_memory_cache();
        // Seed the disk cache directly (extraction itself needs the real
        // process, which does not exist); resolve must now serve from disk.
        let img = image::RgbaImage::from_raw(1, 1, vec![9, 9, 9, 255]).unwrap();
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let url = data_url_from_png_bytes(png.get_ref()).unwrap();
        write_disk_cache(Some(&dir), name, &url);
        assert_eq!(resolve(name, Some(&dir)).as_deref(), Some(url.as_str()));
        // The disk hit is promoted into the process-memory layer.
        assert_eq!(
            cache().lock().unwrap().get(name).map(String::as_str),
            Some(url.as_str())
        );

        // No cache dir at all (tests): unresolvable apps stay None.
        assert!(resolve("km-resolve-probe-2.exe", None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unresolved_apps_are_negatively_cached_until_ttl_or_clear() {
        let _lock = CACHE_TEST_LOCK.lock().unwrap();
        let name = "km-negative-probe.exe";
        clear_memory_cache();
        let apps = vec![name.to_string()];
        let now = 1_000_000u64;
        let mut enumerations = 0;
        let mut disk_reads = 0;

        let first = resolve_many_with(
            &apps,
            None,
            now,
            |wanted| {
                enumerations += 1;
                assert_eq!(wanted.len(), 1);
                assert_eq!(wanted[0].as_str(), name);
                HashMap::new()
            },
            |key| {
                disk_reads += 1;
                assert_eq!(key, name);
                None
            },
        );
        assert!(first.is_empty());
        assert_eq!((enumerations, disk_reads), (1, 1));

        // Inside the TTL the same missing app skips both enumeration and disk.
        let second = resolve_many_with(
            &apps,
            None,
            now + 1,
            |_| {
                enumerations += 1;
                HashMap::new()
            },
            |_| {
                disk_reads += 1;
                None
            },
        );
        assert!(second.is_empty());
        assert_eq!((enumerations, disk_reads), (1, 1));

        // Once the TTL expires the lookup is retried exactly once.
        let third = resolve_many_with(
            &apps,
            None,
            now + UNRESOLVED_TTL_MS + 1,
            |_| {
                enumerations += 1;
                HashMap::new()
            },
            |_| {
                disk_reads += 1;
                None
            },
        );
        assert!(third.is_empty());
        assert_eq!((enumerations, disk_reads), (2, 2));

        // Clearing the memory cache drops the negative entry immediately.
        clear_memory_cache();
        let fourth = resolve_many_with(
            &apps,
            None,
            now + UNRESOLVED_TTL_MS + 2,
            |_| {
                enumerations += 1;
                HashMap::new()
            },
            |_| {
                disk_reads += 1;
                None
            },
        );
        assert!(fourth.is_empty());
        assert_eq!((enumerations, disk_reads), (3, 3));

        // A late unresolved note from before `clear()` must not poison the new
        // generation either.
        let mut memory = MemoryIconCache::default();
        let previous_generation = memory.generation;
        memory.clear();
        memory.note_unresolved(previous_generation, "stale.exe".into(), 1_000_000);
        assert!(!memory.is_unresolved_recently("stale.exe", 1_000_001));
        clear_memory_cache();
    }

    #[test]
    fn resolve_many_serves_a_batch_from_one_pass() {
        let _lock = CACHE_TEST_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("flowdesk-icons-b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let img = image::RgbaImage::from_raw(1, 1, vec![7, 7, 7, 255]).unwrap();
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let url = data_url_from_png_bytes(png.get_ref()).unwrap();
        write_disk_cache(Some(&dir), "km-batch-probe.exe", &url);

        let out = resolve_many(
            &[
                String::new(),
                "KM-Batch-Probe.exe".to_string(),
                "km-batch-probe.exe".to_string(),
                "km-batch-missing.exe".to_string(),
            ],
            Some(&dir),
        );
        assert_eq!(out.len(), 1, "同名不同大小写只算一个，空名跳过");
        assert_eq!(
            out.get("km-batch-probe.exe").map(String::as_str),
            Some(url.as_str())
        );
        assert!(!out.contains_key("km-batch-missing.exe"));
        assert!(resolve_many(&[], Some(&dir)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
