// updates from github releases, finds a newer version for this computer, downloads it and swaps it in when the app closes

use serde_json::Value;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub const REPO: &str = "ryukeicii/Mochy-Desktop";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
    pub size: u64,
}

// a downloaded update, unpacked and ready to put in place
#[derive(Clone, Debug)]
pub struct Prepared {
    pub version: String,
    // the new app, a .app bundle on the mac and the program file elsewhere
    pub path: PathBuf,
}

// the words a release asset for this computer carries in its name, best first, and a universal mac build runs on either chip
pub fn platform_words() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            &["macos-arm64", "macos-universal"]
        } else {
            &["macos-x86_64", "macos-universal"]
        }
    } else if cfg!(target_os = "windows") {
        // a 32-bit windows can't run the 64-bit program, so it only ever takes its own
        if cfg!(target_arch = "x86") {
            &["windows-x86"]
        } else {
            &["windows-x64"]
        }
    } else if cfg!(target_os = "ios") {
        // an iphone can't swap its own app, so an update there only points at the release page
        &[]
    } else if cfg!(target_arch = "aarch64") {
        &["linux-arm64"]
    } else {
        &["linux-x64"]
    }
}

pub fn newer(a: &str, b: &str) -> bool {
    compare_versions(a, b) == Some(Ordering::Greater)
}

fn version_parts(tag: &str) -> Option<([u64; 4], Option<&str>)> {
    let tag = tag.trim().trim_start_matches(['v', 'V']);
    let version = tag.split('+').next()?;
    let (number, pre) = version.split_once('-').map_or((version, None), |(n, p)| (n, Some(p)));
    let mut numbers = [0; 4];
    for (i, part) in number.split('.').enumerate() {
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *numbers.get_mut(i)? = part.parse().ok()?;
    }
    // Keep Mochy's fourth numeric component while also accepting SemVer prereleases.
    if pre.is_some_and(|p| p.split('.').any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))) {
        return None;
    }
    Some((numbers, pre))
}

fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (a_numbers, a_pre) = version_parts(a)?;
    let (b_numbers, b_pre) = version_parts(b)?;
    Some(a_numbers.cmp(&b_numbers).then_with(|| match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let numeric = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
            let numeric_cmp = |a: &str, b: &str| {
                let a = a.trim_start_matches('0');
                let b = b.trim_start_matches('0');
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            };
            a.split('.').zip(b.split('.')).map(|(x, y)| match (numeric(x), numeric(y)) {
                (true, true) => numeric_cmp(x, y),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => x.cmp(y),
            }).find(|order| *order != Ordering::Equal).unwrap_or_else(|| a.split('.').count().cmp(&b.split('.').count()))
        }
    }))
}

// the newest release later than the running one, or none when this is already the latest
pub async fn check(http: &reqwest::Client, current: &str, previews: bool) -> Result<Option<Release>, String> {
    let response = http
        .get(format!("https://api.github.com/repos/{REPO}/releases?per_page=15"))
        .header("User-Agent", "Mochy-Desktop")
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "Couldn't reach GitHub. Check your connection.".to_string())?;
    if !response.status().is_success() {
        return Err("GitHub didn't answer just now. Try again in a bit.".into());
    }
    let list: Value = response.json().await.map_err(|_| "GitHub sent something unexpected.".to_string())?;
    let words = platform_words();
    let best = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r.get("draft").and_then(Value::as_bool) != Some(true))
        .filter(|r| previews || r.get("prerelease").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| {
            let tag = r.get("tag_name").and_then(Value::as_str)?;
            if !previews && version_parts(tag)?.1.is_some() {
                return None;
            }
            let version = tag.trim_start_matches(['v', 'V']).to_string();
            let assets: Vec<&Value> = r.get("assets").and_then(Value::as_array).into_iter().flatten().collect();
            let named = |word: &str| assets.iter().copied().find(|a| a.get("name").and_then(Value::as_str).is_some_and(|n| n.contains(word)));
            let asset = words.iter().find_map(|w| named(w));
            Some(Release {
                version,
                notes: r.get("body").and_then(Value::as_str).unwrap_or("").trim().to_string(),
                page: r.get("html_url").and_then(Value::as_str).unwrap_or("").to_string(),
                asset_url: asset.and_then(|a| a.get("browser_download_url")).and_then(Value::as_str).map(str::to_string),
                asset_name: asset.and_then(|a| a.get("name")).and_then(Value::as_str).map(str::to_string),
                size: asset.and_then(|a| a.get("size")).and_then(Value::as_u64).unwrap_or(0),
            })
        })
        .filter(|r| newer(&r.version, current))
        .max_by(|a, b| compare_versions(&a.version, &b.version).unwrap_or(Ordering::Equal));
    Ok(best)
}

// downloads the release's file for this computer and unpacks it, telling progress 0 to 1 as it goes
pub async fn download(http: &reqwest::Client, release: &Release, progress: impl Fn(f32)) -> Result<Prepared, String> {
    let url = release.asset_url.as_deref().ok_or("This update has no download for this computer yet.")?;
    let name = release.asset_name.clone().unwrap_or_else(|| "update.zip".into());
    if name.is_empty() || name.contains(['/', '\\', ':']) || matches!(name.as_str(), "." | "..") {
        return Err("The update has an invalid filename.".into());
    }
    let dir = std::env::temp_dir().join(format!("mochy-update-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).map_err(|_| "Couldn't make room for the update.".to_string())?;
    let result = download_in(http, release, progress, url, &dir, &name).await;
    if result.is_err() {
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
    result
}

async fn download_in(http: &reqwest::Client, release: &Release, progress: impl Fn(f32), url: &str, dir: &Path, name: &str) -> Result<Prepared, String> {
    let file = dir.join(name);
    let mut response = http
        .get(url)
        .header("User-Agent", "Mochy-Desktop")
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "Couldn't download the update. Check your connection.".to_string())?;
    let total = response.content_length().unwrap_or(release.size);
    receive(&mut response, &file, total, progress).await?;
    let unpacked = dir.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|_| "Couldn't unpack the update.".to_string())?;
    let version = release.version.clone();
    let path = tokio::task::spawn_blocking(move || unpack(&file, &unpacked)).await.map_err(|_| "Couldn't unpack the update.".to_string())??;
    Ok(Prepared { version, path })
}

async fn receive(response: &mut reqwest::Response, file: &Path, total: u64, progress: impl Fn(f32)) -> Result<(), String> {
    let mut output = tokio::fs::File::create(file).await.map_err(|_| "Couldn't save the update.".to_string())?;
    let mut written = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|_| "The download stopped partway. Try again.".to_string())? {
        output.write_all(&chunk).await.map_err(|_| "Couldn't save the update.".to_string())?;
        written += chunk.len() as u64;
        if total != 0 {
            progress((written as f32 / total as f32).min(1.0));
        }
    }
    if written == 0 || (total != 0 && written != total) {
        return Err("The downloaded update is incomplete.".into());
    }
    output.sync_all().await.map_err(|_| "Couldn't save the update.".to_string())?;
    drop(output);
    progress(1.0);
    Ok(())
}

fn unpack(file: &Path, into: &Path) -> Result<PathBuf, String> {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    let ok = if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Command::new("tar").arg("-xzf").arg(file).arg("-C").arg(into).status().is_ok_and(|s| s.success())
    } else if cfg!(target_os = "macos") {
        Command::new("ditto").args(["-x", "-k"]).arg(file).arg(into).status().is_ok_and(|s| s.success())
    } else if cfg!(target_os = "windows") {
        let quote = |path: &Path| path.to_string_lossy().replace('\'', "''");
        let script = format!("Expand-Archive -Force -LiteralPath '{}' -DestinationPath '{}'", quote(file), quote(into));
        let mut shell = hidden(Command::new("powershell"));
        shell.args(["-NoProfile", "-NonInteractive", "-Command", &script]).status().is_ok_and(|s| s.success())
    } else {
        Command::new("unzip").arg("-oq").arg(file).arg("-d").arg(into).status().is_ok_and(|s| s.success())
    };
    if !ok {
        return Err("Couldn't unpack the update.".into());
    }
    find_app(into).ok_or_else(|| "The update didn't have the app inside it.".into())
}

// the app inside what was unpacked, a .app bundle, an .exe or the mochy program file
fn find_app(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).ok()?.flatten() {
            let p = entry.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
            if cfg!(target_os = "macos") && name.ends_with(".app") && p.is_dir() {
                return Some(p);
            }
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if cfg!(target_os = "windows") && name.ends_with(".exe") && name.contains("mochy") {
                return Some(p);
            }
            if cfg!(all(unix, not(target_os = "macos"))) && name.starts_with("mochy") && !name.contains('.') {
                return Some(p);
            }
        }
    }
    None
}

// puts the new app where the running one is and starts it once this one has closed, then the caller closes the app
pub fn install(prepared: &Prepared) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|_| "Couldn't find where Mochy is installed.".to_string())?;
    #[cfg(target_os = "macos")]
    {
        // inside Mochy.app/Contents/MacOS, while a bare program run from the terminal gets the new app shown in the finder instead
        let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf);
        let Some(bundle) = bundle else {
            let _ = Command::new("open").arg("-R").arg(&prepared.path).spawn();
            return Err("This copy of Mochy isn't an app bundle, so the new one is waiting in the Finder.".into());
        };
        let backup = bundle.with_extension(format!("update-{}.app", uuid::Uuid::new_v4()));
        let script = r#"
            while kill -0 "$1" 2>/dev/null; do sleep 0.3; done
            mv "$2" "$4" || { open "$2"; exit 1; }
            if mv "$3" "$2"; then
                xattr -dr com.apple.quarantine "$2" 2>/dev/null
                if open "$2"; then exit 0; fi
                mv "$2" "$3" || exit 1
            fi
            mv "$4" "$2" && open "$2"
        "#;
        Command::new("/bin/sh").args(["-c", script, "mochy-update", &std::process::id().to_string()])
            .arg(&bundle).arg(&prepared.path).arg(&backup).spawn().map_err(|_| "Couldn't start the update.".to_string())?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        replace_executable(&exe, &prepared.path, |path| Command::new(path).arg("--wait-instance").spawn().map(|_| ()))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // a deb, rpm or arch package puts mochy in /usr/bin, which belongs to the package manager and isn't ours to overwrite
        if exe.starts_with("/usr/bin") {
            return Err("Mochy was installed as a package, so grab the new one from the releases page and install it the same way.".into());
        }
        replace_executable(&exe, &prepared.path, |path| Command::new(path).arg("--wait-instance").spawn().map(|_| ()))
    }
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
fn replace_executable(exe: &Path, prepared: &Path, launch: impl FnOnce(&Path) -> std::io::Result<()>) -> Result<(), String> {
    let next = exe.with_extension(format!("{}.new", uuid::Uuid::new_v4()));
    let old = exe.with_extension("old.exe");
    let prepare = (|| -> std::io::Result<()> {
        std::fs::copy(prepared, &next)?;
        #[cfg(unix)]
        std::fs::set_permissions(&next, std::fs::metadata(exe)?.permissions())?;
        std::fs::OpenOptions::new().write(true).open(&next)?.sync_all()
    })();
    if let Err(error) = prepare {
        let _ = std::fs::remove_file(&next);
        return Err(format!("Couldn't prepare the new version: {error}"));
    }
    if let Err(error) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&next);
        return Err(format!("Couldn't replace Mochy: {error}"));
    }
    if let Err(error) = std::fs::rename(&next, exe).and_then(|_| launch(exe)) {
        let _ = std::fs::remove_file(&next);
        if std::fs::rename(&old, exe).is_err() {
            return Err(format!("Couldn't start the update. The previous version is at {}.", old.display()));
        }
        return Err(format!("Couldn't start the update. The previous version was restored: {error}"));
    }
    Ok(())
}

// The previous executable can go once the new app reaches the running window.
pub fn tidy() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old.exe"));
    }
}

#[cfg(target_os = "windows")]
fn hidden(mut command: Command) -> Command {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000);
    command
}

#[cfg(not(target_os = "windows"))]
fn hidden(command: Command) -> Command {
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(newer("1.0.0.2", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9", "1.0.0"));
        assert!(newer("1.2.0", "1.2.0-rc.1"));
        assert!(!newer("1.2.0-rc.1", "1.2.0"));
        assert!(newer("1.2.0-rc.10", "1.2.0-rc.2"));
        assert!(!newer("1.2.0+5", "1.2.0"));
        assert!(!newer("unknown", "0.1.0"));
    }

    #[tokio::test]
    async fn downloads_into_a_file_and_detects_an_interrupted_response() {
        use tokio::io::AsyncReadExt;
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
        let dir = std::env::temp_dir().join(format!("mochy-test-download-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        for (declared, expected) in [(6, true), (12, false)] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n");
                socket.write_all(header.as_bytes()).await.unwrap();
                socket.write_all(b"abc").await.unwrap();
                socket.write_all(b"def").await.unwrap();
                socket.shutdown().await.unwrap();
            });
            let mut response = client.get(format!("http://{addr}/update")).send().await.unwrap();
            let path = dir.join(format!("update-{declared}"));
            assert_eq!(receive(&mut response, &path, declared, |_| {}).await.is_ok(), expected);
            if expected {
                assert_eq!(std::fs::read(path).unwrap(), b"abcdef");
            }
            server.await.unwrap();
        }
    }

    #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
    #[test]
    fn restores_executable_if_the_replacement_fails_to_launch() {
        let dir = std::env::temp_dir().join(format!("mochy-test-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let installed = dir.join("mochy.exe");
        let candidate = dir.join("candidate.exe");
        std::fs::write(&installed, b"previous executable").unwrap();
        std::fs::write(&candidate, b"new executable").unwrap();
        let launch = |path: &Path| {
            assert_eq!(std::fs::read(path).unwrap(), b"new executable");
            Err(std::io::Error::other("simulated launch failure"))
        };
        assert!(replace_executable(&installed, &candidate, launch).is_err());
        assert_eq!(std::fs::read(&installed).unwrap(), b"previous executable");
        replace_executable(&installed, &candidate, |_| Ok(())).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"new executable");
        assert_eq!(std::fs::read(installed.with_extension("old.exe")).unwrap(), b"previous executable");
    }
}
