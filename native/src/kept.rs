// songs from the internet kept on this device once they've played, so hearing one again costs no internet, the longest unheard making room for new ones

use crate::audio::stream::StreamBuffer;
use crate::backend::{Playable, StreamMeta};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

// about three hundred songs
const LIMIT: u64 = 1 << 30;

pub fn folder() -> PathBuf {
    // an iphone backs up everything but its caches folder, and empties that one itself when it runs out of room
    #[cfg(target_os = "ios")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Library").join("Caches").join("songs");
    }
    mochy_core::profiles::base_dir().join("cache").join("songs")
}

// only youtube's own ids, which are safe as file names
fn path(folder: &Path, id: &str, best: bool) -> Option<PathBuf> {
    let plain = !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| folder.join(format!("{id}.{}", if best { "best" } else { "light" })))
}

// the better one is taken whichever was asked for, since it's here already
pub fn find(folder: &Path, id: &str, best: bool) -> Option<Playable> {
    [true, false].into_iter().filter(|kind| *kind || !best).find_map(|kind| {
        let path = path(folder, id, kind)?;
        let about: Value = serde_json::from_slice(&fs::read(path.with_extension("json")).ok()?).ok()?;
        let buffer = StreamBuffer::from_file(path.clone())?;
        if about["best"].as_bool() != Some(kind) || about["bytes"].as_u64() != Some(buffer.len()) {
            return None;
        }
        // heard just now, so it's the last to go
        let _ = fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
        let text = |name: &str| about[name].as_str().map(str::to_string);
        let loudness_db = about["loudness"].as_f64();
        Some(Playable {
            duration: about["duration"].as_f64(),
            loudness_db,
            meta: StreamMeta {
                provider: "YouTube Music".into(), codec: text("codec").unwrap_or_default(), mime: text("mime"), sample_rate: about["sampleRate"].as_i64(),
                bitrate: about["bitrate"].as_i64(), loudness_db, file_size: Some(buffer.len()), media_id: id.into(), device: None,
            },
            buffer,
        })
    })
}

// losing one only means downloading it again, so nothing here is worth a word when it fails
pub fn keep(folder: &Path, id: &str, best: bool, song: &Arc<StreamBuffer>, meta: &StreamMeta, duration: Option<f64>) {
    keep_within(folder, id, best, song, meta, duration, LIMIT);
}

fn keep_within(folder: &Path, id: &str, best: bool, song: &Arc<StreamBuffer>, meta: &StreamMeta, duration: Option<f64>, limit: u64) {
    let Some(path) = path(folder, id, best).filter(|_| song.len() > 0 && song.len() < limit / 4) else { return };
    let half = path.with_extension("part");
    let about = json!({ "best": best, "bytes": song.len(), "codec": meta.codec, "mime": meta.mime, "sampleRate": meta.sample_rate, "bitrate": meta.bitrate, "loudness": meta.loudness_db, "duration": duration });
    let written = fs::create_dir_all(folder).and_then(|()| song.save(&half)).and_then(|()| fs::rename(&half, &path)).and_then(|()| fs::write(path.with_extension("json"), about.to_string()));
    if written.is_err() {
        let _ = fs::remove_file(&half);
        return forget(folder, id);
    }
    // the other quality of the same song isn't needed beside it
    if let Some(other) = self::path(folder, id, !best) {
        let _ = fs::remove_file(other);
    }
    make_room(folder, limit);
}

pub fn forget(folder: &Path, id: &str) {
    for file in [path(folder, id, true), path(folder, id, false)].into_iter().flatten() {
        let _ = fs::remove_file(&file);
        let _ = fs::remove_file(file.with_extension("json"));
    }
}

fn make_room(folder: &Path, limit: u64) {
    let Ok(all) = fs::read_dir(folder) else { return };
    let mut songs: Vec<(SystemTime, u64, PathBuf)> = all.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "best" || e == "light"))
        .filter_map(|p| { let about = p.metadata().ok()?; Some((about.modified().ok()?, about.len(), p)) }).collect();
    let mut total: u64 = songs.iter().map(|s| s.1).sum();
    songs.sort();
    for (_, bytes, song) in songs {
        if total <= limit {
            break;
        }
        let _ = fs::remove_file(&song);
        let _ = fs::remove_file(song.with_extension("json"));
        total -= bytes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_kept_found_again_and_make_room() {
        let dir = std::env::temp_dir().join(format!("hummoth-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let song = |bytes: usize| { let b = StreamBuffer::new(); b.push(&vec![7; bytes]); b.finish(true); b };
        let meta = StreamMeta { codec: "AAC".into(), loudness_db: Some(-3.5), ..StreamMeta::default() };
        keep_within(&dir, "aaaaaaaaaaa", false, &song(1000), &meta, Some(12.5), 10_000);
        assert!(find(&dir, "aaaaaaaaaaa", true).is_none(), "a light one isn't what was asked for");
        let found = find(&dir, "aaaaaaaaaaa", false).unwrap();
        assert_eq!((found.buffer.len(), found.duration, found.loudness_db, found.meta.codec.as_str()), (1000, Some(12.5), Some(-3.5), "AAC"));
        keep_within(&dir, "aaaaaaaaaaa", true, &song(2000), &meta, None, 10_000);
        assert_eq!(find(&dir, "aaaaaaaaaaa", false).unwrap().buffer.len(), 2000);
        // the one heard longest ago goes first
        for n in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(15));
            keep_within(&dir, &format!("{n}bbbbbbbbbb"), true, &song(2000), &meta, None, 10_000);
        }
        assert!(find(&dir, "aaaaaaaaaaa", false).is_none() && find(&dir, "0bbbbbbbbbb", true).is_some() && find(&dir, "4bbbbbbbbbb", true).is_some());
        // too big to be worth it, a name that isn't an id, and one cut short on disk
        keep_within(&dir, "ccccccccccc", true, &song(3000), &meta, None, 10_000);
        keep_within(&dir, "../escape", true, &song(10), &meta, None, 10_000);
        fs::write(dir.join("4bbbbbbbbbb.best"), b"short").unwrap();
        assert!(find(&dir, "ccccccccccc", true).is_none() && find(&dir, "../escape", true).is_none() && find(&dir, "4bbbbbbbbbb", true).is_none());
        forget(&dir, "1bbbbbbbbbb");
        assert!(find(&dir, "1bbbbbbbbbb", true).is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
