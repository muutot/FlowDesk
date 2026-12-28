//! Startup permission checks and best-effort Windows DACL hardening. Never elevates.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Integrity {
    pub rid: u32,
    pub label: &'static str,
    pub desktop_access: bool,
}
impl Integrity {
    pub fn from_rid(rid: u32) -> Self {
        Self {
            rid,
            label: match rid {
                0..=0xfff => "untrusted",
                0x1000..=0x1fff => "low",
                0x2000..=0x2fff => "medium",
                0x3000..=0x3fff => "high",
                _ => "system",
            },
            desktop_access: rid >= 0x2000,
        }
    }
    pub fn require_desktop_access(&self) -> Result<(), String> {
        if self.desktop_access {
            return Ok(());
        }
        Err(format!("FlowDesk 当前运行权限为 {}（低完整性）。Windows 会阻止键盘监听、数据库写入及托盘注册。请先备份旧进程中的数据，再将 exe 复制到普通目录（例如下载目录）后从普通终端启动。若 exe 或其来源目录继承了 Low 标签，单纯换终端仍会以低完整性运行。程序不会自动提权或修改文件权限。", self.label))
    }
}
#[cfg(windows)]
pub fn current_integrity() -> Result<Integrity, String> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{
            GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
            TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(format!(
                "读取进程权限失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        // Pointer-aligned storage for the variable-sized TOKEN_MANDATORY_LABEL.
        let result = (|| {
            let mut size = 0;
            GetTokenInformation(
                token,
                TokenIntegrityLevel,
                std::ptr::null_mut(),
                0,
                &mut size,
            );
            if size < std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 {
                return Err("读取进程完整性标签失败".into());
            }
            let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
            if GetTokenInformation(
                token,
                TokenIntegrityLevel,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            ) == 0
            {
                return Err(format!(
                    "读取进程完整性标签失败：{}",
                    std::io::Error::last_os_error()
                ));
            }
            let label = &*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
            let count = GetSidSubAuthorityCount(label.Label.Sid);
            if count.is_null() || *count == 0 {
                return Err("进程完整性 SID 无效".into());
            }
            let rid = GetSidSubAuthority(label.Label.Sid, u32::from(*count - 1));
            if rid.is_null() {
                return Err("进程完整性 RID 无效".into());
            }
            Ok(Integrity::from_rid(*rid))
        })();
        CloseHandle(token);
        result
    }
}
#[cfg(not(windows))]
pub fn current_integrity() -> Result<Integrity, String> {
    Ok(Integrity::from_rid(0x2000))
}

/// Restrict a file or directory to the current user and SYSTEM with a
/// protected DACL. Best-effort: callers warn on failure and keep starting.
/// Never elevates; the creator already owns the object and has WRITE_DAC.
/// Directories grant inheritable full access so files created inside inherit
/// the same restricted ACL.
#[cfg(windows)]
pub fn restrict_to_current_user(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
                SDDL_REVISION_1, SE_FILE_OBJECT,
            },
            GetSecurityDescriptorDacl, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(format!(
                "打开进程令牌失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let sid = current_user_sid_string(token);
        CloseHandle(token);
        let sid = sid?;
        let inherit = if path.is_dir() { "OICI" } else { "" };
        let sddl = format!("D:P(A;{inherit};FA;;;SY)(A;{inherit};FA;;;{sid})");
        let sddl_wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_wide.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(format!(
                "构造私有 DACL 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let mut present = 0;
        let mut dacl: *mut windows_sys::Win32::Security::ACL = std::ptr::null_mut();
        let mut defaulted = 0;
        let ok = GetSecurityDescriptorDacl(
            descriptor,
            &mut present,
            &mut dacl,
            &mut defaulted,
        );
        if ok == 0 || present == 0 || dacl.is_null() {
            LocalFree(descriptor.cast());
            return Err(format!(
                "读取私有 DACL 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let path_wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let status = SetNamedSecurityInfoW(
            path_wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        );
        LocalFree(descriptor.cast());
        if status != 0 {
            return Err(format!(
                "设置私有 DACL 失败：{}",
                std::io::Error::from_raw_os_error(status as i32)
            ));
        }
        Ok(())
    }
}

/// Test helper: true when `path` has a protected DACL with exactly full-access
/// ACEs for the current user and SYSTEM.
#[cfg(all(windows, test))]
pub(crate) fn has_private_dacl(path: &std::path::Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{
            Authorization::{ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT},
            EqualSid, GetSecurityDescriptorControl, ACCESS_ALLOWED_ACE, ACL,
            DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
            TOKEN_QUERY,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let user_text = current_user_sid_string(token);
        CloseHandle(token);
        let Ok(user_text) = user_text else {
            return false;
        };
        let sid_from = |text: &str| -> Option<PSID> {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let mut sid: PSID = std::ptr::null_mut();
            (ConvertStringSidToSidW(wide.as_ptr(), &mut sid) != 0 && !sid.is_null()).then_some(sid)
        };
        let Some(user_sid) = sid_from(&user_text) else {
            return false;
        };
        let Some(system_sid) = sid_from("S-1-5-18") else {
            LocalFree(user_sid.cast());
            return false;
        };
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let err = GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        );
        let mut private = err == 0 && !dacl.is_null() && !sd.is_null();
        if private {
            let mut control = 0u16;
            let mut revision = 0u32;
            private = GetSecurityDescriptorControl(sd, &mut control, &mut revision) != 0
                && control & SE_DACL_PROTECTED != 0
                && (*dacl).AceCount == 2;
        }
        if private {
            let mut cursor = dacl.cast::<u8>().add(std::mem::size_of::<ACL>());
            let mut user_aces = 0;
            let mut system_aces = 0;
            for _ in 0..(*dacl).AceCount {
                let ace = cursor.cast::<ACCESS_ALLOWED_ACE>();
                if (*ace).Header.AceType != 0 || ((*ace).Mask & 0x1F01FF) != 0x1F01FF {
                    private = false;
                    break;
                }
                let ace_sid = std::ptr::addr_of!((*ace).SidStart) as PSID;
                if EqualSid(ace_sid, user_sid) != 0 {
                    user_aces += 1;
                } else if EqualSid(ace_sid, system_sid) != 0 {
                    system_aces += 1;
                } else {
                    private = false;
                    break;
                }
                cursor = cursor.add((*ace).Header.AceSize as usize);
            }
            private = private && user_aces == 1 && system_aces == 1;
        }
        if !sd.is_null() {
            LocalFree(sd.cast());
        }
        LocalFree(user_sid.cast());
        LocalFree(system_sid.cast());
        private
    }
}

#[cfg(windows)]
fn current_user_sid_string(token: windows_sys::Win32::Foundation::HANDLE) -> Result<String, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenUser, TOKEN_USER,
        },
    };
    unsafe {
        let mut size = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size);
        if size < std::mem::size_of::<TOKEN_USER>() as u32 {
            return Err("读取当前用户 SID 失败".into());
        }
        let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(format!(
                "读取当前用户 SID 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut raw = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut raw) == 0 || raw.is_null() {
            return Err(format!(
                "格式化当前用户 SID 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let mut len = 0usize;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
        LocalFree(raw.cast());
        Ok(text)
    }
}

#[cfg(not(windows))]
pub fn restrict_to_current_user(_path: &std::path::Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sandbox_permissions_fail_before_capture_or_database_start() {
        for rid in [0, 0x1000, 0x1fff] {
            assert!(Integrity::from_rid(rid)
                .require_desktop_access()
                .unwrap_err()
                .contains("不会自动提权"));
        }
        for rid in [0x2000, 0x2100, 0x3000, 0x4000] {
            assert!(Integrity::from_rid(rid).require_desktop_access().is_ok());
        }
    }
    #[test]
    fn reads_real_process_integrity_without_mutation() {
        let integrity = current_integrity().unwrap();
        assert_eq!(integrity.desktop_access, integrity.rid >= 0x2000);
    }

    #[cfg(windows)]
    #[test]
    fn protected_dacl_limits_portable_secrets_to_current_user_and_system() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::{CloseHandle, LocalFree},
            Security::{
                Authorization::{ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT},
                EqualSid, GetSecurityDescriptorControl, ACCESS_ALLOWED_ACE, ACL,
                DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
                TOKEN_QUERY,
            },
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        unsafe fn sid_from(text: &str) -> PSID {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let mut sid: PSID = std::ptr::null_mut();
            assert_ne!(ConvertStringSidToSidW(wide.as_ptr(), &mut sid), 0);
            sid
        }
        let root = std::env::temp_dir().join(format!(
            "flowdesk-acl-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = root.join("config.json");
        let dir = root.join("db");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "{}").unwrap();
        let _cleanup = Cleanup(root.clone());
        restrict_to_current_user(&file).unwrap();
        restrict_to_current_user(&dir).unwrap();
        let mut token = std::ptr::null_mut();
        unsafe {
            assert_ne!(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token), 0);
        }
        let user_sid = unsafe { sid_from(&current_user_sid_string(token).unwrap()) };
        unsafe { CloseHandle(token) };
        let system_sid = unsafe { sid_from("S-1-5-18") };
        let check = |path: &std::path::Path| unsafe {
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut dacl: *mut ACL = std::ptr::null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let err = GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut sd,
            );
            assert_eq!(err, 0, "GetNamedSecurityInfoW failed for {}", path.display());
            let mut control = 0u16;
            let mut revision = 0u32;
            assert_ne!(
                GetSecurityDescriptorControl(sd, &mut control, &mut revision),
                0
            );
            assert_ne!(control & SE_DACL_PROTECTED, 0);
            assert!(!dacl.is_null());
            assert_eq!((*dacl).AceCount, 2);
            let mut cursor = dacl.cast::<u8>().add(std::mem::size_of::<ACL>());
            let mut user_aces = 0;
            let mut system_aces = 0;
            for _ in 0..(*dacl).AceCount {
                let ace = cursor.cast::<ACCESS_ALLOWED_ACE>();
                assert_eq!((*ace).Header.AceType, 0, "unexpected ACE type");
                let ace_sid = std::ptr::addr_of!((*ace).SidStart) as PSID;
                if EqualSid(ace_sid, user_sid) != 0 {
                    user_aces += 1;
                } else if EqualSid(ace_sid, system_sid) != 0 {
                    system_aces += 1;
                } else {
                    panic!("unexpected ACE SID on {}", path.display());
                }
                assert_eq!(
                    (*ace).Mask & 0x1F01FF,
                    0x1F01FF,
                    "ACE must grant full file access"
                );
                cursor = cursor.add((*ace).Header.AceSize as usize);
            }
            assert_eq!(user_aces, 1);
            assert_eq!(system_aces, 1);
            LocalFree(sd.cast());
        };
        check(&file);
        check(&dir);
        unsafe {
            LocalFree(user_sid.cast());
            LocalFree(system_sid.cast());
        }
    }
}
