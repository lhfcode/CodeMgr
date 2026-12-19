//! Browser links are data, never shell program text.
use tauri::Url;

fn parse_http(raw: &str) -> Result<Url, String> {
    let invalid = || "仅支持带主机名的 HTTP/HTTPS 浏览器链接".to_owned();
    if raw.chars().any(char::is_control) || raw.contains('\\') {
        return Err(invalid());
    }
    let (scheme, rest) = raw.split_once("://").ok_or_else(invalid)?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || rest.starts_with('/')
    {
        return Err(invalid());
    }
    let url = Url::parse(raw).map_err(|_| invalid())?;
    if !url.has_host() {
        return Err(invalid());
    }
    Ok(url)
}

pub fn external_url(raw: &str) -> Result<Url, String> {
    let url = parse_http(raw)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("外部链接不能包含登录凭据".into());
    }
    Ok(url)
}

pub fn repository_url(raw: &str) -> Result<Url, String> {
    let mut url = parse_http(raw)?;
    url.set_password(None).map_err(|_| "仓库链接无效")?;
    url.set_username("").map_err(|_| "仓库链接无效")?;
    // Remote URLs may also carry bearer tokens in query parameters.
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

#[cfg(windows)]
pub fn open(url: Url) -> Result<(), String> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let target: Vec<u16> = url.as_str().encode_utf16().chain(Some(0)).collect();
    let null = std::ptr::null();
    // SAFETY: target outlives the synchronous call and is NUL-terminated. A null
    // verb selects the registered default handler; no executable parameters are supplied.
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            null,
            target.as_ptr(),
            null,
            null,
            SW_SHOWNORMAL,
        )
    } as isize;
    if code <= 32 {
        Err(format!("无法启动默认浏览器（系统返回 {code}）"))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn open(url: Url) -> Result<(), String> {
    tauri_plugin_opener::open_url(url.as_str(), None::<&str>)
        .map_err(|_| "无法启动默认浏览器".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_links_keep_normal_query_but_require_web_scheme() {
        let raw = "https://example.org/download?a=1&b=2#file";
        assert_eq!(external_url(raw).unwrap().as_str(), raw);
        for raw in [
            "file:///C:/data/",
            "mailto:user@example.org",
            "https:///missing",
            "local/path",
            "https://user:secret@example.org/",
        ] {
            assert!(external_url(raw).is_err());
        }
    }
    #[test]
    fn repository_display_and_open_share_the_same_redacted_url() {
        assert_eq!(
            repository_url("https://user:secret@example.org/team/repo?token=secret#x")
                .unwrap()
                .as_str(),
            "https://example.org/team/repo"
        );
    }
}
