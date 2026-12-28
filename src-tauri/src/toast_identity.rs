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
//! this app ships). Registration overwrites DisplayName and IconUri on every
//! launch (idempotent), so a moved executable updates its toast icon and click
//! target. Any registry or AppUserModelID failure is returned to the caller,
//! which logs it and records it in status.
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

fn set_string(key: HKEY, name: &str, value: &str) -> Result<(), String> {
    let name_wide = wide(name);
    let data = wide(value);
    // SAFETY: both buffers are null-terminated UTF-16 owned for the call, and
    // the byte length is derived from the buffer itself.
    let status = unsafe {
        RegSetValueExW(
            key,
            name_wide.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const u8,
            (data.len() * std::mem::size_of::<u16>()) as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("无法写入 AppUserModelId 注册表值 {name}（{status}）"))
    }
}

fn write_registration(registration: &ToastRegistration) -> Result<(), String> {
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

    let result: Result<(), String> = (|| {
        set_string(key, "DisplayName", &registration.display_name)?;
        // Point the toast at the executable itself so the system has an icon and a
        // click target even before a Start Menu shortcut exists.
        set_string(key, "IconUri", &registration.icon_uri)
    })();
    // SAFETY: `key` came from RegCreateKeyExW above and is not used afterwards.
    unsafe {
        RegCloseKey(key);
    }
    result
}

/// Register `app_id` as a toast source and make it the current process's id.
/// Best effort: a failure here must never stop the app from running, so the
/// caller only logs it and records it in status.
pub(crate) fn register(app_id: &str, display_name: &str, exe: &Path) -> Result<(), String> {
    register_with(
        app_id,
        display_name,
        exe,
        |app_id| {
            // SAFETY: the string is a valid null-terminated UTF-16 buffer.
            let status = unsafe {
                windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
                    wide(app_id).as_ptr(),
                )
            };
            if status == 0 {
                Ok(())
            } else {
                Err(format!("无法设置进程 AppUserModelID（{status}）"))
            }
        },
        write_registration,
    )
}

fn register_with<A, W>(
    app_id: &str,
    display_name: &str,
    exe: &Path,
    set_aumid: A,
    write_values: W,
) -> Result<(), String>
where
    A: FnOnce(&str) -> Result<(), String>,
    W: FnOnce(&ToastRegistration) -> Result<(), String>,
{
    set_aumid(app_id)?;
    let registration = registration_for(app_id, display_name, exe);
    write_values(&registration)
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

    #[test]
    fn register_returns_error_when_aumid_registration_fails() {
        let exe = Path::new("C:\\FlowDesk\\flowdesk-desktop.exe");
        let result = register_with(
            "dev.input.desktop",
            "FlowDesk",
            exe,
            |_| Err("aumid denied".to_string()),
            |_| Ok(()),
        );
        assert_eq!(result.unwrap_err(), "aumid denied");
    }

    #[test]
    fn register_returns_error_when_registry_value_write_fails() {
        let exe = Path::new("C:\\FlowDesk\\flowdesk-desktop.exe");
        let result = register_with(
            "dev.input.desktop",
            "FlowDesk",
            exe,
            |_| Ok(()),
            |registration| {
                assert_eq!(registration.display_name, "FlowDesk");
                assert_eq!(
                    registration.icon_uri,
                    "C:\\FlowDesk\\flowdesk-desktop.exe"
                );
                Err("无法写入 AppUserModelId 注册表值 IconUri（5）".to_string())
            },
        );
        assert!(result.unwrap_err().contains("IconUri"));
    }

    #[test]
    fn register_succeeds_only_when_aumid_and_registry_writes_succeed() {
        let exe = Path::new("C:\\FlowDesk\\flowdesk-desktop.exe");
        let mut written = Vec::new();
        let result = register_with(
            "dev.input.desktop",
            "FlowDesk",
            exe,
            |app_id| {
                assert_eq!(app_id, "dev.input.desktop");
                Ok(())
            },
            |registration| {
                written.push(registration.key_path.clone());
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(
            written,
            vec!["Software\\Classes\\AppUserModelId\\dev.input.desktop".to_string()]
        );
    }
}
