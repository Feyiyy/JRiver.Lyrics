use flate2::read::GzDecoder;
use std::ffi::OsStr;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

struct SharedSession(*mut core::ffi::c_void);
unsafe impl Send for SharedSession {}
unsafe impl Sync for SharedSession {}

static WINHTTP_SESSION: OnceLock<SharedSession> = OnceLock::new();

fn shared_winhttp_session() -> Result<*mut core::ffi::c_void, String> {
    if let Some(s) = WINHTTP_SESSION.get() {
        if !s.0.is_null() {
            return Ok(s.0);
        }
    }
    let ua_w = to_wide_null("Mozilla/5.0 (Windows NT 10.0; Win64; x64) JRiverLyrics/1.0");
    let handle = unsafe {
        WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if handle.is_null() {
        return Err(format!("WinHttpOpen failed: {}", std::io::Error::last_os_error()));
    }
    match WINHTTP_SESSION.set(SharedSession(handle)) {
        Ok(()) => Ok(handle),
        Err(_) => {
            unsafe {
                let _ = WinHttpCloseHandle(handle);
            }
            Ok(WINHTTP_SESSION.get().map(|s| s.0).unwrap_or(std::ptr::null_mut()))
        }
    }
}

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("Unsupported URL scheme: {}", url));
    };

    let (host_port, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };

    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => {
            let port_num: u16 = p.parse().map_err(|_| format!("Invalid port in {}", url))?;
            (h.to_string(), port_num)
        }
        None => (host_port.to_string(), if https { 443 } else { 80 }),
    };

    Ok(ParsedUrl {
        https,
        host,
        port,
        path_and_query: path_and_query.to_string(),
    })
}

struct HInternetGuard(*mut core::ffi::c_void);

impl Drop for HInternetGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub fn http_request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<String, String> {
    http_request_with_timeout(method, url, headers, body, 0)
}

pub fn http_request_with_timeout(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<String, String> {
    let parsed = parse_url(url)?;
    let session = shared_winhttp_session()?;

    unsafe {
        let host_w = to_wide_null(&parsed.host);
        let connect = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            return Err(format!("WinHttpConnect failed: {}", std::io::Error::last_os_error()));
        }
        let _connect_guard = HInternetGuard(connect);

        let method_w = to_wide_null(method);
        let path_w = to_wide_null(&parsed.path_and_query);
        let flags = if parsed.https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if req.is_null() {
            return Err(format!("WinHttpOpenRequest failed: {}", std::io::Error::last_os_error()));
        }
        let _req_guard = HInternetGuard(req);

        if timeout_ms > 0 {
            let t = timeout_ms.clamp(300, 30_000);
            let _ = WinHttpSetTimeouts(req, t, t, t, t);
        } else {
            let _ = WinHttpSetTimeouts(req, 4000, 4000, 5000, 7000);
        }

        let mut header_block = String::from("Accept-Encoding: identity\r\n");
        for (k, v) in headers {
            header_block.push_str(k);
            header_block.push_str(": ");
            header_block.push_str(v);
            header_block.push_str("\r\n");
        }
        let headers_w = to_wide_null(&header_block);
        let _ = WinHttpAddRequestHeaders(
            req,
            &headers_w[..headers_w.len() - 1],
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        );

        let (body_ptr, body_len) = match body {
            Some(b) if !b.is_empty() => (Some(b.as_ptr() as *const core::ffi::c_void), b.len() as u32),
            _ => (None, 0),
        };

        WinHttpSendRequest(req, None, body_ptr, body_len, body_len, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {:?}", e))?;

        WinHttpReceiveResponse(req, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {:?}", e))?;

        let mut status_code: u32 = 0;
        let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut u32 as *mut core::ffi::c_void),
            &mut status_size,
            std::ptr::null_mut(),
        );
        if status_code >= 400 {
            return Err(format!("HTTP status {}", status_code));
        }

        let mut raw_bytes: Vec<u8> = Vec::new();
        loop {
            let mut avail: u32 = 0;
            WinHttpQueryDataAvailable(req, &mut avail)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {:?}", e))?;
            if avail == 0 {
                break;
            }
            let remaining = MAX_RESPONSE_BYTES.saturating_sub(raw_bytes.len());
            if remaining == 0 {
                return Err("HTTP response exceeded 4 MiB limit".to_string());
            }
            let to_read = (avail as usize).min(remaining) as u32;
            let mut chunk = vec![0u8; to_read as usize];
            let mut read_bytes: u32 = 0;
            WinHttpReadData(
                req,
                chunk.as_mut_ptr() as *mut core::ffi::c_void,
                to_read,
                &mut read_bytes,
            )
            .map_err(|e| format!("WinHttpReadData failed: {:?}", e))?;
            if read_bytes == 0 {
                break;
            }
            raw_bytes.extend_from_slice(&chunk[..read_bytes as usize]);
        }

        if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1f && raw_bytes[1] == 0x8b {
            return decode_gzip_capped(&raw_bytes);
        }

        Ok(String::from_utf8_lossy(&raw_bytes).into_owned())
    }
}

fn decode_gzip_capped(raw_bytes: &[u8]) -> Result<String, String> {
    let gz = GzDecoder::new(raw_bytes);
    let mut limited = gz.take((MAX_RESPONSE_BYTES + 1) as u64);
    let mut decompressed = Vec::new();
    limited
        .read_to_end(&mut decompressed)
        .map_err(|e| format!("Gzip decode failed: {}", e))?;
    if decompressed.len() > MAX_RESPONSE_BYTES {
        return Err("Gzip decompressed response exceeded 4 MiB limit".to_string());
    }
    Ok(String::from_utf8_lossy(&decompressed).into_owned())
}

pub fn http_get(url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
    http_request_with_timeout("GET", url, headers, None, 0)
}

pub fn http_get_timeout(url: &str, headers: &[(&str, &str)], timeout_ms: i32) -> Result<String, String> {
    http_request_with_timeout("GET", url, headers, None, timeout_ms)
}

pub fn http_post_form(url: &str, headers: &[(&str, &str)], form_body: &str) -> Result<String, String> {
    let mut full_headers = Vec::with_capacity(headers.len() + 1);
    full_headers.push(("Content-Type", "application/x-www-form-urlencoded"));
    full_headers.extend_from_slice(headers);
    http_request("POST", url, &full_headers, Some(form_body.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn test_decode_gzip_capped_rejects_oversized_payload() {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        let big = vec![b'A'; MAX_RESPONSE_BYTES + 1024];
        enc.write_all(&big).unwrap();
        let compressed = enc.finish().unwrap();
        assert!(compressed.len() < 64 * 1024);

        let err = decode_gzip_capped(&compressed).unwrap_err();
        assert!(err.contains("4 MiB"));
    }
}
