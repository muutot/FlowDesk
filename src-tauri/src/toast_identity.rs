//! Window-toast identity for an unpackaged executable.
//!
//! Windows only shows a toast for an app whose AppUserModelID is registered;
//! an app started straight from a folder has none, and the notification plugin
//! passes `config.identifier` as the toast's app id. Without registration the
//! toast is silently dropped — no error, nothing on screen — which is exactly
//! the failure mode that looks like "reminders don't work".
//!
//! Registering the id under HKCU is the portable way: it needs no elevation and
//! no Start Menu shortcut, and it moves with the executable (the portable layout
//! this app ships). Registration writes DisplayName and IconUri idempotently on
//! every launch, so a moved executable updates its toast icon and click target.
#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

const AUMID_SUBKEY: &str = "Software\\Classes\\AppUserModelId";

/// Pure description of the per-user AUMID registration: the full HKCU key path
/// and the two REG_SZ values written under it. Kept separate from the registry
/// calls so the layout and values can be unit-tested without touching HKCU.
#[derive(Debug, PartialEq, Eq)]
struct ToastRegistration {
    key_path: String,
    display_name: String,
    icon_uri: String,
}

fn registration_for(app_id: &str, display_name: &str, exe: &Path) -> ToastRegistration {
    ToastRegistration {
        key_path: format!("{AUMID_SUBKEY}\\{app_id}"),
        display_name: display_name.to_string(),
        icon_uri: exe.to_string_lossy().into_owned(),
    }
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn set_string(key: HKEY, name: &str, value: &str) {
    let name = wide(name);
    let data = wide(value);
    // SAFETY: both buffers are null-terminated UTF-16 owned for the call, and
    // the byte length is derived from the buffer itself.
    unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const u8,
            (data.len() * std::mem::size_of::<u16>()) as u32,
        );
    }
}

/// Register `app_id` as a toast source and make it the current process's id.
/// Best effort: a failure here must never stop the app from running, so the
/// caller only logs it.
pub(crate) fn register(app_id: &str, display_name: &str, exe: &Path) -> Result<(), String> {
    // SAFETY: the string is a valid null-terminated UTF-16 buffer.
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(wide(app_id)
            .as_ptr());
    }

    let registration = registration_for(app_id, display_name, exe);
    let subkey = wide(&registration.key_path);
    let mut key: HKEY = std::ptr::null_mut();
    let mut disposition = 0u32;
    // SAFETY: `key` receives the handle and is closed below on success.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null_mut(),
            &mut key,
            &mut disposition,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("无法创建 AppUserModelId 注册表项（{status}）"));
    }

    set_string(key, "DisplayName", &registration.display_name);
    // Point the toast at the executable itself so the system has an icon and a
    // click target even before a Start Menu shortcut exists.
    set_string(key, "IconUri", &registration.icon_uri);
    // SAFETY: `key` came from RegCreateKeyExW above and is not used afterwards.
    unsafe {
        RegCloseKey(key);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_registration_uses_expected_aumid_path_and_values() {
        let exe = Path::new("C:\\Program Files\\FlowDesk\\flowdesk-desktop.exe");
        let registration = registration_for("dev.input.desktop", "FlowDesk", exe);
        assert_eq!(
            registration.key_path,
            "Software\\Classes\\AppUserModelId\\dev.input.desktop"
        );
        assert_eq!(registration.display_name, "FlowDesk");
        assert_eq!(
            registration.icon_uri,
            "C:\\Program Files\\FlowDesk\\flowdesk-desktop.exe"
        );
    }
}
