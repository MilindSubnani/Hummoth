use crate::audio::stream::StreamBuffer;
use crate::backend::{Playable, StreamMeta};
use mochy_core::lyrics::models::Lyrics;
use mochy_core::youtube::models::SongItem;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

pub(crate) const SOURCE: &str = "download";

#[derive(Clone)]
pub(crate) enum Status {
    Downloading { bytes: u64, total: Option<u64> },
    Ready { bytes: u64 },
    Failed(String),
}

#[derive(Clone)]
pub(crate) struct Download {
    pub song: SongItem,
    pub status: Status,
    pub has_lyrics: bool,
    pub cover_file: Option<String>,
}

#[derive(Clone)]
pub(crate) struct DownloadPlaylist {
    pub id: String,
    pub title: String,
    pub songs: Vec<SongItem>,
    pub cover: Option<String>,
    pub cover_file: Option<String>,
}

struct Entry {
    row: Download,
    generation: u64,
    cancel: Option<oneshot::Sender<()>>,
}

pub(crate) struct Downloads {
    root: PathBuf,
    entries: Mutex<BTreeMap<String, Entry>>,
    playlists: Mutex<Vec<DownloadPlaylist>>,
    manual_lyrics: Mutex<BTreeMap<String, Lyrics>>,
    serial: AtomicU64,
}

pub(crate) fn supported(song: &SongItem) -> bool {
    song.source.is_none() && video_id(&song.id)
}

pub(crate) fn original_song(mut song: SongItem) -> SongItem {
    if song.source.as_deref() == Some(SOURCE) {
        song.source = None;
    }
    song
}

fn video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

impl Downloads {
    pub fn new(profile: &Path) -> Self {
        Self {
            root: profile.join("Downloads"), entries: Mutex::new(BTreeMap::new()),
            playlists: Mutex::new(Vec::new()), manual_lyrics: Mutex::new(BTreeMap::new()), serial: AtomicU64::new(1),
        }
    }

    pub fn load_saved(&self) {
        *self.manual_lyrics.lock().unwrap() = fs::read(self.manual_lyrics_path()).ok()
            .and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let mut entries = BTreeMap::new();
        for dir in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            if !dir.file_type().is_ok_and(|ty| ty.is_dir()) {
                continue;
            }
            let name = dir.file_name();
            let name = name.to_string_lossy();
            if let Some((pid, serial)) = name.strip_prefix(".pending-").and_then(|part| part.split_once('-')) {
                if pid.parse::<u32>().is_ok() && serial.parse::<u64>().is_ok()
                    && dir.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(86_400)) {
                    let _ = fs::remove_dir_all(dir.path());
                }
                continue;
            }
            if !video_id(&name) {
                continue;
            }
            let path = dir.path();
            let Ok(data) = fs::read(path.join("track.json")) else { continue };
            let Ok(meta) = serde_json::from_slice::<serde_json::Value>(&data) else { continue };
            let Ok(song) = serde_json::from_value::<SongItem>(meta["song"].clone()) else { continue };
            let Ok(file) = fs::metadata(path.join("audio")) else { continue };
            let bytes = file.len();
            if song.id == name && file.is_file() && bytes > 0 && meta["bytes"].as_u64() == Some(bytes) {
                let has_lyrics = read_lyrics(&path).is_some();
                let cover_file = saved_cover(path.join("cover.jpg"));
                entries.insert(song.id.clone(), Entry { row: Download { song, status: Status::Ready { bytes }, has_lyrics, cover_file }, generation: 0, cancel: None });
            }
        }
        *self.entries.lock().unwrap() = entries;
        let playlists = fs::read(self.root.join("playlists.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).ok())
            .unwrap_or_default().into_iter().filter_map(|value| {
                let id = value["id"].as_str()?.to_owned();
                let cover_file = playlist_cover_name(&id).and_then(|name| saved_cover(self.root.join(name)));
                Some(DownloadPlaylist {
                    id, cover_file,
                    title: value["title"].as_str()?.to_owned(),
                    songs: serde_json::from_value(value["songs"].clone()).ok()?,
                    cover: value["cover"].as_str().map(str::to_owned),
                })
            }).collect();
        *self.playlists.lock().unwrap() = playlists;
    }

    pub fn rows(&self) -> Vec<Download> {
        let manual = self.manual_lyrics.lock().unwrap();
        let entries = self.entries.lock().unwrap();
        entries.values().map(|entry| {
            let mut row = entry.row.clone();
            row.has_lyrics |= manual.contains_key(&lyric_key(&row.song));
            row
        }).collect()
    }

    fn manual_lyrics_path(&self) -> PathBuf {
        self.root.with_file_name("ManualLyrics.json")
    }

    pub fn manual_lyrics(&self, song: &SongItem) -> Option<Lyrics> {
        self.manual_lyrics.lock().unwrap().get(&lyric_key(song)).cloned()
    }

    pub fn save_manual_lyrics(&self, song: &SongItem, lyrics: Lyrics) -> io::Result<()> {
        let mut current = self.manual_lyrics.lock().unwrap();
        let mut updated = current.clone();
        updated.insert(lyric_key(song), lyrics);
        self.write_index(&self.manual_lyrics_path(), &serde_json::to_vec(&updated)?)?;
        *current = updated;
        Ok(())
    }

    fn translation_path(&self, id: &str, language: &str) -> Option<PathBuf> {
        (video_id(id) && !language.is_empty() && language.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'-'))
            .then(|| self.root.with_file_name("TranslatedLyrics").join(format!("{id}-{language}.json")))
    }

    pub fn translated_lyrics(&self, id: &str, language: &str) -> Option<Lyrics> {
        let bytes = fs::read(self.translation_path(id, language)?).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn cache_translation(&self, id: &str, language: &str, lyrics: &Lyrics) -> io::Result<()> {
        let path = self.translation_path(id, language)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid song or language"))?;
        self.write_index(&path, &serde_json::to_vec(lyrics)?)
    }

    pub fn playlists(&self) -> Vec<DownloadPlaylist> {
        self.playlists.lock().unwrap().clone()
    }

    pub fn song_cover(&self, song: &SongItem) -> String {
        if matches!(song.source.as_deref(), None | Some(SOURCE)) {
            if let Some(cover) = self.entries.lock().unwrap().get(&song.id).and_then(|entry| entry.row.cover_file.clone()) {
                return cover;
            }
        }
        song.thumbnail.clone()
    }

    pub fn update_playlist(&self, id: &str, replacement: Option<DownloadPlaylist>) -> io::Result<()> {
        let mut playlists = self.playlists.lock().unwrap();
        let mut updated = playlists.clone();
        let removing = replacement.is_none();
        if let Some(index) = updated.iter().position(|playlist| playlist.id == id) {
            if let Some(mut playlist) = replacement {
                playlist.cover_file = updated[index].cover_file.clone();
                updated[index] = playlist;
            } else {
                updated.remove(index);
            }
        } else if let Some(playlist) = replacement {
            updated.push(playlist);
        } else {
            return Ok(());
        }
        let json = serde_json::to_vec(&updated.iter().map(|p| json!({
            "id": p.id, "title": p.title, "songs": p.songs, "cover": p.cover,
        })).collect::<Vec<_>>())?;
        self.write_index(&self.root.join("playlists.json"), &json)?;
        *playlists = updated;
        if removing {
            if let Some(name) = playlist_cover_name(id) {
                let _ = fs::remove_file(self.root.join(name));
            }
        }
        Ok(())
    }

    pub fn save_playlist_cover(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        let mut playlists = self.playlists.lock().unwrap();
        let Some(row) = playlists.iter_mut().find(|p| p.id == id) else { return Ok(()) };
        let name = playlist_cover_name(id).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid playlist ID"))?;
        let path = self.root.join(name);
        self.write_index(&path, bytes)?;
        row.cover_file = saved_cover(path);
        Ok(())
    }

    pub fn save_track_cover(&self, song: &SongItem, bytes: &[u8]) -> io::Result<()> {
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get_mut(&song.id).filter(|e| matches!(e.row.status, Status::Ready { .. })) {
            let path = self.root.join(&song.id).join("cover.jpg");
            self.write_index(&path, bytes)?;
            entry.row.cover_file = saved_cover(path);
        }
        Ok(())
    }

    fn write_index(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let parent = path.parent().expect("download index has a parent");
        fs::create_dir_all(parent)?;
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(".index-{}-{serial}.tmp", std::process::id()));
        let result = (|| {
            let mut file = File::create_new(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub fn ready_without_lyrics(&self, song: &SongItem) -> bool {
        matches!(song.source.as_deref(), None | Some(SOURCE)) && self.manual_lyrics(song).is_none() && self.entries.lock().unwrap().get(&song.id)
            .is_some_and(|entry| matches!(entry.row.status, Status::Ready { .. }) && !entry.row.has_lyrics)
    }

    pub fn lyrics(&self, song: &SongItem) -> Option<Lyrics> {
        if !matches!(song.source.as_deref(), None | Some(SOURCE)) {
            return None;
        }
        let entries = self.entries.lock().unwrap();
        if !entries.get(&song.id)?.row.has_lyrics {
            return None;
        }
        read_lyrics(&self.root.join(&song.id))
    }

    pub fn save_lyrics(&self, song: &SongItem, lyrics: &Lyrics, only_missing: bool) -> io::Result<bool> {
        if !matches!(song.source.as_deref(), None | Some(SOURCE)) || lyrics.lines.is_empty() {
            return Ok(false);
        }
        let mut entries = self.entries.lock().unwrap();
        let Some(entry) = entries.get_mut(&song.id).filter(|e| matches!(e.row.status, Status::Ready { .. }) && (!only_missing || !e.row.has_lyrics)) else { return Ok(false) };
        self.write_index(&self.root.join(&song.id).join("lyrics.json"), &serde_json::to_vec(lyrics)?)?;
        entry.row.has_lyrics = true;
        Ok(true)
    }

    pub fn begin(&self, song: SongItem) -> Option<(u64, oneshot::Receiver<()>)> {
        if !supported(&song) {
            return None;
        }
        let mut entries = self.entries.lock().unwrap();
        if entries.get(&song.id).is_some_and(|e| !matches!(e.row.status, Status::Failed(_))) {
            return None;
        }
        let generation = self.serial.fetch_add(1, Ordering::Relaxed);
        let (cancel, receiver) = oneshot::channel();
        entries.insert(song.id.clone(), Entry {
            row: Download { song, status: Status::Downloading { bytes: 0, total: None }, has_lyrics: false, cover_file: None },
            generation,
            cancel: Some(cancel),
        });
        Some((generation, receiver))
    }

    pub fn cancel_or_delete(&self, id: &str, cancel: bool) -> io::Result<()> {
        let mut entries = self.entries.lock().unwrap();
        let Some(entry) = entries.get(id) else { return Ok(()) };
        if cancel != matches!(entry.row.status, Status::Downloading { .. }) {
            return Ok(());
        }
        let trash = if matches!(entry.row.status, Status::Ready { .. }) {
            let trash = self.pending_path(self.serial.fetch_add(1, Ordering::Relaxed));
            match fs::rename(self.root.join(id), &trash) {
                Ok(()) => Some(trash),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        if let Some(cancel) = entries.remove(id).and_then(|e| e.cancel) {
            let _ = cancel.send(());
        }
        drop(entries);
        if let Some(path) = trash {
            let _ = fs::remove_dir_all(path);
        }
        Ok(())
    }

    fn pending_path(&self, generation: u64) -> PathBuf {
        self.root.join(format!(".pending-{}-{generation}", std::process::id()))
    }

    pub fn pending(&self, generation: u64) -> io::Result<Pending> {
        fs::create_dir_all(&self.root)?;
        let path = self.pending_path(generation);
        fs::create_dir(&path)?;
        Ok(Pending(path))
    }

    pub fn progress(&self, id: &str, generation: u64, bytes: u64, total: Option<u64>) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            entry.row.status = Status::Downloading { bytes, total };
        }
    }

    pub fn fail(&self, id: &str, generation: u64, message: String) {
        if let Some(entry) = self.entries.lock().unwrap().get_mut(id).filter(|e| e.generation == generation) {
            entry.row.status = Status::Failed(message);
            entry.cancel = None;
        }
    }

    pub fn commit(&self, song: &SongItem, generation: u64, pending: &Pending, meta: &StreamMeta, duration: Option<f64>, bytes: u64) -> io::Result<()> {
        if bytes == 0 || fs::metadata(pending.audio())?.len() != bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Incomplete audio file"));
        }
        let mut index = File::create(pending.0.join("track.json"))?;
        serde_json::to_writer(&mut index, &json!({
            "song": song, "bytes": bytes, "duration": duration,
            "loudness": meta.loudness_db, "codec": meta.codec,
            "mime": meta.mime, "sampleRate": meta.sample_rate, "bitrate": meta.bitrate,
        }))?;
        index.sync_all()?;
        drop(index);
        let has_lyrics = read_lyrics(&pending.0).is_some();
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get_mut(&song.id).filter(|e| e.generation == generation) {
            let destination = self.root.join(&song.id);
            let stale = self.pending_path(self.serial.fetch_add(1, Ordering::Relaxed));
            let replaced = match fs::rename(&destination, &stale) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error),
            };
            if let Err(error) = fs::rename(&pending.0, &destination) {
                if replaced {
                    let _ = fs::rename(&stale, &destination);
                }
                return Err(error);
            }
            entry.row.status = Status::Ready { bytes };
            entry.row.has_lyrics = has_lyrics;
            entry.row.cover_file = saved_cover(destination.join("cover.jpg"));
            entry.cancel = None;
            drop(entries);
            if replaced {
                let _ = fs::remove_dir_all(stale);
            }
        }
        Ok(())
    }

    pub fn playable(&self, song: &SongItem) -> Option<Playable> {
        if !matches!(song.source.as_deref(), None | Some(SOURCE)) {
            return None;
        }
        let entries = self.entries.lock().unwrap();
        let Status::Ready { bytes } = entries.get(&song.id)?.row.status else { return None };
        let path = self.root.join(&song.id);
        let buffer = StreamBuffer::from_file(path.join("audio"))?;
        if buffer.len() != bytes {
            return None;
        }
        let index = fs::read(path.join("track.json")).ok()?;
        let index: serde_json::Value = serde_json::from_slice(&index).ok()?;
        let loudness_db = index["loudness"].as_f64();
        Some(Playable {
            buffer, duration: index["duration"].as_f64(), loudness_db,
            meta: StreamMeta {
                provider: "Downloads".into(), codec: index["codec"].as_str().unwrap_or("").to_string(),
                mime: index["mime"].as_str().map(str::to_string), sample_rate: index["sampleRate"].as_i64(),
                bitrate: index["bitrate"].as_i64(), loudness_db, file_size: Some(bytes),
                media_id: song.id.clone(), device: None,
            },
        })
    }
}

pub(crate) fn lyric_key(song: &SongItem) -> String {
    let source = song.source.as_deref().filter(|&source| source != SOURCE).unwrap_or("");
    format!("{}:{source}{}", source.len(), song.id)
}

fn read_lyrics(directory: &Path) -> Option<Lyrics> {
    let lyrics: Lyrics = serde_json::from_slice(&fs::read(directory.join("lyrics.json")).ok()?).ok()?;
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

fn saved_cover(path: PathBuf) -> Option<String> {
    let meta = fs::metadata(&path).ok()?;
    (meta.is_file() && meta.len() > 0).then(|| path.to_string_lossy().into_owned())
}

fn playlist_cover_name(id: &str) -> Option<String> {
    (!id.is_empty() && id.len() <= 192 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_:".contains(&c)))
        .then(|| format!("playlist-{}.jpg", id.replace(':', "~")))
}

pub(crate) fn offline_song(entry: &Download) -> Option<SongItem> {
    if !matches!(entry.status, Status::Ready { .. }) {
        return None;
    }
    let mut song = entry.song.clone();
    song.source = Some(SOURCE.into());
    Some(song)
}

pub(crate) struct Pending(PathBuf);

impl Pending {
    pub fn audio(&self) -> PathBuf {
        self.0.join("audio")
    }

    pub fn write_lyrics(&self, lyrics: &Lyrics) -> io::Result<()> {
        let mut file = File::create(self.0.join("lyrics.json"))?;
        serde_json::to_writer(&mut file, lyrics)?;
        file.sync_all()
    }

    pub fn write_cover(&self, bytes: &[u8]) -> io::Result<()> {
        let mut file = File::create(self.0.join("cover.jpg"))?;
        if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(self.0.join("cover.jpg"));
            return Err(error);
        }
        Ok(())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct FileTarget<'a> {
    pub file: File,
    pub bytes: u64,
    pub total: Option<u64>,
    last_update: Instant,
    report: &'a (dyn Fn(u64, Option<u64>) + Sync),
}

impl<'a> FileTarget<'a> {
    pub fn new(file: File, report: &'a (dyn Fn(u64, Option<u64>) + Sync)) -> Self {
        Self { file, bytes: 0, total: None, last_update: Instant::now(), report }
    }

    pub fn write(&mut self, chunk: &[u8]) -> io::Result<()> {
        self.file.write_all(chunk)?;
        self.bytes += chunk.len() as u64;
        if self.last_update.elapsed() >= Duration::from_millis(150) {
            (self.report)(self.bytes, self.total);
            self.last_update = Instant::now();
        }
        Ok(())
    }
}
