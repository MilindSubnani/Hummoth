// backups that make themselves, into a folder (one that onedrive, dropbox or google drive already syncs works too) or onto any webdav server such as nextcloud, koofr or a nas

use crate::library::Library;
use crate::storage::atomic_write;
use chrono::{DateTime, Local, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

const KEEP: usize = 7;
const START: &str = "hummoth-";
const LIMIT: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Place {
    #[default]
    Off,
    Folder { path: String },
    // the password sits in this file and nowhere else, and never goes into a backup
    WebDav { url: String, user: String, password: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Plan {
    pub place: Place,
    // days between backups, none to only make one when asked
    pub every_days: u32,
    pub last: i64,
    // the last one's trouble, until one works again
    pub trouble: Option<String>,
}

impl Plan {
    fn path(library: &Library) -> PathBuf {
        library.data_dir().join("Backup.json")
    }

    pub fn read(library: &Library) -> Self {
        std::fs::read(Self::path(library)).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    pub fn save(&self, library: &Library) -> Result<(), String> {
        let path = Self::path(library);
        atomic_write(&path, &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(|e| format!("Couldn't save the backup settings ({e})."))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn due(&self, now: i64) -> bool {
        self.place != Place::Off && self.every_days > 0 && now - self.last >= i64::from(self.every_days) * 86_400_000
    }
}

fn is_backup(name: &str) -> bool {
    name.starts_with(START) && name.ends_with(".json") && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

// the address of the backups folder, which ends in a slash so names join onto it
fn folder_url(address: &str) -> Result<Url, String> {
    let address = address.trim();
    let address = if address.contains("://") { address.to_string() } else { format!("https://{address}") };
    let mut url = Url::parse(&address).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some()).ok_or("That server address doesn't look right.")?;
    url.set_query(None);
    let path = format!("{}/Hummoth%20backups/", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
}

fn problem(status: u16) -> String {
    match status {
        401 | 403 => "The server didn't accept that user name and password. Many need an app password made in their security settings.".into(),
        404 | 405 | 409 => "There's no WebDAV folder at that address.".into(),
        507 => "The server is full.".into(),
        _ => format!("The server said no ({status})."),
    }
}

struct Dav<'a> {
    http: &'a reqwest::Client,
    folder: Url,
    user: &'a str,
    password: &'a str,
}

impl Dav<'_> {
    async fn send(&self, method: &str, url: Url, body: Vec<u8>) -> Result<(u16, Vec<u8>), String> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut response = self
            .http
            .request(method, url)
            .basic_auth(self.user, Some(self.password))
            .header("Depth", "1")
            .timeout(Duration::from_secs(120))
            .body(body)
            .send()
            .await
            .map_err(|_| "Couldn't reach the server. Check the address and your connection.")?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "The connection broke. Try again.")? {
            if bytes.len() + chunk.len() > LIMIT {
                return Err("That backup is too big to read.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((status, bytes))
    }

    async fn ok(&self, method: &str, url: Url, body: Vec<u8>) -> Result<Vec<u8>, String> {
        match self.send(method, url, body).await? {
            (200..=299, bytes) => Ok(bytes),
            (status, _) => Err(problem(status)),
        }
    }

    fn file(&self, name: &str) -> Result<Url, String> {
        self.folder.join(name).map_err(|e| e.to_string())
    }
}

// the names in a folder's listing, whichever letters the server puts before its tags
fn listed(xml: &str) -> Vec<String> {
    static HREF: OnceLock<Regex> = OnceLock::new();
    let href = HREF.get_or_init(|| Regex::new(r"(?is)<(?:\w+:)?href[^>]*>\s*([^<]+?)\s*</").expect("href pattern"));
    href.captures_iter(xml).filter_map(|c| c[1].trim_end_matches('/').rsplit('/').next().map(str::to_string)).filter(|n| is_backup(n)).collect()
}

fn dav<'a>(http: &'a reqwest::Client, place: &'a Place) -> Result<Option<Dav<'a>>, String> {
    match place {
        Place::WebDav { url, user, password } => Ok(Some(Dav { http, folder: folder_url(url)?, user, password })),
        _ => Ok(None),
    }
}

// newest first, since the names carry the time
pub async fn list(http: &reqwest::Client, place: &Place) -> Result<Vec<String>, String> {
    let mut names = match (place, dav(http, place)?) {
        (Place::Folder { path }, _) => std::fs::read_dir(path).map_err(|_| "Can't open the backup folder.")?.flatten().filter_map(|f| f.file_name().into_string().ok()).filter(|n| is_backup(n)).collect(),
        (_, Some(dav)) => match dav.send("PROPFIND", dav.folder.clone(), Vec::new()).await? {
            (200..=299, xml) => listed(&String::from_utf8_lossy(&xml)),
            // nothing's been put there yet
            (404, _) => Vec::new(),
            (status, _) => return Err(problem(status)),
        },
        _ => Vec::new(),
    };
    names.sort_unstable_by(|a: &String, b| b.cmp(a));
    names.dedup();
    Ok(names)
}

async fn put(http: &reqwest::Client, place: &Place, name: &str, body: Vec<u8>) -> Result<(), String> {
    match (place, dav(http, place)?) {
        (Place::Folder { path }, _) => atomic_write(&Path::new(path).join(name), &body).map_err(|e| format!("Couldn't write to the backup folder ({e}).")),
        (_, Some(dav)) => {
            // already there is as good as made
            match dav.send("MKCOL", dav.folder.clone(), Vec::new()).await?.0 {
                200..=299 | 405 => {}
                status => return Err(problem(status)),
            }
            dav.ok("PUT", dav.file(name)?, body).await.map(|_| ())
        }
        _ => Err("Choose where backups go first.".into()),
    }
}

async fn remove(http: &reqwest::Client, place: &Place, name: &str) {
    match (place, dav(http, place)) {
        (Place::Folder { path }, _) => drop(std::fs::remove_file(Path::new(path).join(name))),
        (_, Ok(Some(dav))) => {
            if let Ok(url) = dav.file(name) {
                let _ = dav.send("DELETE", url, Vec::new()).await;
            }
        }
        _ => {}
    }
}

// makes a backup now and clears away this computer's oldest, and gives back the plan as it stands after
pub async fn run(library: &Library, http: &reqwest::Client) -> Result<Plan, String> {
    let mut plan = Plan::read(library);
    let device: String = whoami().chars().filter(char::is_ascii_alphanumeric).take(16).collect();
    let mine = format!("{START}{device}-");
    let name = format!("{mine}{}.json", Local::now().format("%Y%m%d-%H%M%S"));
    let made = match library.export_json().await {
        Ok(json) => put(http, &plan.place, &name, json.into_bytes()).await,
        Err(e) => Err(e),
    };
    match &made {
        Ok(()) => {
            (plan.last, plan.trouble) = (Utc::now().timestamp_millis(), None);
            for old in list(http, &plan.place).await.unwrap_or_default().iter().filter(|n| n.starts_with(&mine)).skip(KEEP) {
                remove(http, &plan.place, old).await;
            }
        }
        Err(e) => plan.trouble = Some(e.clone()),
    }
    // the place may have been changed while this one was on its way
    let now = Plan::read(library);
    let plan = Plan { place: now.place, every_days: now.every_days, ..plan };
    plan.save(library)?;
    made.map(|()| plan)
}

fn whoami() -> String {
    ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|k| std::env::var(k).ok()).filter(|n| n.chars().any(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| if cfg!(target_os = "ios") { "iphone" } else { "pc" }.into())
}

// a backup's contents, ready for the library to take in
pub async fn fetch(http: &reqwest::Client, place: &Place, name: &str) -> Result<String, String> {
    if !is_backup(name) {
        return Err("That isn't a backup.".into());
    }
    let bytes = match (place, dav(http, place)?) {
        (Place::Folder { path }, _) => std::fs::read(Path::new(path).join(name)).map_err(|_| "Couldn't read that backup.")?,
        (_, Some(dav)) => dav.ok("GET", dav.file(name)?, Vec::new()).await?,
        _ => return Err("Choose where backups go first.".into()),
    };
    String::from_utf8(bytes).map_err(|_| "Couldn't read that backup.".into())
}

// "24 December, 14:05 · DESKTOP7" for a backup's name
pub fn describe(name: &str) -> String {
    let inner = name.trim_start_matches(START).trim_end_matches(".json");
    let (device, time) = inner.split_once('-').unwrap_or(("", inner));
    match chrono::NaiveDateTime::parse_from_str(time, "%Y%m%d-%H%M%S") {
        Ok(at) => format!("{} · {device}", at.format("%-d %B %Y, %H:%M")),
        Err(_) => name.to_string(),
    }
}

pub fn said(at: i64) -> String {
    DateTime::from_timestamp_millis(at).map(|t| t.with_timezone(&Local).format("%-d %B, %H:%M").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn addresses_names_and_times() {
        assert_eq!(folder_url("cloud.example.com/dav/files/me/").unwrap().as_str(), "https://cloud.example.com/dav/files/me/Hummoth%20backups/");
        assert!(folder_url("file:///etc").is_err() && folder_url("").is_err());
        assert_eq!(describe("hummoth-PC-20261224-140500.json"), "24 December 2026, 14:05 · PC");
        assert!(!is_backup("hummoth-../../x.json") && !is_backup("notes.json"));
        let xml = "<d:multistatus><d:response><d:href>/dav/Hummoth%20backups/</d:href></d:response><D:response><D:href>/dav/Hummoth%20backups/hummoth-PC-20261224-140500.json</D:href></D:response></d:multistatus>";
        assert_eq!(listed(xml), ["hummoth-PC-20261224-140500.json"]);
        let plan = Plan { place: Place::Folder { path: "/x".into() }, every_days: 1, last: 0, trouble: None };
        assert!(plan.due(86_400_000) && !plan.due(86_399_999) && !Plan::default().due(i64::MAX / 2));
    }

    fn library() -> (std::sync::Arc<Library>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hummoth-backup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("out")).unwrap();
        (Library::open(dir.join("Library.json")), dir)
    }

    #[tokio::test]
    async fn a_folder_keeps_the_newest_and_leaves_other_files_alone() {
        let (lib, dir) = library();
        let out = dir.join("out");
        let device: String = whoami().chars().filter(char::is_ascii_alphanumeric).take(16).collect();
        for day in 1..=9 {
            std::fs::write(out.join(format!("hummoth-{device}-202601{day:02}-000000.json")), "{}").unwrap();
        }
        std::fs::write(out.join("hummoth-Other-20250101-000000.json"), "{}").unwrap();
        std::fs::write(out.join("mine.json"), "{}").unwrap();
        let place = Place::Folder { path: out.to_string_lossy().into_owned() };
        Plan { place: place.clone(), every_days: 1, ..Plan::default() }.save(&lib).unwrap();
        let http = reqwest::Client::new();
        let plan = run(&lib, &http).await.unwrap();
        assert!(plan.last > 0 && plan.trouble.is_none());
        let names = list(&http, &place).await.unwrap();
        assert_eq!(names.iter().filter(|n| n.contains(&device)).count(), KEEP);
        assert!(names.iter().any(|n| n.contains("Other")) && out.join("mine.json").exists());
        let newest = names.iter().find(|n| n.contains(&device)).unwrap();
        lib.import_json(&fetch(&http, &place, newest).await.unwrap()).await.unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    // a tiny server that remembers what it's given and only knows one password
    #[tokio::test]
    async fn a_webdav_server_takes_and_returns_a_backup() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut files: Vec<(String, Vec<u8>)> = Vec::new();
            while let Ok((mut peer, _)) = listener.accept().await {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let (head, mut body) = loop {
                    let n = peer.read(&mut buf).await.unwrap();
                    got.extend_from_slice(&buf[..n]);
                    if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (String::from_utf8_lossy(&got[..at]).to_string(), got[at + 4..].to_vec());
                    }
                };
                let long = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse::<usize>().ok()).unwrap_or(0);
                while body.len() < long {
                    let n = peer.read(&mut buf).await.unwrap();
                    body.extend_from_slice(&buf[..n]);
                }
                let mut first = head.split(' ');
                let (method, path) = (first.next().unwrap(), first.next().unwrap().to_string());
                let (status, answer) = if !head.contains("bWU6c2VjcmV0") {
                    ("401 No", Vec::new())
                } else {
                    match method {
                        "PUT" => {
                            files.push((path, body));
                            ("201 Made", Vec::new())
                        }
                        "PROPFIND" => ("207 Many", files.iter().map(|(p, _)| format!("<d:href>{p}</d:href>")).collect::<String>().into_bytes()),
                        "GET" => ("200 OK", files.iter().find(|(p, _)| *p == path).unwrap().1.clone()),
                        _ => ("201 Made", Vec::new()),
                    }
                };
                let _ = peer.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len()).as_bytes()).await;
                let _ = peer.write_all(&answer).await;
            }
        });
        let (lib, dir) = library();
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let place = |password: &str| Place::WebDav { url: format!("http://{address}/dav"), user: "me".into(), password: password.into() };
        Plan { place: place("secret"), ..Plan::default() }.save(&lib).unwrap();
        run(&lib, &http).await.unwrap();
        let names = list(&http, &place("secret")).await.unwrap();
        assert_eq!(names.len(), 1);
        let raw = fetch(&http, &place("secret"), &names[0]).await.unwrap();
        assert!(raw.contains("\"songs\"") && !raw.contains("secret"));
        assert!(list(&http, &place("wrong")).await.unwrap_err().contains("password"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
