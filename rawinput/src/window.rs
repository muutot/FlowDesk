use std::ffi::CStr;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn create_message_window(class_name: &CStr, wnd_proc: WNDPROC) -> Result<HWND, String> {
    if class_name.to_bytes().is_empty() {
        return Err("Window class name must not be empty".into());
    }
    if wnd_proc.is_none() {
        return Err("Window procedure must not be null".into());
    }
    unsafe {
        let hinst = GetModuleHandleA(null_mut());
        if hinst.is_null() {
            return Err("GetModuleHandleA failed".into());
        }

        let wc = WNDCLASSA {
            style: 0,
            lpfnWndProc: wnd_proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null_mut(),
            lpszClassName: class_name.as_ptr() as _,
        };
        if RegisterClassA(&wc) == 0 {
            return Err(format!(
                "Failed to register window class: {}",
                std::io::Error::last_os_error()
            ));
        }

        // A message-only window (HWND_MESSAGE) never receives broadcast
        // messages, including WM_POWERBROADCAST.  The listener relies on the
        // resume broadcast to re-arm low-level hooks after sleep, so create a
        // normal top-level window and keep it hidden instead.
        let hwnd = CreateWindowExA(
            0,
            class_name.as_ptr() as _,
            null_mut(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            let os_error = std::io::Error::last_os_error();
            // Only unregister the class that this call registered successfully.
            UnregisterClassA(class_name.as_ptr() as _, hinst);
            return Err(format!("Failed to create message window: {os_error}"));
        }

        Ok(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_class_name_and_missing_wnd_proc() {
        assert!(create_message_window(c"", Some(DefWindowProcA)).is_err());
        assert!(create_message_window(c"RawInputTestClass", None).is_err());
    }

    #[test]
    fn creates_and_destroys_message_window() {
        unsafe {
            let hwnd = create_message_window(c"RawInputTestWindowClass", Some(DefWindowProcA))
                .expect("message window");
            assert!(!hwnd.is_null());
            assert!(DestroyWindow(hwnd) != 0);
            let hinst = GetModuleHandleA(null_mut());
            let _ = UnregisterClassA(c"RawInputTestWindowClass".as_ptr() as _, hinst);
        }
    }
}
