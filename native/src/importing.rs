// the background half of importing playlists, one import at a time, saved after every few songs so stopping or losing the connection loses nothing

use mochy_core::importer::{self, ImportedPlaylist, ImportedTrack};
use mochy_core::library::imports::Import;
use mochy_core::library::Library;
use mochy_core::youtube::account;
use mochy_core::youtube::innertube::{InnerTube, SIGNED_OUT};
use mochy_core::youtube::models::{PlaylistItem, SongItem};
use std::sync::{Arc, Mutex};

// songs looked up side by side, few enough that youtube music doesn't slow the app down for asking too much
const TOGETHER: usize = 5;
const CSV_LIMIT: u64 = 32 * 1024 * 1024;

// what the sign-in window ends with when it's closed before anyone signed in
pub const CLOSED: i32 = 3;
pub const CAN_SIGN_IN: bool = cfg!(any(windows, target_os = "macos"));

pub enum ImportAsk {
    // the playlists in someone's youtube music account, with the sign-in page first when nobody's signed in
    Account,
    SignOut,
    // these playlists out of the account, with their songs
    Bring(Vec<PlaylistItem>),
    Link(String),
    File,
    // an update adds to what came from the same place before
    Start { playlists: Vec<ImportedPlaylist>, update: bool },
    Resume(String),
    Stop,
    Candidates(ImportedTrack),
    // the song someone picked for one that wasn't found, or none to let it go
    Settle { id: String, track: ImportedTrack, song: Option<SongItem> },
    List,
}

pub enum ImportNews {
    Account(Vec<PlaylistItem>),
    Found(Vec<ImportedPlaylist>),
    Trouble(String),
    // the file picker was closed without a file
    NoFile,
    // every import with something left to do, and the one running now
    List { imports: Vec<Import>, working: Option<String> },
    Candidates { track: ImportedTrack, songs: Result<Vec<SongItem>, String> },
    // a run ended, with what to tell people
    Ended(String),
}

// whether a pasted link is one to bring a playlist over from
pub fn can_import(link: &str) -> bool {
    use mochy_core::youtube::search::{parse_youtube_url, ParsedYouTubeUrl::{Album, Playlist}};
    importer::is_supported_link(link) || matches!(parse_youtube_url(link), Some(Playlist(_) | Album(_)))
}

async fn playlist_at(tube: &InnerTube, link: &str) -> Result<ImportedPlaylist, String> {
    use mochy_core::youtube::search::{parse_youtube_url, ParsedYouTubeUrl};
    let (name, cover, mut songs, mut next, source) = match parse_youtube_url(link) {
        Some(ParsedYouTubeUrl::Playlist(id)) => {
            let page = tube.playlist(&id).await?;
            (page.playlist.title, page.playlist.thumbnail, page.songs, page.continuation, format!("youtube:{id}"))
        }
        Some(ParsedYouTubeUrl::Album(id)) => {
            let page = tube.album(&id).await?;
            (page.album.title, Some(page.album.thumbnail), page.songs, None, format!("youtube:{id}"))
        }
        _ => return importer::fetch(&tube.http, link).await,
    };
    // a hundred songs a page, with an end in sight for a mix that never has one
    for _ in 0..50 {
        let Some(token) = next.take() else { break };
        let (more, after) = tube.playlist_continuation(&token).await?;
        next = after.filter(|_| !more.is_empty());
        songs.extend(more);
    }
    if songs.is_empty() {
        return Err("That playlist is private or empty.".into());
    }
    Ok(from_youtube(name, cover, songs, source))
}

fn from_youtube(name: String, cover: Option<String>, songs: Vec<SongItem>, source: String) -> ImportedPlaylist {
    let tracks = songs
        .into_iter()
        .map(|s| ImportedTrack { artist: s.artist_names(), album: s.album.map(|a| a.name), duration_ms: s.duration.map(|d| d * 1000), video_id: Some(s.id), title: s.title })
        .collect();
    ImportedPlaylist { name, cover, tracks, source, ..Default::default() }
}

// true once there's an account to ask about, false when someone thought better of signing in
async fn open_account(tube: &InnerTube, library: &Library) -> Result<bool, String> {
    if tube.signed_in().await {
        return Ok(true);
    }
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    // waited for on a thread of its own, since someone may take minutes over it
    let ended = tokio::task::spawn_blocking(move || std::process::Command::new(app).arg("--sign-in").status()).await.map_err(|e| e.to_string())?;
    match ended.ok().and_then(|s| s.code()) {
        Some(0) => {
            tube.sign_in(account::read(&library.data_dir())).await;
            Ok(tube.signed_in().await)
        }
        Some(CLOSED) => Ok(false),
        _ => Err("Couldn't open the sign-in page.".into()),
    }
}

async fn close_account(tube: &InnerTube, library: &Library) {
    let _ = account::keep(&library.data_dir(), None);
    tube.sign_in(None).await;
}

#[derive(Default)]
struct Running {
    queue: Vec<String>,
    working: Option<String>,
    stop: bool,
}

#[derive(Default)]
pub struct Importer {
    running: Mutex<Running>,
}

impl Importer {
    fn running(&self) -> std::sync::MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    // what's running now, as its own call so the lock is never held over a wait
    fn working(&self) -> Option<String> {
        self.running().working.clone()
    }

    fn stopping(&self) -> bool {
        self.running().stop
    }

    // moves on to the next import in line, or none when there isn't one or people pressed stop
    fn advance(&self, end: bool) {
        let mut running = self.running();
        if end {
            running.queue.clear();
        }
        running.working = if running.queue.is_empty() { None } else { Some(running.queue.remove(0)) };
    }

    async fn list(&self, library: &Library) -> ImportNews {
        ImportNews::List { imports: library.imports().await, working: self.working() }
    }

    // answers one ask, telling the app through tell as it goes; saved is called after each save so the library page keeps up
    pub async fn handle<S: std::future::Future<Output = ()>>(&self, ask: ImportAsk, library: &Library, tube: &Arc<InnerTube>, tell: impl Fn(ImportNews), saved: impl Fn() -> S) -> Result<(), String> {
        match ask {
            ImportAsk::Link(link) => tell(match playlist_at(tube, &link).await {
                Ok(playlist) => ImportNews::Found(vec![playlist]),
                Err(e) => ImportNews::Trouble(e),
            }),
            ImportAsk::Account => tell(match open_account(tube, library).await {
                Ok(true) => match tube.account_playlists().await {
                    Ok(all) => ImportNews::Account(all),
                    Err(e) => {
                        // signed out somewhere else, so the next try starts from the sign-in page
                        if e == SIGNED_OUT {
                            close_account(tube, library).await;
                        }
                        ImportNews::Trouble(e)
                    }
                },
                Ok(false) => ImportNews::NoFile,
                Err(e) => ImportNews::Trouble(e),
            }),
            ImportAsk::SignOut => {
                close_account(tube, library).await;
                tell(ImportNews::NoFile);
            }
            ImportAsk::Bring(playlists) => {
                let mut found = Vec::new();
                for playlist in playlists {
                    let songs = match tube.account_playlist(&playlist.id).await {
                        Ok(songs) => songs,
                        Err(e) => {
                            tell(ImportNews::Trouble(e));
                            return Ok(());
                        }
                    };
                    if !songs.is_empty() {
                        found.push(ImportedPlaylist { liked: playlist.id == "LM", ..from_youtube(playlist.title, playlist.thumbnail, songs, format!("youtube:{}", playlist.id)) });
                    }
                }
                tell(if found.is_empty() { ImportNews::Trouble("There are no songs in there.".into()) } else { ImportNews::Found(found) });
            }
            ImportAsk::File => tell(match crate::system::pick_file("Choose a playlist file", "Playlist files", &["csv", "txt"]).await {
                None => ImportNews::NoFile,
                Some(path) => match read_file(&path) {
                    Ok(found) => ImportNews::Found(found),
                    Err(e) => ImportNews::Trouble(e),
                },
            }),
            ImportAsk::Start { playlists, update } => {
                let mut ids = Vec::new();
                for playlist in playlists {
                    ids.push(library.begin_import(playlist, update).await?.id);
                }
                self.run(ids, library, tube, tell, saved).await?;
            }
            ImportAsk::Resume(id) => self.run(vec![id], library, tube, tell, saved).await?,
            ImportAsk::Stop => {
                let mut running = self.running();
                running.stop = running.working.is_some();
                running.queue.clear();
            }
            ImportAsk::Candidates(track) => {
                let songs = importer::candidates(tube, &track).await.map_err(|_| "Couldn't search. Check your connection and try again.".to_string());
                tell(ImportNews::Candidates { track, songs });
            }
            ImportAsk::Settle { id, track, song } => {
                library.settle_missing(&id, &track, song).await?;
                saved().await;
                tell(self.list(library).await);
            }
            ImportAsk::List => tell(self.list(library).await),
        }
        Ok(())
    }

    async fn run<S: std::future::Future<Output = ()>>(&self, ids: Vec<String>, library: &Library, tube: &Arc<InnerTube>, tell: impl Fn(ImportNews), saved: impl Fn() -> S) -> Result<(), String> {
        {
            let mut running = self.running();
            for id in ids {
                if running.working.as_ref() != Some(&id) && !running.queue.contains(&id) {
                    running.queue.push(id);
                }
            }
            // the run already going takes these when it's done with its own
            if running.working.is_some() || running.queue.is_empty() {
                return Ok(());
            }
            running.stop = false;
            running.working = Some(running.queue.remove(0));
        }
        let (mut added, mut missing, mut trouble) = (0, 0, None);
        saved().await;
        while let Some(id) = self.working() {
            tell(self.list(library).await);
            let import = library.imports().await.into_iter().find(|i| i.id == id);
            let batch: Vec<ImportedTrack> = import.map(|i| i.left.into_iter().take(TOGETHER).collect()).unwrap_or_default();
            if batch.is_empty() || self.stopping() {
                self.advance(self.stopping());
                continue;
            }
            let lookups: Vec<_> = batch
                .into_iter()
                .map(|track| {
                    let tube = tube.clone();
                    tokio::spawn(async move {
                        let song = importer::find(&tube, &track).await;
                        (track, song)
                    })
                })
                .collect();
            let mut found = Vec::new();
            for lookup in lookups {
                match lookup.await {
                    Ok((track, Ok(song))) => found.push((track, song)),
                    // a song that couldn't be asked about stays in line for next time
                    _ => trouble = Some("Couldn't reach YouTube Music, so the import is paused. Open Import to continue."),
                }
            }
            added += found.iter().filter(|(_, song)| song.is_some()).count();
            missing += found.iter().filter(|(_, song)| song.is_none()).count();
            let filed = library.import_found(&id, found).await;
            if trouble.is_some() || filed.is_err() {
                self.advance(true);
            }
            filed?;
            saved().await;
        }
        tell(self.list(library).await);
        let stopped = std::mem::take(&mut self.running().stop);
        tell(ImportNews::Ended(match trouble {
            Some(trouble) => trouble.to_string(),
            None if stopped => format!("Import stopped with {} added. Open Import to continue.", songs(added)),
            None if missing > 0 => format!("Imported {}. {} not found.", songs(added), missing),
            None => format!("Imported {}.", songs(added)),
        }));
        Ok(())
    }
}

pub fn songs(count: usize) -> String {
    if count == 1 { "1 song".into() } else { format!("{count} songs") }
}

fn read_file(path: &std::path::Path) -> Result<Vec<ImportedPlaylist>, String> {
    let trouble = "Couldn't read that file.";
    if std::fs::metadata(path).map_err(|_| trouble)?.len() > CSV_LIMIT {
        return Err("That file is too big to be a playlist.".into());
    }
    let bytes = std::fs::read(path).map_err(|_| trouble)?;
    let name = path.file_stem().map(|n| n.to_string_lossy().replace('_', " ")).unwrap_or_else(|| "Imported playlist".into());
    let found = importer::parse_csv(&String::from_utf8_lossy(&bytes), name.trim());
    if found.is_empty() {
        return Err("There are no songs in that file. Choose a CSV from Exportify or TuneMyMusic.".into());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(library: &Arc<Library>, tracks: Vec<ImportedTrack>) -> (Vec<String>, usize) {
        let (notes, saves) = (Mutex::new(Vec::new()), std::sync::atomic::AtomicUsize::new(0));
        let playlist = ImportedPlaylist { name: "Mix".into(), source: "file:Mix".into(), tracks, ..Default::default() };
        let tell = |news| {
            if let ImportNews::Ended(note) = news {
                notes.lock().unwrap().push(note);
            }
        };
        let saved = || async {
            saves.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        };
        Importer::default().handle(ImportAsk::Start { playlists: vec![playlist], update: false }, library, &InnerTube::new(), tell, saved).await.unwrap();
        (notes.into_inner().unwrap(), saves.into_inner())
    }

    fn library() -> Arc<Library> {
        let dir = std::env::temp_dir().join(format!("hummoth-run-{:?}-{}", std::thread::current().id(), std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Library::open(dir.join("Library.json"))
    }

    fn known(i: usize) -> ImportedTrack {
        ImportedTrack { title: format!("Song {i}"), artist: "Band".into(), video_id: Some(format!("video{i:06}")), ..Default::default() }
    }

    #[tokio::test]
    async fn a_run_brings_every_song_over_in_order() {
        let library = library();
        let mut tracks: Vec<_> = (0..123).map(known).collect();
        tracks.push(ImportedTrack { title: "No artist".into(), ..Default::default() });
        let (notes, saves) = run(&library, tracks).await;
        assert_eq!(notes, ["Imported 123 songs. 1 not found."]);
        assert_eq!(saves, 1 + 124usize.div_ceil(TOGETHER));
        let import = library.imports().await.remove(0);
        assert_eq!((import.left.len(), import.missing.len(), import.added()), (0, 1, 123));
        let songs = library.playlist_songs(&import.id).await.unwrap().3;
        assert!(songs.iter().enumerate().all(|(i, s)| s.title == format!("Song {i}")) && songs.len() == 123);
    }

    #[tokio::test]
    #[ignore = "needs a computer without internet"]
    async fn losing_the_connection_keeps_what_is_left() {
        let library = library();
        let mut tracks: Vec<_> = (0..5).map(known).collect();
        tracks.extend((5..12).map(|i| ImportedTrack { video_id: None, ..known(i) }));
        let (notes, _) = run(&library, tracks).await;
        assert!(notes[0].contains("paused"), "{notes:?}");
        let import = library.imports().await.remove(0);
        assert_eq!((import.added(), import.left.len(), import.missing.len()), (5, 7, 0));
    }

    #[test]
    fn a_file_gives_its_playlists_or_says_why_not() {
        let dir = std::env::temp_dir().join(format!("hummoth-csv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("road_trip.csv");
        std::fs::write(&good, "Track Name,Artist Name(s)\nSong,Band\n").unwrap();
        let found = read_file(&good).unwrap();
        assert_eq!((found[0].name.as_str(), found[0].tracks.len()), ("road trip", 1));
        let bad = dir.join("notes.txt");
        std::fs::write(&bad, "buy milk").unwrap();
        assert!(read_file(&bad).unwrap_err().contains("no songs"));
        assert!(read_file(&dir.join("gone.csv")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
