//! Minimal HTTPS GET/download fetcher for optional update checks.
//! Uses the system WinHTTP stack already present on Windows so the app keeps
//! its dependency set small; no request is made unless the user (or an
//! explicitly enabled daily check) asks for it. Requests only target the
//! signed manifest URLs and the canonical GitHub Release asset URL.

use flowdesk::update::UpdateFetcher;
use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::ptr;

#[cfg(windows)]
mod win {
    pub(super) use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER64,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };
}

#[cfg(windows)]
struct WinHttpHandle(*mut c_void);

#[cfg(windows)]
impl WinHttpHandle {
    fn new(raw: *mut c_void, context: &str) -> Result<Self, String> {
        if raw.is_null() {
            Err(format!(
                "{context}失败：{}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(Self(raw))
        }
    }

    fn raw(&self) -> *mut c_void {
        self.0
    }
}

#[cfg(windows)]
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                win::WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Only HTTPS URLs on the GitHub release host are allowed by the core; this
/// parser rejects userinfo, ports, fragments and embedded whitespace before
/// handing the URL to WinHTTP.
fn parse_https_url(url: &str) -> Result<(String, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "仅允许 HTTPS 更新地址".to_string())?;
    if rest.is_empty()
        || rest.contains('@')
        || rest.contains('#')
        || rest.contains('\\')
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("更新地址格式无效".into());
    }
    let (host, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    if host.is_empty()
        || host.contains(':')
        || host.starts_with('.')
        || host.ends_with('.')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err("更新地址主机名无效".into());
    }
    Ok((host.to_string(), path))
}

#[cfg(windows)]
fn last_error(context: &str) -> String {
    format!("{context}：{}", std::io::Error::last_os_error())
}

#[cfg(windows)]
fn stream_get<F>(url: &str, max_bytes: u64, mut on_chunk: F) -> Result<(), String>
where
    F: FnMut(&[u8]) -> Result<(), String>,
{
    let (host, path) = parse_https_url(url)?;
    let agent = wide(concat!("FlowDesk/", env!("CARGO_PKG_VERSION")));
    let host_w = wide(&host);
    let path_w = wide(&path);
    let verb = wide("GET");

    unsafe {
        let session = WinHttpHandle::new(
            win::WinHttpOpen(
                agent.as_ptr(),
                win::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            ),
            "初始化更新连接",
        )?;
        // 5s resolve, 10s connect, 10s send, 20s receive per read. No retries.
        win::WinHttpSetTimeouts(session.raw(), 5_000, 10_000, 10_000, 20_000);
        let connection = WinHttpHandle::new(
            win::WinHttpConnect(session.raw(), host_w.as_ptr(), 443, 0),
            "连接更新服务",
        )?;
        let request = WinHttpHandle::new(
            win::WinHttpOpenRequest(
                connection.raw(),
                verb.as_ptr(),
                path_w.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                win::WINHTTP_FLAG_SECURE,
            ),
            "建立更新请求",
        )?;
        if win::WinHttpSendRequest(
            request.raw(),
            ptr::null(),
            0,
            ptr::null(),
            0,
            0,
            0,
        ) == 0
        {
            return Err(last_error("发送更新请求失败"));
        }
        if win::WinHttpReceiveResponse(request.raw(), ptr::null_mut()) == 0 {
            return Err(last_error("读取更新响应失败"));
        }
        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        if win::WinHttpQueryHeaders(
            request.raw(),
            win::WINHTTP_QUERY_STATUS_CODE | win::WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status as *mut u32).cast::<c_void>(),
            &mut status_len,
            ptr::null_mut(),
        ) == 0
        {
            return Err(last_error("读取更新响应状态失败"));
        }
        if !(200..300).contains(&status) {
            return Err(format!("更新服务返回 HTTP {status}"));
        }
        let mut content_length: u64 = 0;
        let mut length_size = std::mem::size_of::<u64>() as u32;
        if win::WinHttpQueryHeaders(
            request.raw(),
            win::WINHTTP_QUERY_CONTENT_LENGTH | win::WINHTTP_QUERY_FLAG_NUMBER64,
            ptr::null(),
            (&mut content_length as *mut u64).cast::<c_void>(),
            &mut length_size,
            ptr::null_mut(),
        ) != 0
            && content_length > max_bytes
        {
            return Err(format!("响应超过 {max_bytes} 字节上限"));
        }
        let mut total: u64 = 0;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut available: u32 = 0;
            if win::WinHttpQueryDataAvailable(request.raw(), &mut available) == 0 {
                return Err(last_error("读取更新响应长度失败"));
            }
            if available == 0 {
                break;
            }
            let want = (available as usize).min(buffer.len());
            let mut read: u32 = 0;
            if win::WinHttpReadData(
                request.raw(),
                buffer.as_mut_ptr().cast::<c_void>(),
                want as u32,
                &mut read,
            ) == 0
            {
                return Err(last_error("读取更新数据失败"));
            }
            if read == 0 {
                break;
            }
            total = total.saturating_add(read as u64);
            if total > max_bytes {
                return Err(format!("响应超过 {max_bytes} 字节上限"));
            }
            on_chunk(&buffer[..read as usize])?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct WinHttpFetcher;

impl WinHttpFetcher {
    pub(crate) fn new() -> Self {
        Self
    }
}

impl UpdateFetcher for WinHttpFetcher {
    fn fetch(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        stream_get(url, max_bytes as u64, |chunk| {
            if bytes.len() + chunk.len() > max_bytes {
                return Err(format!("响应超过 {max_bytes} 字节上限"));
            }
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(bytes)
    }

    fn download(
        &mut self,
        url: &str,
        destination: &Path,
        max_bytes: u64,
    ) -> Result<u64, String> {
        let mut file = File::create(destination).map_err(|error| error.to_string())?;
        let mut total: u64 = 0;
        let result = stream_get(url, max_bytes, |chunk| {
            total = total.saturating_add(chunk.len() as u64);
            if total > max_bytes {
                return Err(format!("安装包超过 {max_bytes} 字节上限"));
            }
            file.write_all(chunk).map_err(|error| error.to_string())
        });
        if let Err(error) = result {
            drop(file);
            let _ = std::fs::remove_file(destination);
            return Err(error);
        }
        if let Err(error) = file.flush() {
            drop(file);
            let _ = std::fs::remove_file(destination);
            return Err(error.to_string());
        }
        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk::update::MAX_MANIFEST_BYTES;

    #[test]
    fn url_parser_only_accepts_plain_https_hosts() {
        assert_eq!(
            parse_https_url("https://github.com/muutot/FlowDesk/releases/download/v4.1.0/x.exe").unwrap(),
            (
                "github.com".to_string(),
                "/muutot/FlowDesk/releases/download/v4.1.0/x.exe".to_string()
            )
        );
        for bad in [
            "http://github.com/x",
            "https://user@github.com/x",
            "https://github.com:443/x",
            "https:///x",
            "https://github.com/x#frag",
            "https://github.com/x y",
            "file:///etc/passwd",
        ] {
            assert!(parse_https_url(bad).is_err(), "should reject {bad}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn invalid_url_fails_before_any_network_request() {
        let mut fetcher = WinHttpFetcher::new();
        assert!(fetcher.fetch("http://example.invalid/x", 1024).is_err());
        assert!(fetcher.download("https://bad host/x", Path::new("unused"), 1024).is_err());
    }

    #[test]
    fn manifest_cap_matches_core_constant() {
        assert_eq!(MAX_MANIFEST_BYTES, 256 * 1024);
    }
}
