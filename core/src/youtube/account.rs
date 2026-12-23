// signing in to youtube music: the cookies its own sign-in page leaves, kept in a file of their own on this device

use ring::digest;
use std::path::{Path, PathBuf};

const ORIGIN: &str = "https://music.youtube.com";
// the ones that say who someone is; the rest of the page's cookies are left behind
const WANTED: [&str; 12] = ["SID", "HSID", "SSID", "APISID", "SAPISID", "LOGIN_INFO", "__Secure-1PSID", "__Secure-3PSID", "__Secure-1PAPISID", "__Secure-3PAPISID", "__Secure-1PSIDTS", "__Secure-3PSIDTS"];

fn value<'a>(cookies: &'a str, name: &str) -> Option<&'a str> {
    cookies.split(';').find_map(|c| c.trim().strip_prefix(name)?.strip_prefix('=')).filter(|v| !v.is_empty())
}

// youtube's proof that an ask comes from its own page, made from the time and one of the cookies
pub(super) fn authorization(cookies: &str, now: i64) -> Option<String> {
    let key = value(cookies, "SAPISID").or_else(|| value(cookies, "__Secure-3PAPISID"))?;
    let hash = digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{now} {key} {ORIGIN}").as_bytes());
    let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("SAPISIDHASH {now}_{hex}"))
}

// the cookies worth keeping out of everything a sign-in page set, none until someone has finished signing in
pub fn from_page(all: impl IntoIterator<Item = (String, String)>) -> Option<String> {
    let safe = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic() && b != b';' && b != b',');
    let kept: Vec<(String, String)> = all.into_iter().filter(|(k, v)| WANTED.contains(&k.as_str()) && safe(v)).collect();
    let has = |name: &str| kept.iter().any(|(k, _)| k == name);
    let done = has("LOGIN_INFO") && (has("SAPISID") || has("__Secure-3PAPISID")) && (has("SID") || has("__Secure-3PSID"));
    done.then(|| kept.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
}

fn place(folder: &Path) -> PathBuf {
    folder.join("YouTubeAccount")
}

pub fn read(folder: &Path) -> Option<String> {
    std::fs::read_to_string(place(folder)).ok().filter(|c| authorization(c, 0).is_some())
}

pub fn keep(folder: &Path, cookies: Option<&str>) -> std::io::Result<()> {
    let path = place(folder);
    let Some(cookies) = cookies else {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    crate::storage::atomic_write(&path, cookies.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_finished_sign_in_counts_and_only_its_cookies_are_kept() {
        let page = |names: &[&str]| names.iter().map(|n| (n.to_string(), format!("v{n}"))).collect::<Vec<_>>();
        assert!(from_page(page(&["YSC", "SAPISID", "SID"])).is_none());
        let kept = from_page(page(&["YSC", "SAPISID", "SID", "LOGIN_INFO", "PREF"])).unwrap();
        assert_eq!(kept, "SAPISID=vSAPISID; SID=vSID; LOGIN_INFO=vLOGIN_INFO");
        assert!(from_page([("SAPISID".into(), "a;b".into()), ("SID".into(), "x".into()), ("LOGIN_INFO".into(), "y".into())]).is_none());
        // the same sum youtube's page does, worked out apart from this
        assert_eq!(authorization("SID=1; SAPISID=abc/def", 1_700_000_000).unwrap(), "SAPISIDHASH 1700000000_523b01f033dd8ed738175261f406736fe239c73d");
        assert!(authorization("SID=1", 1).is_none());
        let dir = std::env::temp_dir().join(format!("hummoth-account-{}", uuid::Uuid::new_v4()));
        keep(&dir, Some(&kept)).unwrap();
        assert_eq!(read(&dir), Some(kept));
        keep(&dir, None).unwrap();
        keep(&dir, None).unwrap();
        assert!(read(&dir).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
