//! HTTPS downloads through WinHTTP, the HTTP stack Windows ships: system TLS, the system proxy
//! settings, and no network library of our own.
//!
//! Used only by the update check: `GET` of a public URL, `https` only (a redirect to plain
//! `http` is refused by WinHTTP's default policy), with timeouts and a cap on the bytes read.
//! Nothing is sent but the request line and Grif's User-Agent.

use std::ffi::c_void;
use std::io::{self, Read};

/// An `https://host[:port]/path` URL split for WinHTTP.
#[derive(Debug, PartialEq, Eq)]
pub struct HttpsUrl {
    pub host: String,
    pub port: u16,
    /// Path and query, starting with `/`.
    pub path: String,
}

impl HttpsUrl {
    pub fn parse(url: &str) -> Result<Self, String> {
        let rest = url
            .strip_prefix("https://")
            .ok_or_else(|| format!("{url}: only https:// URLs are allowed"))?;
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "/"),
        };
        if authority.is_empty() || authority.contains(['@', ' ', '\\']) {
            return Err(format!("{url}: invalid host"));
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (
                host,
                port.parse::<u16>()
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or_else(|| format!("{url}: invalid port"))?,
            ),
            None => (authority, 443),
        };
        if host.is_empty() || path.contains(['\r', '\n', ' ', '#']) {
            return Err(format!("{url}: invalid URL"));
        }
        Ok(Self {
            host: host.to_string(),
            port,
            path: path.to_string(),
        })
    }
}

/// The body of a successful (`200`) response, read as it arrives. At most `limit` bytes are
/// accepted: reading past them is an error.
pub struct Body {
    #[cfg(windows)]
    handles: Handles,
    /// From `Content-Length`, when the server sent it.
    pub length: Option<u64>,
    read: u64,
    limit: u64,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.read_some(buf)?;
        self.read += n as u64;
        if self.read > self.limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("the response is larger than {} bytes", self.limit),
            ));
        }
        Ok(n)
    }
}

/// `GET url`: the body when the server answers `200`, refusing a declared length over `limit`.
pub fn get(url: &str, limit: u64) -> Result<Body, String> {
    let parsed = HttpsUrl::parse(url)?;
    get_parsed(url, &parsed, limit)
}

/// Reads a whole small response (a manifest) into memory.
pub fn get_bytes(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut body = get(url, limit)?;
    let mut out = Vec::new();
    body.read_to_end(&mut out)
        .map_err(|e| format!("{url}: {e}"))?;
    Ok(out)
}

#[cfg(not(windows))]
fn get_parsed(url: &str, _: &HttpsUrl, _: u64) -> Result<Body, String> {
    Err(format!("{url}: downloads need Windows"))
}

#[cfg(not(windows))]
impl Body {
    fn read_some(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

#[cfg(windows)]
use windows::Win32::Networking::WinHttp::*;
#[cfg(windows)]
use windows::core::{HSTRING, PCWSTR};

/// Session, connection and request, closed in reverse order.
#[cfg(windows)]
struct Handles([*mut c_void; 3]);

// WinHTTP handles may be used from any thread, one at a time; `Body` is moved, never shared.
#[cfg(windows)]
unsafe impl Send for Handles {}

#[cfg(windows)]
impl Drop for Handles {
    fn drop(&mut self) {
        for h in self.0.iter().rev() {
            if !h.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(*h);
                }
            }
        }
    }
}

/// Seconds for name resolution, connecting, sending and each wait for data.
#[cfg(windows)]
const TIMEOUT_MS: i32 = 30_000;

#[cfg(windows)]
fn get_parsed(url: &str, parsed: &HttpsUrl, limit: u64) -> Result<Body, String> {
    let fail = |what: &str, e: windows::core::Error| format!("{url}: {what}: {}", e.message());
    let agent = HSTRING::from(format!(
        "Grif/{} (+https://github.com/CallMeFabioo/grif)",
        env!("CARGO_PKG_VERSION")
    ));
    let mut handles = Handles([std::ptr::null_mut(); 3]);
    unsafe {
        let session = WinHttpOpen(
            &agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err(fail("open", windows::core::Error::from_thread()));
        }
        handles.0[0] = session;
        WinHttpSetTimeouts(session, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
            .map_err(|e| fail("timeouts", e))?;
        let connect = WinHttpConnect(
            session,
            &HSTRING::from(parsed.host.as_str()),
            parsed.port,
            0,
        );
        if connect.is_null() {
            return Err(fail("connect", windows::core::Error::from_thread()));
        }
        handles.0[1] = connect;
        let request = WinHttpOpenRequest(
            connect,
            &HSTRING::from("GET"),
            &HSTRING::from(parsed.path.as_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            return Err(fail("request", windows::core::Error::from_thread()));
        }
        handles.0[2] = request;
        WinHttpSendRequest(request, None, None, 0, 0, 0).map_err(|e| fail("send", e))?;
        WinHttpReceiveResponse(request, std::ptr::null_mut()).map_err(|e| fail("response", e))?;
        let status = query_number(request, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        if status != 200 {
            return Err(format!("{url}: the server answered {status}"));
        }
        let length = query_number(request, WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
        if length.is_some_and(|n| n > limit) {
            return Err(format!("{url}: the response is larger than {limit} bytes"));
        }
        Ok(Body {
            handles,
            length,
            read: 0,
            limit,
        })
    }
}

#[cfg(windows)]
unsafe fn query_number(request: *mut c_void, info: u32) -> Option<u32> {
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            info | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut value as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
    }
    .ok()
    .map(|()| value)
}

#[cfg(windows)]
impl Body {
    fn read_some(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        let want = buf.len().min(u32::MAX as usize) as u32;
        unsafe {
            WinHttpReadData(
                self.handles.0[2],
                buf.as_mut_ptr() as *mut c_void,
                want,
                &mut n,
            )
        }
        .map_err(|e| io::Error::other(e.message()))?;
        Ok(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reaches the network: `cargo test -- --ignored net`. A release asset URL answers with a
    /// redirect to GitHub's download host, which WinHTTP follows over https.
    #[test]
    #[ignore]
    fn a_github_release_asset_downloads_through_its_redirect() {
        let url = "https://github.com/anomalyco/tear/releases/download/v0.3.1/SHA256SUMS";
        let bytes = get_bytes(url, 64 * 1024).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(
            text.contains("tear-0.3.1-x86_64-pc-windows-msvc.tar.gz"),
            "{text}"
        );
        let error = get_bytes(url, 16).map(|_| ()).unwrap_err();
        assert!(error.contains("larger than"), "{error}");
    }

    #[test]
    fn only_https_urls_with_a_host_are_accepted() {
        assert_eq!(
            HttpsUrl::parse("https://github.com/a/b/releases/latest/download/latest.json"),
            Ok(HttpsUrl {
                host: "github.com".into(),
                port: 443,
                path: "/a/b/releases/latest/download/latest.json".into()
            })
        );
        assert_eq!(
            HttpsUrl::parse("https://example.com:8443").unwrap(),
            HttpsUrl {
                host: "example.com".into(),
                port: 8443,
                path: "/".into()
            }
        );
        for bad in [
            "http://github.com/latest.json",
            "ftp://x/y",
            "github.com/latest.json",
            "https:///latest.json",
            "https://user@host/x",
            "https://host:0/x",
            "https://host:http/x",
            "https://host/a b",
            "https://host/a\r\nHost: evil",
        ] {
            assert!(HttpsUrl::parse(bad).is_err(), "{bad} must be refused");
        }
    }
}
