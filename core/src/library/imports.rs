// playlists on their way in from another service, saved after every few songs so one that's stopped or cut off carries on later

use super::{new_playlist_id, Library, LocalPlaylist, StoreData};
use crate::importer::{ImportedPlaylist, ImportedTrack};
use crate::youtube::models::SongItem;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const FIELD: &str = "imports";
// liked songs go to the likes instead of a playlist, so their import has this for an id
pub const LIKED: &str = "liked";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Import {
    // the playlist the songs go into
    pub id: String,
    pub name: String,
    pub source: String,
    // still to look for, in the playlist's order
    pub left: Vec<ImportedTrack>,
    // looked for without a good match, waiting for someone to pick one or let it go
    pub missing: Vec<ImportedTrack>,
    // keys of every song dealt with, so an update only brings what's new
    pub done: Vec<String>,
}

impl Import {
    pub fn total(&self) -> usize {
        self.left.len() + self.done.len()
    }

    pub fn added(&self) -> usize {
        self.done.len().saturating_sub(self.missing.len())
    }
}

fn read(store: &StoreData) -> Vec<Import> {
    let mut imports: Vec<Import> = store.extra.get(FIELD).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    // a deleted playlist takes its import with it
    imports.retain(|i| i.id == LIKED || store.playlists.iter().any(|p| p.id == i.id));
    imports
}

fn write(store: &mut StoreData, imports: &[Import]) -> Result<(), String> {
    store.extra.insert(FIELD.into(), serde_json::to_value(imports).map_err(|e| e.to_string())?);
    Ok(())
}

impl Library {
    pub async fn imports(&self) -> Vec<Import> {
        read(&*self.data.read().await)
    }

    // gets a playlist ready to fill; update adds to the one imported from the same place before, and nothing already there is ever taken out
    pub async fn begin_import(&self, playlist: ImportedPlaylist, update: bool) -> Result<Import, String> {
        let mut current = self.data.write().await;
        let mut store = current.clone();
        let mut imports = read(&store);
        let before = imports.iter().position(|i| i.source == playlist.source && (update || playlist.liked));
        let mut import = match before {
            Some(at) => imports.remove(at),
            None => Import { id: if playlist.liked { LIKED.into() } else { new_playlist_id() }, name: playlist.name.clone(), source: playlist.source, ..Import::default() },
        };
        // likes from two different files share the one list
        if playlist.liked {
            if let Some(at) = imports.iter().position(|i| i.id == LIKED) {
                import = imports.remove(at);
            }
        }
        let mut known: HashSet<String> = import.done.iter().cloned().chain(import.left.iter().map(ImportedTrack::key)).collect();
        import.left.extend(playlist.tracks.into_iter().filter(|t| known.insert(t.key())));
        if !playlist.liked && before.is_none() {
            store.playlists.push(LocalPlaylist {
                id: import.id.clone(),
                name: playlist.name,
                created_at: Self::now_ms(),
                song_ids: Vec::new(),
                is_pinned: true,
                cover: None,
                description: None,
                extra: HashMap::new(),
            });
        }
        imports.push(import.clone());
        write(&mut store, &imports)?;
        self.commit(&mut current, store)?;
        Ok(import)
    }

    // files the next few songs of an import, found or not, all in one save
    pub async fn import_found(&self, id: &str, found: Vec<(ImportedTrack, Option<SongItem>)>) -> Result<Option<Import>, String> {
        self.change_import(id, |import, songs| {
            for (track, song) in found {
                let key = track.key();
                import.left.retain(|t| t.key() != key);
                if !import.done.contains(&key) {
                    import.done.push(key);
                }
                match song {
                    Some(song) => songs.push(song),
                    None => import.missing.push(track),
                }
            }
        })
        .await
    }

    // a missing song someone picked a match for, or let go
    pub async fn settle_missing(&self, id: &str, track: &ImportedTrack, song: Option<SongItem>) -> Result<Option<Import>, String> {
        self.change_import(id, |import, songs| {
            if let Some(at) = import.missing.iter().position(|t| t == track) {
                import.missing.remove(at);
                songs.extend(song);
            }
        })
        .await
    }

    // none when the playlist was deleted meanwhile
    async fn change_import(&self, id: &str, change: impl FnOnce(&mut Import, &mut Vec<SongItem>)) -> Result<Option<Import>, String> {
        let mut current = self.data.write().await;
        let mut store = current.clone();
        let mut imports = read(&store);
        let Some(import) = imports.iter_mut().find(|i| i.id == id) else { return Ok(None) };
        let mut songs = Vec::new();
        change(import, &mut songs);
        let import = import.clone();
        let now = Self::now_ms();
        for song in &songs {
            let entry = Self::upsert_song(&mut store, song);
            if id == LIKED && entry.liked_at.is_none() {
                entry.liked_at = Some(now);
                Self::journal(&mut store, "like", &song.id, now, 0);
            }
        }
        if let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == id) {
            for song in songs {
                if !playlist.song_ids.contains(&song.id) {
                    playlist.song_ids.push(song.id);
                }
            }
        }
        write(&mut store, &imports)?;
        self.commit(&mut current, store)?;
        Ok(Some(import))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube::models::ArtistRef;
    use std::path::PathBuf;

    fn track(title: &str) -> ImportedTrack {
        ImportedTrack { title: title.into(), artist: "Band".into(), ..Default::default() }
    }

    fn song(id: &str) -> SongItem {
        SongItem { id: id.into(), title: id.into(), artists: vec![ArtistRef { name: "Band".into(), id: None }], album: None, duration: Some(200), thumbnail: String::new(), explicit: false, music_video_type: None, source: None }
    }

    fn playlist(source: &str, titles: &[&str]) -> ImportedPlaylist {
        ImportedPlaylist { name: "Road Trip".into(), source: source.into(), tracks: titles.iter().map(|t| track(t)).collect(), ..Default::default() }
    }

    fn library() -> (PathBuf, std::sync::Arc<Library>) {
        let path = std::env::temp_dir().join(format!("hummoth-import-{}", uuid::Uuid::new_v4())).join("Library.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        (path.clone(), Library::open(path))
    }

    async fn songs_in(lib: &Library, id: &str) -> Vec<String> {
        lib.playlist_songs(id).await.unwrap().3.into_iter().map(|s| s.id).collect()
    }

    #[tokio::test]
    async fn a_stopped_import_carries_on_after_a_restart() {
        let (path, lib) = library();
        let import = lib.begin_import(playlist("spotify:playlist:1", &["a", "b", "c"]), false).await.unwrap();
        lib.import_found(&import.id, vec![(track("a"), Some(song("A"))), (track("b"), None)]).await.unwrap();
        drop(lib);
        let lib = Library::open(path);
        let saved = lib.imports().await.remove(0);
        assert_eq!((saved.left.clone(), saved.missing.clone(), saved.added(), saved.total()), (vec![track("c")], vec![track("b")], 1, 3));
        lib.import_found(&import.id, vec![(track("c"), Some(song("C")))]).await.unwrap();
        assert_eq!(songs_in(&lib, &import.id).await, ["A", "C"]);
        let done = lib.settle_missing(&import.id, &track("b"), Some(song("B"))).await.unwrap().unwrap();
        assert!(done.left.is_empty() && done.missing.is_empty() && done.added() == 3);
        assert_eq!(songs_in(&lib, &import.id).await, ["A", "C", "B"]);
    }

    #[tokio::test]
    async fn importing_again_updates_or_copies_and_never_removes() {
        let (_, lib) = library();
        let first = lib.begin_import(playlist("spotify:playlist:1", &["a", "b"]), false).await.unwrap();
        lib.import_found(&first.id, vec![(track("a"), Some(song("A"))), (track("b"), Some(song("B")))]).await.unwrap();
        // the source lost "a" and gained "c"
        let again = lib.begin_import(playlist("spotify:playlist:1", &["b", "c"]), true).await.unwrap();
        assert_eq!((again.id.as_str(), again.left.clone()), (first.id.as_str(), vec![track("c")]));
        assert_eq!(songs_in(&lib, &first.id).await, ["A", "B"]);
        let copy = lib.begin_import(playlist("spotify:playlist:1", &["b", "c"]), false).await.unwrap();
        assert!(copy.id != first.id && copy.left.len() == 2);
        assert_eq!(lib.snapshot().await.playlists.len(), 2);
    }

    #[tokio::test]
    async fn liked_songs_become_likes_without_touching_old_ones() {
        let (_, lib) = library();
        lib.toggle_like(song("OLD")).await.unwrap();
        let import = lib.begin_import(ImportedPlaylist { liked: true, ..playlist("file:liked:x", &["old", "new"]) }, false).await.unwrap();
        lib.import_found(&import.id, vec![(track("old"), Some(song("OLD"))), (track("new"), Some(song("NEW")))]).await.unwrap();
        assert!(lib.is_liked("OLD").await && lib.is_liked("NEW").await);
        assert!(lib.snapshot().await.playlists.is_empty());
    }

    #[tokio::test]
    async fn a_playlist_deleted_halfway_stays_deleted() {
        let (_, lib) = library();
        let import = lib.begin_import(playlist("spotify:playlist:1", &["a"]), false).await.unwrap();
        lib.delete_playlist(&import.id).await.unwrap();
        assert_eq!(lib.import_found(&import.id, vec![(track("a"), Some(song("A")))]).await.unwrap(), None);
        assert!(lib.imports().await.is_empty() && lib.snapshot().await.playlists.is_empty());
    }

    #[tokio::test]
    async fn a_song_listed_twice_is_looked_for_once() {
        let (_, lib) = library();
        assert_eq!(lib.begin_import(playlist("x", &["a", "A", "a"]), false).await.unwrap().left.len(), 1);
    }
}
