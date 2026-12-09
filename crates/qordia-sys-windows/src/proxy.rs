//! The proxies Windows would use, as WinHTTP reads the user's settings: the fixed proxies, and
//! what a PAC file, or the one WPAD finds, answers for a URL. Reading the answers is the caller's.

use core::ffi::c_void;
use core::ptr;
use core::time::Duration;

use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTO_DETECT_TYPE_DHCP,
    WINHTTP_AUTO_DETECT_TYPE_DNS_A, WINHTTP_AUTOPROXY_AUTO_DETECT, WINHTTP_AUTOPROXY_CONFIG_URL,
    WINHTTP_AUTOPROXY_OPTIONS, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_PROXY_INFO,
    WinHttpCloseHandle, WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrl, WinHttpOpen,
    WinHttpSetTimeouts,
};

use crate::error::SysError;
use crate::wide::{take_global, wide};

/// The current user's proxy settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProxySettings {
    /// Whether to look for a PAC file with WPAD.
    pub auto_detect: bool,
    /// Where the PAC file is.
    pub pac: Option<String>,
    /// The fixed proxies, as Windows writes them: `host:port`, or `scheme=host:port`, separated
    /// by `;`.
    pub proxies: Option<String>,
    /// The hosts that do not use the fixed proxies, separated by `;`.
    pub bypass: Option<String>,
}

/// The current user's proxy settings.
///
/// # Errors
///
/// [`SysError`] when Windows cannot read them.
pub fn proxy_settings() -> Result<ProxySettings, SysError> {
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    if !read_settings(&mut config) {
        return Err(SysError::last("WinHttpGetIEProxyConfigForCurrentUser"));
    }
    Ok(ProxySettings {
        auto_detect: config.fAutoDetect != 0,
        pac: take_global(config.lpszAutoConfigUrl),
        proxies: take_global(config.lpszProxy),
        bypass: take_global(config.lpszProxyBypass),
    })
}

/// What the PAC file answers for `url`: the one WPAD finds when `settings` auto-detect, and else
/// the one at `settings.pac`, which the caller checks is set when they do not. It is the proxies
/// to try in turn, as WinHTTP writes them (`host:port`, or `https://host:port` for a proxy reached
/// over TLS, separated by `;`), or `None` to go direct. WinHTTP leaves out a `DIRECT` after
/// proxies, and a `SOCKS` proxy reads as direct. Fetching the PAC file gives up after `timeout`.
///
/// # Errors
///
/// [`SysError`] when there is no PAC file, as on a network without WPAD, or it cannot run.
pub fn pac_answer(
    url: &str,
    settings: &ProxySettings,
    timeout: Duration,
) -> Result<Option<String>, SysError> {
    const CALL: &str = "WinHttpGetProxyForUrl";
    let detect = settings.auto_detect;
    let url = wide(url).ok_or(SysError::nul(CALL))?;
    let pac = settings.pac.as_deref().map(wide);
    let pac = pac.map(|pac| pac.ok_or(SysError::nul(CALL))).transpose()?;
    let mut options = WINHTTP_AUTOPROXY_OPTIONS {
        dwFlags: if detect {
            WINHTTP_AUTOPROXY_AUTO_DETECT
        } else {
            0
        } | if pac.is_some() {
            WINHTTP_AUTOPROXY_CONFIG_URL
        } else {
            0
        },
        dwAutoDetectFlags: if detect {
            WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A
        } else {
            0
        },
        lpszAutoConfigUrl: pac.as_ref().map_or(ptr::null(), Vec::as_ptr),
        lpvReserved: ptr::null_mut(),
        dwReserved: 0,
        // The PAC file's server may ask who the user is.
        fAutoLogonIfChallenged: 1,
    };
    let session = Session::open(timeout)?;
    let mut info = WINHTTP_PROXY_INFO::default();
    if !session.proxy_for(&url, &mut options, &mut info) {
        return Err(SysError::last(CALL));
    }
    let proxies = take_global(info.lpszProxy);
    drop(take_global(info.lpszProxyBypass));
    Ok(proxies.filter(|_| info.dwAccessType == WINHTTP_ACCESS_TYPE_NAMED_PROXY))
}

#[allow(unsafe_code)]
fn read_settings(config: &mut WINHTTP_CURRENT_USER_IE_PROXY_CONFIG) -> bool {
    // SAFETY: `config` is a zeroed struct borrowed mutably for the call. WinHTTP fills it with
    // strings it allocates for the caller to free, which `proxy_settings` does.
    unsafe { WinHttpGetIEProxyConfigForCurrentUser(config) != 0 }
}

/// A WinHTTP session, closed when dropped.
struct Session(*mut c_void);

impl Session {
    #[allow(unsafe_code)]
    fn open(timeout: Duration) -> Result<Self, SysError> {
        let agent = wide("Qordia").ok_or(SysError::nul("WinHttpOpen"))?;
        // SAFETY: `agent` is NUL-terminated and outlives the call. A session that uses no proxy
        // takes null for its proxy and bypass lists.
        let handle = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if handle.is_null() {
            return Err(SysError::last("WinHttpOpen"));
        }
        let session = Self(handle);
        let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: the session is open, and the call only sets numbers on it.
        let set = unsafe { WinHttpSetTimeouts(session.0, millis, millis, millis, millis) };
        if set == 0 {
            return Err(SysError::last("WinHttpSetTimeouts"));
        }
        Ok(session)
    }

    #[allow(unsafe_code)]
    fn proxy_for(
        &self,
        url: &[u16],
        options: &mut WINHTTP_AUTOPROXY_OPTIONS,
        info: &mut WINHTTP_PROXY_INFO,
    ) -> bool {
        // SAFETY: the session is open; `url` and the PAC file's address in `options` are
        // NUL-terminated and outlive the call; `options` and `info` are borrowed mutably for it.
        // WinHTTP fills `info` with strings it allocates for the caller to free.
        unsafe { WinHttpGetProxyForUrl(self.0, url.as_ptr(), options, info) != 0 }
    }
}

impl Drop for Session {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle is an open session, closed once, here.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// What WinHTTP makes of a PAC file's answers, which the desk's proxy parsing relies on.
    const PAC: &str = r#"function FindProxyForURL(url, host) {
        if (host == "direct.test") return "DIRECT";
        if (host == "tls.test") return "HTTPS t.test:443; PROXY a.test:1";
        return "PROXY a.test:1; PROXY b.test:2; DIRECT";
    }"#;

    /// Serves [`PAC`] on loopback, to as many requests as WinHTTP makes in a test.
    fn serve_pac() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(16) {
                let mut stream = stream.unwrap();
                let mut request = [0; 4096];
                let _read = stream.read(&mut request).unwrap();
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig";
                let answer = format!("{head}\r\nContent-Length: {}\r\n\r\n{PAC}", PAC.len());
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        format!("http://{address}/proxy.pac")
    }

    #[test]
    fn a_pac_file_answers_with_its_proxies_but_not_direct_after_them() {
        let settings = ProxySettings {
            pac: Some(serve_pac()),
            ..ProxySettings::default()
        };
        let answer = |url| pac_answer(url, &settings, Duration::from_secs(10)).unwrap();
        let both = answer("https://many.test/");
        assert_eq!(both.as_deref(), Some("a.test:1;b.test:2"));
        assert_eq!(answer("https://direct.test/"), None);
        let tls = answer("https://tls.test/");
        assert_eq!(tls.as_deref(), Some("https://t.test:443;a.test:1"));
    }

    #[test]
    fn the_users_settings_can_be_read() {
        assert!(proxy_settings().is_ok());
    }
}
