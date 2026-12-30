// the core crate on a tokio thread of its own, the ui asks for things and picks up the answers between frames without ever waiting on the network

use crate::audio::stream::StreamBuffer;
use crate::downloads::{self, DownloadPlaylist, Downloads, FileTarget};
use crate::importing::{ImportAsk, ImportNews, Importer};
use mochy_core::integrations::discord::{Activity, Discord, DiscordStatus};
use mochy_core::integrations::scrobble::{self, Accounts, Listen};
use mochy_core::backup::{self, Place, Plan};
use mochy_core::cast;
use mochy_core::together;
use mochy_core::library::{AppSettings, Library, LibrarySnapshot, PendingListen, PlayerSession};
use mochy_core::modules::{self, Module};
use mochy_core::profiles::{self, Check, Registry};
use mochy_core::updater::{self, Prepared, Release};
use mochy_core::link::{DeviceView, LinkHub, LinkStateView, PairingView, PlayerMirror};
use mochy_core::local::LocalMusic;
use mochy_core::lyrics::models::{Lyrics, LyricsProvider, LyricsQuery};
use mochy_core::lyrics::service::LyricsService;
use mochy_core::recommend::{self, Recommender, RowKind, Taste};
use mochy_core::youtube::innertube::InnerTube;
use mochy_core::youtube::models::{ArtistPage, FeedSection, HomePage, MoodSection, NextResult, SearchSuggestions, SongItem, StreamInfo, WatchEndpoint, YTItem};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// id for the local liked songs collection when opened from home or the library tab
#[allow(dead_code)]
pub const LOCAL_LIKED_ID: &str = "local:liked";

// picked covers are cropped to a 720px square like the phone's export size
const PICKED_COVER_SIZE: u32 = 720;
const PICKED_COVER_QUALITY: u8 = 92;

// songs download a megabyte at a time because youtube slows down long open ended reads
const DOWNLOAD_CHUNK: u64 = 1 << 20;
const DOWNLOAD_TRIES: usize = 3;
// how many times a song's link is swapped for a fresh one before giving up on it
const MAX_REFRESHES: usize = 3;
// a phone's song comes over in bigger pieces since the wi-fi has no youtube throttle, and a dropped piece is tried this many times while the phone is looked for again
const LINK_CHUNK: u64 = 4 << 20;
const LINK_TRIES: usize = 6;
const STREAM_TIMEOUT: Duration = Duration::from_secs(25);
const IMAGE_TIMEOUT: Duration = Duration::from_secs(15);

// pixels ready for the gpu, premultiplied rgba plus colour stats worked out off the main thread
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub grid: Vec<f32>,
    pub theme: Option<[f32; 3]>,
    pub look: Option<crate::look::Look>,
}

// where the playing audio stream comes from and its container metadata for the stream info sheet
#[derive(Clone, Debug, Default)]
pub struct StreamMeta {
    pub provider: String,
    pub codec: String,
    pub mime: Option<String>,
    pub sample_rate: Option<i64>,
    pub bitrate: Option<i64>,
    pub loudness_db: Option<f64>,
    pub file_size: Option<u64>,
    pub media_id: String,
    // the paired phone a song streams from, named in the stream info
    pub device: Option<String>,
}

// a song ready to play, with its bytes arriving in the background and what youtube says about it
#[derive(Clone)]
pub struct Playable {
    pub buffer: Arc<StreamBuffer>,
    pub duration: Option<f64>,
    pub loudness_db: Option<f64>,
    pub meta: StreamMeta,
}

// an album or a playlist, the way their page shows it
#[derive(Clone)]
pub struct Collection {
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub songs: Vec<SongItem>,
    pub continuation: Option<String>,
}

// which album or playlist to open, the id is youtube's browse id for albums and the playlist id for playlists
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionId {
    Album(String),
    Playlist(String),
}

// storage numbers shown in settings -> storage
#[derive(Clone, Copy, Debug, Default)]
pub struct StorageStats {
    pub library_bytes: u64,
    pub local_bytes: u64,
    pub covers_bytes: u64,
    pub kept_bytes: u64,
}

pub enum Reply {
    // the queue, song and second left playing last time, sent once at startup
    Session(Option<PlayerSession>),
    Home(Result<HomePage, String>),
    // one kind of home's recommendation rows, sent as soon as it's ready rather than waiting on the slowest
    Recommended(RowKind, Vec<FeedSection>),
    Import(ImportNews),
    Stats(mochy_core::library::stats::Stats),
    Headphones(Result<Vec<mochy_core::autoeq::Headphone>, String>),
    // a pair's name and its equalizer setting as text
    Headphone(String, String),
    // a custom effect someone opened, its file's name and its code
    Script(String, String),
    // the playing song's cover, saved where the lock screen can read it
    #[cfg(target_os = "ios")]
    LockCover { url: String, file: String },
    // the song playing nearby, none when nobody knows it
    Heard(Result<Option<mochy_core::recognise::Heard>, String>),
    // the network speakers around, and one that's being played on or why it can't be
    Speakers(Vec<cast::Speaker>),
    Cast(Result<Casting, String>),
    // a way into a room to listen together in, or why there isn't one
    Room(Result<RoomWay, String>),
    // songs for the dj to start with, found by a few words
    DjSongs(Result<Vec<SongItem>, String>),
    // when each written line of a song begins, in milliseconds
    DjWords(String, Vec<f64>),
    // songs for a set from the lists and artists asked for, and new ones with the kind each is
    DjGathered(Vec<SongItem>, Vec<(String, SongItem)>),
    DjAlike(String, Vec<SongItem>),
    // where backups go and how the last one went, and the ones that are there when they were asked for
    Backup { plan: Plan, files: Option<Result<Vec<String>, String>> },
    // a font someone picked, its name and where it's kept
    Font(String, String),
    // a picture picked for the playlist sheet's cover
    PickedPicture(PathBuf),
    // live shows and music videos off the pages of the artists played most
    ArtistVideos { live: Vec<SongItem>, music: Vec<SongItem> },
    Collection { id: CollectionId, result: Result<Collection, String> },
    Image { key: String, pixels: Option<Pixels> },
    // the lyrics found, and every source that answered, for the source picker
    Lyrics { song_id: String, lyrics: Option<Lyrics>, picked: Option<LyricsProvider> },
    ImportedLyrics { song: SongItem, lyrics: Lyrics },
    TranslatedLyrics { song_id: String, language: &'static str, lyrics: Option<Lyrics> },
    // which sources have lyrics for a song and how well timed they are (3 word, 2 line, 1 plain)
    LyricsScan { song_id: String, found: Vec<(LyricsProvider, i32)> },
    Canvas { song_id: String, clip: Option<PathBuf> },
    CollectionCanvas { key: String, clip: Option<PathBuf> },
    Stream { song_id: String, handoff: Option<String>, result: Result<Playable, String> },
    Next { song_id: String, result: Result<NextResult, String> },
    // more songs for autoplay, carrying on the radio that seed started
    More { seed: String, result: Result<NextResult, String> },
    Settings(AppSettings),
    // a save the window asked for landed, with its number
    Saved(u64, AppSettings),
    Storage(StorageStats),
    Toast(String),
    // every speaker this computer has, for the device output page
    Outputs(Vec<crate::audio::OutputChoice>),
    Integration(IntegrationNews),
    Update(UpdateNews),
    Search { query: String, filter: Option<String>, result: Result<SearchOutcome, String> },
    SearchMore { query: String, filter: String, result: Result<(Vec<YTItem>, Option<String>), String> },
    SearchSuggestions { query: String, suggestions: SearchSuggestions },
    Moods(Result<Vec<MoodSection>, String>),
    Category { browse_id: String, result: Result<Vec<YTItem>, String> },
    MoodCovers { browse_id: String, params: Option<String>, covers: Vec<String> },
    Artist { id: String, result: Result<ArtistData, String> },
    ArtistEditorial { id: String, apple: Option<crate::canvas::ArtistEditorial> },
    Profiles(ProfileNews),
    Modules(Vec<Module>),
    ModuleCatalog(Result<Vec<modules::CatalogEntry>, String>),
    McpStatus(mochy_core::mcp::McpStatus),
    ArtistClip { id: String, clip: Option<PathBuf> },
    SongAbout { song_id: String, about: mochy_core::song_about::SongAbout },
    VideoStream { song_id: String, stream: Option<mochy_core::youtube::models::VideoStreamInfo> },
    LocalTracks { tracks: Vec<mochy_core::local::LocalTrack>, scanning: bool },
}

// what came back from the profile list, either the list after a change, a passcode check, or a problem
pub enum ProfileNews {
    Changed(Registry),
    Checked { id: String, result: Check },
    Failed(String),
}

// changes to the profile list, passcodes are hashed slowly on purpose so all of it runs off the ui thread
pub enum ProfileEdit {
    Create(String),
    Rename { id: String, name: String },
    Delete(String),
    Passcode { id: String, code: Option<String> },
    Check { id: String, code: String },
}

// what a search found, the top answer and sections for all, or one flat list with continuation for a filter
#[derive(Clone, Default)]
pub struct SearchOutcome {
    pub top: Option<YTItem>,
    pub sections: Vec<FeedSection>,
    pub items: Vec<YTItem>,
    pub corrected_query: Option<String>,
    pub did_you_mean: Option<String>,
    pub continuation: Option<String>,
}

// an artist's page from youtube, with apple music's banner, bio and moving picture when it has them
#[derive(Clone)]
pub struct ArtistData {
    pub page: ArtistPage,
    pub apple: Option<crate::canvas::ArtistEditorial>,
}

// what github said about updates, and how a download is going
pub enum UpdateNews {
    Available(Release),
    UpToDate { manual: bool },
    CheckFailed { message: String, manual: bool },
    Progress(f32),
    Ready(Prepared),
    Failed(String),
}

// what came back from the scrobble sites and their sign-ins
pub enum IntegrationNews {
    LastfmSignedIn { user: String, session: String },
    LastfmFailed(String),
    ListenbrainzChecked(Result<String, String>),
    ScrobbleFailed(String),
}

// changes to the playlists made on this computer
pub enum PlaylistEdit {
    // songs into one of yours, one from a song's sheet or a whole album or playlist
    AddAll { songs: Vec<SongItem>, playlist_id: String, name: String },
    Remove { song_id: String, playlist_id: String },
    // a song dragged onto another's spot in one of yours
    Move { playlist_id: String, song_id: String, onto: String },
    // a new playlist of yours, with its cover and the songs it was made for already in it
    Create { id: String, name: String, description: Option<String>, cover: Option<CoverPick>, songs: Vec<SongItem> },
    // a new name and description, and a new cover when one was picked
    Edit { id: String, name: String, description: Option<String>, cover: Option<CoverPick> },
    Delete(String),
    TogglePin(String),
    // a device's playlist shown among your own playlists and in the sidebar, or taken back out
    ToggleInMine(String),
}

// a playlist cover chosen in its sheet, one of the drawn styles by its key, or a picture on disk still to be cropped
#[derive(Clone, Debug)]
pub enum CoverPick {
    Style(String),
    Picture(PathBuf),
}

// a network speaker and the sound going to it
pub struct Casting {
    pub session: cast::Session,
    pub live: Arc<cast::Live>,
}

// ways into a room to listen together in
pub enum RoomAsk {
    Host { size: usize, seats: bool },
    Find(String),
    Make { server: String, size: usize, seats: bool, password: Option<String> },
    Join { server: String, code: String, password: Option<String> },
}

pub struct RoomWay {
    pub line: together::Line,
    pub heard: mpsc::Receiver<together::Event>,
    pub code: String,
    pub local: bool,
}

// what the storage page can ask of backups
pub enum BackupAsk {
    Look,
    Now,
    Set(Plan),
    Often(u32),
    PickFolder,
    Restore(String),
}

// which lyrics to fetch, the usual (a remembered pick or the best source), a fresh automatic search, or one source in particular
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricsPick {
    Usual,
    Auto,
    Provider(LyricsProvider),
}

// library answers travel on their own channel so the shell can read them alongside network replies
#[allow(dead_code)]
pub enum LibraryReply {
    Snapshot(LibrarySnapshot),
    CoverError(String),
}

// mochy link and remote playback events coming back from the background hub
#[allow(dead_code)]
pub enum LinkReply {
    State(LinkStateView),
    Command(Value),
    Toast(String),
    PairResult(Result<DeviceView, String>),
    PairingResult(Result<PairingView, String>),
    SyncResult { id: String, result: Result<String, String> },
    RemoteError(String),
    // a device finished pairing with this computer, whichever side started it
    Paired { id: String, name: String },
}

enum Request {
    Import(ImportAsk),
    Headphones,
    Headphone(mochy_core::autoeq::Headphone),
    PickScript,
    #[cfg(target_os = "ios")]
    LockCover(String),
    Home,
    Recommend { hide_explicit: bool },
    Image { key: String, url: String, width: u32, height: u32, blur: f32, fit: bool },
    Lyrics(SongItem, LyricsPick),
    ImportLyrics(SongItem),
    TranslateLyrics(SongItem, &'static str),
    LyricsScan(SongItem),
    SetLyricsOffset { song_id: String, offset_ms: i32 },
    Canvas { song: SongItem, high_quality: bool },
    CollectionCanvas { key: String, title: String, artist: String, is_album: bool, first_song: Option<SongItem>, high_quality: bool },
    Stream { song: SongItem, high_quality: bool, fresh: bool, handoff: Option<String> },
    DownloadSong { song: SongItem, high_quality: bool },
    DownloadPlaylist { playlist: DownloadPlaylist, continuation: Option<String>, high_quality: bool },
    RetryDownloadLyrics(Option<String>),
    SaveDownloadCovers,
    UngroupDownload(String),
    RemoveDownload { id: String, cancel: bool },
    // songs keep failing, so playback's connections and youtube session start over
    Recover,
    Next(String),
    More { seed: String, continuation: Option<String> },
    Collection(CollectionId),
    Library,
    SetPlaylistCover { playlist_id: String, cover: Option<String> },
    PickPlaylistCover { playlist_id: String },
    PickPicture,
    PickFont,
    // names the song playing nearby
    Hear,
    FindSpeakers,
    Cast(cast::Speaker),
    Backup(BackupAsk),
    // how to get in, and the name to go by there
    Room(RoomAsk, String),
    DjFind(String),
    DjWords(SongItem),
    DjGather { lists: Vec<String>, words: Vec<String>, kinds: Vec<(String, String)> },
    DjAlike(String),
    Outputs,
    // a song living on a paired phone, copied into this computer's music folder
    SaveFromDevice(SongItem),
    ToggleLike(SongItem),
    // a song edited by hand, for the library's own copy of it
    CorrectSong(SongItem),
    Playlist(PlaylistEdit),
    RecordPlay { song: SongItem, at: i64 },
    SaveSession(PlayerSession),
    RecordListen { song: SongItem, started_ms: i64, listened_ms: i64 },
    CheckpointListen(PendingListen),
    GetSettings,
    UpdateSettings(u64, AppSettings),
    StorageStats,
    ClearCache,
    ExportUserData,
    SaveReport(String),
    ClearKept,
    ImportUserData,
    PickMusicFolder,
    PickLocalFiles,
    ScanOsLocal,
    LocalTracks,
    RemoveLocalFolder(String),
    RemoveLocalFile(String),
    RescanLocal,
    LinkState,
    LinkOpenPairing,
    LinkClosePairing,
    LinkPair { peer_id: Option<String>, address: Option<String>, code: String },
    LinkUpdateDevice { id: String, patch: Value },
    LinkUnlink(String),
    LinkSync(String),
    LinkSyncProfile(String),
    LinkRemoteStart(String),
    LinkRemoteStop,
    LinkRemoteWatch(bool),
    LinkRemoteCommand { action: String, position: Option<f64>, value: Option<Value> },
    LinkRemoteQueue { action: String, index: i64 },
    LinkRemotePlay { songs: Vec<SongItem>, index: usize, position: f64, mode: String, title: Option<String> },
    LinkHandOver { id: String, songs: Vec<SongItem>, index: usize, position: f64, paused: bool },
    LinkTakeOver(String),
    LinkUpdatePlayer(PlayerMirror),
    NowPlaying(Accounts, Listen),
    Scrobble(Accounts, Listen),
    LastfmConnect { key: String, secret: String },
    ListenbrainzCheck(String),
    CheckUpdate { previews: bool, manual: bool },
    Search { query: String, filter: Option<String>, hide_explicit: bool },
    SearchMore { query: String, filter: String, token: String, hide_explicit: bool },
    SearchSuggestions { query: String, hide_explicit: bool },
    Moods,
    Category { browse_id: String, params: Option<String> },
    MoodCovers { browse_id: String, params: Option<String> },
    Artist(String),
    ArtistEditorial { id: String, name: String },
    Profile(ProfileEdit),
    Modules,
    ModuleCatalog,
    ModuleAdd(String),
    ModulePickFile,
    ModuleSave(Module),
    ModuleRemove(String),
    ArtistClip { id: String, url: String, high_quality: bool },
    SongAbout(SongItem),
    Stats(mochy_core::library::stats::Span, u32),
    // a finished picture to save, its name, size and pixels
    SavePicture(&'static str, u32, u32, Vec<u8>),
    VideoStream { song: SongItem, high_quality: bool },
    DownloadUpdate(Release),
    McpRestart,
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

// saves of the settings, numbered, since a slider asks for one with every step and they'd overtake each other
#[derive(Default)]
struct Saves {
    asked: AtomicU64,
    done: AtomicU64,
    turn: tokio::sync::Mutex<()>,
}

pub struct Backend {
    saves: Arc<Saves>,
    pub(crate) downloads: Arc<Downloads>,
    requests: tokio::sync::mpsc::UnboundedSender<Request>,
    discord: Discord,
    replies: mpsc::Receiver<Reply>,
    library_replies: mpsc::Receiver<LibraryReply>,
    link_replies: mpsc::Receiver<LinkReply>,
    mcp_commands: mpsc::Receiver<crate::mcp::McpCommand>,
}

impl Backend {
    // wake is called whenever an answer lands, so an idle window knows to draw it
    pub fn start(wake: Wake) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(6)
            .enable_all()
            .thread_name("mochy-core")
            .build()
            .map_err(|e| format!("Couldn't start the background worker ({e})."))?;
        let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel::<Request>();
        let (outgoing, replies) = mpsc::channel();
        let (lib_outgoing, library_replies) = mpsc::channel();
        let (link_outgoing, link_replies) = mpsc::channel();
        let (mcp_tx, mcp_commands) = mpsc::channel();
        let req_loop = requests.clone();
        let saves = Arc::new(Saves::default());
        let saves_loop = saves.clone();
        let profile_dir = profiles::active_data_dir();
        // Read once before the first frame. A standalone build has no installer seed.
        let path = profile_dir.join("Library.json");
        let library = Library::open(path.clone());
        #[cfg(windows)]
        if let Some(seed) = std::env::current_exe().ok()
            .and_then(|exe| std::fs::read_to_string(exe.with_file_name("Hummoth.locale")).ok())
        {
            let mut settings = runtime.block_on(library.get_settings());
            let key = "/behavior/language";
            if !path.exists() && settings.prefs.pointer(key).is_none()
                && matches!(seed.trim(), "es" | "en" | "ko" | "fr" | "pt-BR")
            {
                settings.prefs["behavior"]["language"] = serde_json::json!(seed.trim());
                runtime.block_on(library.update_settings(settings.clone()))?;
            }
            crate::i18n::set_choice(settings.prefs.pointer(key).and_then(Value::as_str).unwrap_or("system"));
        }
        let downloads = Arc::new(Downloads::new(&profile_dir));
        let download_store = downloads.clone();
        std::thread::Builder::new()
            .name("mochy-backend".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let innertube = InnerTube::new();
                    innertube.sign_in(mochy_core::youtube::account::read(&library.data_dir())).await;
                    let lyrics = LyricsService::new(innertube.clone());
                    let recommender = Recommender::new(innertube.clone());

                    download_store.load_saved();
                    let local = LocalMusic::new(&library.data_dir());
                    let mods = Arc::new(tokio::sync::RwLock::new(modules::load(&library.data_dir())));
                    let link = LinkHub::new(library.clone(), local.clone());
                    let (near, home) = (link.clone(), tokio::runtime::Handle::current());
                    // asked from the dj's own threads, never from one of these
                    let _ = crate::dj::known::ELSEWHERE.set(Box::new(move |version, song, patient| home.block_on(near.heard_there(version, song, patient))));
                    // caps concurrent cover decodes so startup shelves never pile up dozens of decoded bitmaps in ram
                    let image_gate = Arc::new(tokio::sync::Semaphore::new(4));
                    // caps concurrent mood category cover prefetches to avoid YouTube rate-limiting
                    let mood_gate = Arc::new(tokio::sync::Semaphore::new(3));
                    let download_gate = Arc::new(tokio::sync::Semaphore::new(2));
                    let importing = Arc::new(Importer::default());
                    let lyrics_batch = Arc::new(tokio::sync::Semaphore::new(1));
                    let cover_batch = Arc::new(tokio::sync::Semaphore::new(1));
                    let cover_gate = Arc::new(tokio::sync::Semaphore::new(4));

                    // start mochy link in the background so pairing, mDNS, remote control and library sync stay live
                    let ev_link = link_outgoing.clone();
                    let ev_wake = wake.clone();
                    let ev_req = req_loop.clone();
                    let ev_lib = lib_outgoing.clone();
                    let lib_for_ev = library.clone();
                    link.start(env!("CARGO_PKG_VERSION"), move |event, payload| {
                        match event {
                            "link://changed" | "link://remote" | "link://controller" => {
                                let _ = ev_req.send(Request::LinkState);
                            }
                            "link://paired" => {
                                let _ = ev_req.send(Request::LinkState);
                                let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                                if !id.is_empty() && ev_link.send(LinkReply::Paired { id, name }).is_ok() {
                                    ev_wake();
                                }
                            }
                            "link://command" => {
                                if ev_link.send(LinkReply::Command(payload)).is_ok() {
                                    ev_wake();
                                }
                            }
                            "link://toast" => {
                                if let Some(msg) = payload.as_str().or_else(|| payload.get("message").and_then(|v| v.as_str())) {
                                    if ev_link.send(LinkReply::Toast(msg.to_string())).is_ok() {
                                        ev_wake();
                                    }
                                }
                            }
                            "library://changed" => {
                                let _ = ev_req.send(Request::Library);
                            }
                            "settings://changed" => {
                                let _ = ev_req.send(Request::GetSettings);
                            }
                            "link://unreachable" => {
                                // a phone answers this computer but can't call it: check the firewall and put it right
                                let (tell, wake) = (ev_link.clone(), ev_wake.clone());
                                std::thread::spawn(move || {
                                    let outcome = crate::firewall::ensure(true);
                                    if let Some(msg) = crate::firewall::message(outcome, true) {
                                        if tell.send(LinkReply::Toast(msg.into())).is_ok() {
                                            wake();
                                        }
                                    }
                                });
                            }
                            "link://log" => {
                                if let Some(line) = payload.as_str() {
                                    crate::diag::log(line);
                                }
                            }
                            "link://synced" => {
                                if let Some(id) = payload.get("id").and_then(|v| v.as_str()).map(str::to_string) {
                                    let ok = payload.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                                    let result = if ok {
                                        Ok(payload.get("message").and_then(|v| v.as_str()).unwrap_or_default().to_string())
                                    } else {
                                        Err(payload.get("error").and_then(|v| v.as_str()).unwrap_or("Sync failed").to_string())
                                    };
                                    let _ = ev_link.send(LinkReply::SyncResult { id, result });
                                    let _ = ev_req.send(Request::LinkState);
                                    ev_wake();
                                }
                            }
                            _ => {}
                        }
                        let _ = (&ev_lib, &lib_for_ev);
                    })
                    .await;
                    link.window_shown();
                    if library.needs_recovery() {
                        let _ = outgoing.send(Reply::Toast("Couldn't open the library. The original will be backed up before saving.".into()));
                        wake();
                    }
                    // a song the app was closed in the middle of last time counts now, and goes to the paired devices with the next sync
                    if let Err(message) = library.finish_pending_listen().await {
                        let _ = outgoing.send(Reply::Toast(message));
                        wake();
                    }

                    // phones reach this computer only once windows firewall lets this exe take calls, asked once per exe
                    {
                        let (tell, wake) = (link_outgoing.clone(), wake.clone());
                        std::thread::spawn(move || {
                            let outcome = crate::firewall::ensure(false);
                            if let Some(msg) = crate::firewall::message(outcome, false) {
                                if tell.send(LinkReply::Toast(msg.into())).is_ok() {
                                    wake();
                                }
                            }
                        });
                    }

                    // send initial settings and link state right away
                    let mut initial_settings = library.get_settings().await;
                    // an update can move an iphone app's folder, so its songs folder is looked up afresh each time
                    if let Some(songs) = crate::system::songs_folder().filter(|songs| initial_settings.shared_folders != [songs.clone()] || !initial_settings.local_files.is_empty()) {
                        initial_settings.shared_folders = vec![songs];
                        initial_settings.local_files.clear();
                        let _ = library.update_settings(initial_settings.clone()).await;
                    }
                    let mcp_host = Arc::new(tokio::sync::Mutex::new(crate::mcp::McpHost::new(
                        innertube.clone(),
                        library.clone(),
                        mcp_tx.clone(),
                        outgoing.clone(),
                        wake.clone(),
                    )));
                    mcp_host.lock().await.sync(crate::mcp::mcp_enabled(&initial_settings)).await;
                    let _ = outgoing.send(Reply::Settings(initial_settings.clone()));
                    let _ = outgoing.send(Reply::Session(library.get_session().await));
                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                    wake();

                    // rescan local music folders and imported files in the background without blocking startup
                    {
                        let local_bg = local.clone();
                        let folders = initial_settings.shared_folders.clone();
                        let files = initial_settings.local_files.clone();
                        let out_bg = outgoing.clone();
                        let wk_bg = wake.clone();
                        let req_bg = req_loop.clone();
                        tokio::spawn(async move {
                            if !folders.is_empty() || !files.is_empty() {
                                local_bg.rescan(folders, files).await;
                                let _ = out_bg.send(Reply::LocalTracks { tracks: local_bg.all().await, scanning: false });
                                wk_bg();
                                let _ = req_bg.send(Request::LinkState);
                            }
                        });
                    }

                    // backups that are due are made in the background, looked at a minute in and then every half hour
                    {
                        let (library, http, out, wake) = (library.clone(), innertube.http.clone(), outgoing.clone(), wake.clone());
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(60)).await;
                            loop {
                                if Plan::read(&library).due(chrono::Utc::now().timestamp_millis()) {
                                    let _ = backup::run(&library, &http).await;
                                    let _ = out.send(Reply::Backup { plan: Plan::read(&library), files: None });
                                    wake();
                                }
                                tokio::time::sleep(Duration::from_secs(1800)).await;
                            }
                        });
                    }

                    while let Some(request) = incoming.recv().await {
                        let downloads = download_store.clone();
                        let download_gate = download_gate.clone();
                        let lyrics_batch = lyrics_batch.clone();
                        let cover_batch = cover_batch.clone();
                        let cover_gate = cover_gate.clone();
                        let requests = req_loop.clone();
                        let mods = mods.clone();
                        let recommender = recommender.clone();
                        let image_gate = image_gate.clone();
                        let mood_gate = mood_gate.clone();
                        let mcp_host = mcp_host.clone();
                        let importing = importing.clone();
                        let saves = saves_loop.clone();
                        let (innertube, lyrics, library, local, link, outgoing, lib_outgoing, link_outgoing, wake) = (
                            innertube.clone(),
                            lyrics.clone(),
                            library.clone(),
                            local.clone(),
                            link.clone(),
                            outgoing.clone(),
                            lib_outgoing.clone(),
                            link_outgoing.clone(),
                            wake.clone(),
                        );
                        tokio::spawn(async move {
                            let result = async { Ok::<_, String>(match request {
                                Request::Home => Some(Reply::Home(innertube.home(None).await)),
                                Request::Recommend { hide_explicit } => {
                                    recommend(&recommender, &library, hide_explicit, &outgoing, &wake).await;
                                    None
                                }
                                Request::Image { key, url, width, height, blur, fit } => {
                                    let _permit = image_gate.acquire_owned().await.ok();
                                    let pixels = match own_art(&link, &local, &url).await {
                                        Some(Some(bytes)) => tokio::task::spawn_blocking(move || cover_pixels(&bytes, width, height, blur, false, fit)).await.ok().flatten(),
                                        Some(None) => None,
                                        None => fetch_image(&innertube, url, width, height, blur, fit).await,
                                    };
                                    Some(Reply::Image { key, pixels })
                                }
                                Request::Lyrics(song, pick) => {
                                    let song_id = song.id.clone();
                                    let query = LyricsQuery::from_song(&song, None, None);
                                    let saved = (pick == LyricsPick::Usual).then(|| downloads.manual_lyrics(&song).or_else(|| downloads.lyrics(&song))).flatten();
                                    let (mut best, mut picked) = match pick {
                                        LyricsPick::Provider(p) => {
                                            let found = lyrics.all_candidates(query, &[p]).await.into_iter().next().map(|c| c.lyrics);
                                            if let Some(l) = found.clone() {
                                                lyrics.choose(l, &song_id).await;
                                            }
                                            (found, Some(p))
                                        }
                                        LyricsPick::Usual if saved.is_some() => (saved, None),
                                        LyricsPick::Auto | LyricsPick::Usual => {
                                            if matches!(pick, LyricsPick::Auto) {
                                                lyrics.forget(&song_id).await;
                                            }
                                            // a sidecar .lrc beside a local audio file wins before hitting network providers
                                            let mut from_local = None;
                                            if song.source.as_deref() == Some("local") {
                                                if let Some(lrc) = local.sidecar_lyrics(&song_id).await {
                                                    if let Some(mut parsed) = mochy_core::lyrics::parser::LyricsParser::parse(&lrc, LyricsProvider::Module) {
                                                        parsed.provider_name = "Local .lrc".into();
                                                        from_local = Some(parsed);
                                                    }
                                                }
                                            }
                                            let found = match from_local {
                                                Some(found) => Some(found),
                                                None => usual_lyrics(&song, &innertube, &lyrics, &library, &mods, false).await,
                                            };
                                            (found, None)
                                        }
                                    };
                                    if pick == LyricsPick::Usual {
                                        if let Some(manual) = downloads.manual_lyrics(&song) {
                                            best = Some(manual);
                                            picked = Some(LyricsProvider::Module);
                                        }
                                    }
                                    if let Some(ref mut found) = best {
                                        if pick != LyricsPick::Usual || downloads.ready_without_lyrics(&song) {
                                            if let Err(error) = downloads.save_lyrics(&song, found, pick == LyricsPick::Usual) {
                                                crate::diag::log(&format!("Couldn't save offline lyrics for {song_id}: {error}"));
                                            }
                                        }
                                        let hangul = crate::shell::romanize::HANGUL.load(std::sync::atomic::Ordering::Relaxed);
                                        crate::shell::romanize::populate_romanisation(found, hangul, crate::i18n::korean()).await;
                                    }
                                    Some(Reply::Lyrics { song_id, lyrics: best, picked })
                                }
                                Request::ImportLyrics(song) => {
                                    let Some(path) = crate::system::pick_file(crate::i18n::tr_str("Import lyrics"), crate::i18n::tr_str("Lyrics files"), &["lrc", "txt"]).await else {
                                        return Ok(None);
                                    };
                                    let result = tokio::task::spawn_blocking(move || read_manual_lyrics(&path)).await
                                        .unwrap_or_else(|_| Err("Couldn't read this lyrics file."));
                                    match result {
                                        Ok(mut lyrics) => {
                                            if let Err(error) = downloads.save_manual_lyrics(&song, lyrics.clone()) {
                                                crate::diag::log(&format!("Couldn't save imported lyrics: {error}"));
                                                Some(Reply::Toast("Couldn't save these lyrics.".into()))
                                            } else {
                                                let hangul = crate::shell::romanize::HANGUL.load(std::sync::atomic::Ordering::Relaxed);
                                                crate::shell::romanize::populate_romanisation(&mut lyrics, hangul, crate::i18n::korean()).await;
                                                Some(Reply::ImportedLyrics { song, lyrics })
                                            }
                                        }
                                        Err(message) => Some(Reply::Toast(message.into())),
                                    }
                                }
                                Request::TranslateLyrics(song, language) => {
                                    let song_id = song.id.clone();
                                    let source = downloads::original_song(song);
                                    let available = source.source.is_none() && source.id.len() == 11
                                        && source.id.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-');
                                    let mut translated = None;
                                    if available {
                                        translated = downloads.translated_lyrics(&source.id, language);
                                        if translated.is_none() {
                                            translated = innertube.translated_caption_lyrics(&source.id, language).await.ok().flatten()
                                                .and_then(|raw| mochy_core::lyrics::parser::LyricsParser::parse(&raw, LyricsProvider::YouTubeCaptions));
                                            if let Some(lyrics) = &translated {
                                                let _ = downloads.cache_translation(&source.id, language, lyrics);
                                            }
                                        }
                                    }
                                    Some(Reply::TranslatedLyrics { song_id, language, lyrics: translated })
                                }
                                Request::LyricsScan(song) => {
                                    let song_id = song.id.clone();
                                    let providers = library.get_settings().await.ordered_enabled_providers();
                                    let all = lyrics.all_candidates(LyricsQuery::from_song(&song, None, None), &providers).await;
                                    Some(Reply::LyricsScan { song_id, found: all.iter().map(|c| (c.provider, c.lyrics.sync_raw)).collect() })
                                }
                                Request::SetLyricsOffset { song_id, offset_ms } => {
                                    library.set_lyrics_offset(&song_id, offset_ms).await?;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::Canvas { song, high_quality } => {
                                    let clip = crate::canvas::song_clip(&innertube.http, &song, high_quality).await;
                                    Some(Reply::Canvas { song_id: song.id, clip })
                                }
                                Request::CollectionCanvas { key, title, artist, is_album, first_song, high_quality } => {
                                    let clip = crate::canvas::collection_clip(&innertube.http, &key, &title, &artist, is_album, first_song.as_ref(), high_quality).await;
                                    Some(Reply::CollectionCanvas { key, clip })
                                }
                                Request::Stream { song, high_quality, fresh, handoff } => {
                                    let song_id = song.id.clone();
                                    if let Some(playable) = downloads.playable(&song) {
                                        return Ok(Some(Reply::Stream { song_id, handoff, result: Ok(playable) }));
                                    }
                                    if song.source.as_deref() == Some(downloads::SOURCE) {
                                        let result = Err("This download is no longer available.".into());
                                        return Ok(Some(Reply::Stream { song_id, handoff, result }));
                                    }
                                    if fresh {
                                        innertube.invalidate_stream(&song_id).await;
                                        crate::kept::forget(&crate::kept::folder(), &song_id);
                                    }
                                    // a module that plays songs gets the first go, and youtube plays what none of them have
                                    let sources: Vec<Module> = mods.read().await.iter().filter(|m| m.enabled && m.plays_songs()).cloned().collect();
                                    let mut result = linked_or_local(&link, &local, &song).await;
                                    if song.source.is_none() {
                                        for module in &sources {
                                            if let Some(found) = modules::find_stream(&innertube.http, module, &track_of(&song)).await {
                                                if library.get_settings().await.prefs.pointer("/advanced/showStreamSourceToast").and_then(Value::as_bool) == Some(true) {
                                                    let _ = outgoing.send(Reply::Toast(format!("Playing from {}.", found.module)));
                                                }
                                                result = Some(Ok(start_module_stream(&innertube, &song_id, found)));
                                                break;
                                            }
                                        }
                                    }
                                    let result = match result {
                                        Some(r) => r,
                                        None => start_stream(&innertube, &song_id, high_quality).await,
                                    };
                                    Some(Reply::Stream { song_id, handoff, result })
                                }
                                Request::DownloadSong { song, high_quality } => {
                                    let song = downloads::original_song(song);
                                    if let Some((generation, cancelled)) = downloads.begin(song.clone()) {
                                        wake();
                                        let done = tokio::select! {
                                            _ = cancelled => None,
                                            result = async {
                                                let _permit = download_gate.acquire().await.map_err(|e| e.to_string())?;
                                                let lyrics = usual_lyrics(&song, &innertube, &lyrics, &library, &mods, false);
                                                let cover = download_song_cover(&innertube, &song, &cover_gate);
                                                save_download(&innertube, &downloads, &song, generation, high_quality, &wake, lyrics, cover).await
                                            } => Some(result),
                                        };
                                        if let Some(Err(error)) = done {
                                            downloads.fail(&song.id, generation, error);
                                        }
                                        wake();
                                    } else if downloads.ready_without_lyrics(&song) {
                                        let _permit = download_gate.acquire().await.map_err(|e| e.to_string())?;
                                        if downloads.ready_without_lyrics(&song) {
                                            if let Some(found) = usual_lyrics(&song, &innertube, &lyrics, &library, &mods, false).await {
                                                if let Err(error) = downloads.save_lyrics(&song, &found, true) {
                                                    crate::diag::log(&format!("Couldn't save offline lyrics for {}: {error}", song.id));
                                                }
                                                wake();
                                            }
                                        }
                                    }
                                    None
                                }
                                Request::DownloadPlaylist { mut playlist, continuation, high_quality } => {
                                    if !append_playlist_pages(&innertube, &mut playlist.songs, continuation).await {
                                        Some(Reply::Toast("Couldn't load the whole playlist. Try again.".into()))
                                    } else {
                                        for song in &mut playlist.songs {
                                            if song.source.as_deref() == Some(downloads::SOURCE) {
                                                song.source = None;
                                            }
                                        }
                                        let id = playlist.id.clone();
                                        let art = playlist.cover.clone();
                                        let mut queued = std::collections::HashSet::new();
                                        let supported: Vec<_> = playlist.songs.iter()
                                            .filter(|song| downloads::supported(song) && queued.insert(song.id.clone())).cloned().collect();
                                        if supported.is_empty() {
                                            Some(Reply::Toast("This playlist has no downloadable songs.".into()))
                                        } else if downloads.update_playlist(&id, Some(playlist)).is_err() {
                                            Some(Reply::Toast("Couldn't save this playlist in Downloads.".into()))
                                        } else {
                                            for song in supported {
                                                let _ = requests.send(Request::DownloadSong { song, high_quality });
                                            }
                                            wake();
                                            if let Some(url) = art {
                                                if let Some(bytes) = download_cover(&innertube, &url, &cover_gate).await {
                                                    if downloads.save_playlist_cover(&id, &bytes).is_ok() {
                                                        wake();
                                                    }
                                                }
                                            }
                                            None
                                        }
                                    }
                                }
                                Request::RetryDownloadLyrics(id) => {
                                    let Ok(_batch) = lyrics_batch.try_acquire() else {
                                        return Ok(Some(Reply::Toast("Already looking for missing lyrics…".into())));
                                    };
                                    let tracks: Vec<_> = downloads.rows().into_iter().filter(|track| {
                                        matches!(track.status, downloads::Status::Ready { .. }) && !track.has_lyrics
                                            && id.as_ref().is_none_or(|id| track.song.id == *id)
                                    }).map(|track| track.song).collect();
                                    let total = tracks.len();
                                    let mut saved = 0;
                                    for song in tracks {
                                        let _permit = download_gate.acquire().await.map_err(|e| e.to_string())?;
                                        if downloads.ready_without_lyrics(&song) {
                                            let found = usual_lyrics(&song, &innertube, &lyrics, &library, &mods, true).await;
                                            if let Some(found) = found {
                                                match downloads.save_lyrics(&song, &found, true) {
                                                    Ok(true) => { saved += 1; wake(); }
                                                    Ok(false) => {}
                                                    Err(error) => crate::diag::log(&format!("Couldn't save offline lyrics for {}: {error}", song.id)),
                                                }
                                            } else {
                                                crate::diag::log(&format!("No lyrics found after retry for {}", song.id));
                                            }
                                        }
                                    }
                                    Some(Reply::Toast(format!("Saved lyrics for {saved} of {total} songs.")))
                                }
                                Request::SaveDownloadCovers => {
                                    let Ok(_batch) = cover_batch.try_acquire() else {
                                        return Ok(Some(Reply::Toast("Already saving missing covers…".into())));
                                    };
                                    let (saved, total) = save_missing_covers(&downloads, &innertube, &library, &cover_gate, &wake).await;
                                    Some(Reply::Toast(format!("Saved {saved} of {total} missing covers.")))
                                }
                                Request::UngroupDownload(id) => {
                                    let result = downloads.update_playlist(&id, None);
                                    wake();
                                    result.err().map(|_| Reply::Toast("Couldn't update downloaded playlists.".into()))
                                }
                                Request::RemoveDownload { id, cancel } => {
                                    let result = downloads.cancel_or_delete(&id, cancel);
                                    wake();
                                    result.err().map(|_| Reply::Toast("Couldn't remove this download.".into()))
                                }
                                Request::Recover => {
                                    innertube.recover().await;
                                    None
                                }
                                Request::Collection(id) => {
                                    let result = load_collection(&innertube, &library, &id).await;
                                    Some(Reply::Collection { id, result })
                                }
                                // youtube music's own radio for the song, the queue that plays after a single pick
                                Request::Next(song_id) => {
                                    let endpoint = WatchEndpoint {
                                        video_id: Some(song_id.clone()),
                                        playlist_id: Some(format!("RDAMVM{song_id}")),
                                        params: Some("wAEB".into()),
                                        index: None,
                                    };
                                    Some(Reply::Next { result: innertube.next(endpoint, None).await, song_id })
                                }
                                // the radio's next page when there is one, otherwise a fresh radio from the queue's last song
                                Request::More { seed, continuation } => {
                                    let endpoint = WatchEndpoint {
                                        video_id: Some(seed.clone()),
                                        playlist_id: Some(format!("RDAMVM{seed}")),
                                        params: Some("wAEB".into()),
                                        index: None,
                                    };
                                    Some(Reply::More { result: innertube.next(endpoint, continuation).await, seed })
                                }
                                Request::CorrectSong(song) => {
                                    if let Err(e) = library.correct_song(downloads::original_song(song)).await {
                                        let _ = outgoing.send(Reply::Toast(e));
                                    }
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    wake();
                                    None
                                }
                                Request::Library => {
                                    library.reload().await;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::SetPlaylistCover { playlist_id, cover } => {
                                    library.reload().await;
                                    library.set_playlist_cover(&playlist_id, cover).await?;
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::SaveFromDevice(song) => {
                                    let device = song.source.as_deref().and_then(|s| s.strip_prefix("link:")).unwrap_or_default().to_string();
                                    let note = link.save_file(&device, &song).await.unwrap_or_else(|e| e);
                                    // the music folder may have just been made and added, and the shell's copy of the settings has to know
                                    let _ = outgoing.send(Reply::Settings(library.get_settings().await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    Some(Reply::Toast(note))
                                }
                                Request::Outputs => tokio::task::spawn_blocking(crate::audio::output_devices).await.ok().map(Reply::Outputs),
                                #[cfg(target_os = "ios")]
                                Request::LockCover(url) => {
                                    let bytes = match local_image_path(&url) {
                                        Some(path) => std::fs::read(path).ok(),
                                        None => match own_art(&link, &local, &url).await {
                                            Some(bytes) => bytes,
                                            None => fetch_bytes(&innertube, &crate::images::sized_cover(&url, 600)).await,
                                        },
                                    };
                                    // two files in turn, since the lock screen may still be reading the last one
                                    static TURN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                                    let turn = TURN.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                                    let file = std::env::temp_dir().join(format!("lock-cover-{}.img", turn as u8));
                                    bytes.filter(|bytes| std::fs::write(&file, bytes).is_ok()).map(|_| Reply::LockCover { url, file: file.to_string_lossy().into_owned() })
                                }
                                Request::Stats(span, back) => Some(Reply::Stats(library.stats(span, back).await)),
                                Request::SavePicture(name, w, h, pixels) => save_picture(name, w, h, pixels).await.map(Reply::Toast),
                                Request::Headphones => Some(Reply::Headphones(mochy_core::autoeq::list(&innertube.http, &library.covers_dir().with_file_name("cache")).await)),
                                Request::Headphone(picked) => Some(match mochy_core::autoeq::correction(&innertube.http, &picked).await {
                                    Ok(text) => Reply::Headphone(picked.name, text),
                                    Err(message) => Reply::Toast(message),
                                }),
                                Request::PickScript => {
                                    let Some(path) = crate::system::pick_file(crate::i18n::tr_str("Open an effect"), crate::i18n::tr_str("Effects"), &["eel", "jsfx", "txt"]).await else {
                                        return Ok(None);
                                    };
                                    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                    // real ones are a few kilobytes, so anything huge isn't one
                                    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() < 1024 * 1024);
                                    Some(match std::fs::read(&path).ok().filter(|_| small) {
                                        Some(bytes) => Reply::Script(name, String::from_utf8_lossy(&bytes).into_owned()),
                                        None => Reply::Toast("Couldn't read this effect file.".into()),
                                    })
                                }
                                Request::Import(ask) => {
                                    let tell = |news| {
                                        if outgoing.send(Reply::Import(news)).is_ok() {
                                            wake();
                                        }
                                    };
                                    let saved = || async {
                                        if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                            wake();
                                        }
                                    };
                                    importing.handle(ask, &library, &innertube, tell, saved).await?;
                                    None
                                }
                                Request::PickFont => match crate::system::pick_file("Choose a font", "Fonts", &["ttf", "otf", "ttc"]).await {
                                    None => None,
                                    Some(file) => Some(keep_font(&file, &library.data_dir().join("fonts")).map_or_else(|| Reply::Toast("That file isn't a font this app can read.".into()), |(name, path)| Reply::Font(name, path))),
                                },
                                Request::Room(ask, name) => {
                                    let spot = match ask {
                                        RoomAsk::Host { size, seats } => together::host_here(size, seats).await,
                                        RoomAsk::Find(code) => together::find_here(&code).await,
                                        RoomAsk::Make { server, size, seats, password } => together::make_on(&innertube.http, &server, size, seats, password).await,
                                        RoomAsk::Join { server, code, password } => together::join_on(&innertube.http, &server, &code, password).await,
                                    };
                                    Some(Reply::Room(spot.map(|spot| {
                                        let (code, local, wake) = (spot.code.clone(), spot.local, wake.clone());
                                        let (tell, heard) = mpsc::channel();
                                        let line = together::enter(spot, name, move |event| {
                                            if tell.send(event).is_ok() {
                                                wake();
                                            }
                                        });
                                        RoomWay { line, heard, code, local }
                                    })))
                                }
                                Request::Hear => {
                                    let heard = tokio::task::spawn_blocking(|| {
                                        #[cfg(target_os = "ios")]
                                        crate::ios::hearing(true);
                                        let heard = crate::audio::mic::listen(Duration::from_secs(10));
                                        #[cfg(target_os = "ios")]
                                        crate::ios::hearing(false);
                                        heard.map(|(sound, channels, rate)| mochy_core::recognise::fit(&sound, channels, rate))
                                    });
                                    let result = match heard.await {
                                        Ok(Ok(sound)) => mochy_core::recognise::name(&innertube.http, sound).await,
                                        Ok(Err(e)) => Err(e),
                                        Err(e) => Err(e.to_string()),
                                    };
                                    Some(Reply::Heard(result))
                                }
                                Request::FindSpeakers => Some(Reply::Speakers(cast::find(&innertube.http).await)),
                                Request::Cast(speaker) => Some(Reply::Cast(cast::Live::open(48_000).await.map(|live| {
                                    let (live, wake) = (Arc::new(live), wake.clone());
                                    Casting { session: cast::start(innertube.http.clone(), speaker, live.clone(), move || wake()), live }
                                }))),
                                Request::Backup(ask) => {
                                    backup(ask, &library, &innertube.http, &outgoing, &lib_outgoing).await;
                                    wake();
                                    None
                                }
                                Request::PickPicture => {
                                    let picked = crate::system::pick_file("Choose a playlist cover", "Pictures", &["png", "jpg", "jpeg", "webp"]).await;
                                    picked.map(Reply::PickedPicture)
                                }
                                Request::PickPlaylistCover { playlist_id } => {
                                    pick_and_save_cover(&library, &playlist_id, &lib_outgoing, &wake).await;
                                    None
                                }
                                Request::Playlist(edit) => {
                                    let note = match edit {
                                        PlaylistEdit::AddAll { songs, playlist_id, name } => {
                                            let count = songs.len();
                                            library.add_all_to_playlist(songs.into_iter().map(downloads::original_song).collect(), &playlist_id).await?;
                                            Some(if count == 1 { format!("Added to {name}.") } else { format!("Added {count} songs to {name}.") })
                                        }
                                        PlaylistEdit::Remove { song_id, playlist_id } => {
                                            library.remove_from_playlist(&song_id, &playlist_id).await?;
                                            Some("Taken out of the playlist.".to_string())
                                        }
                                        PlaylistEdit::Move { playlist_id, song_id, onto } => {
                                            library.move_in_playlist(&playlist_id, &song_id, &onto).await?;
                                            None
                                        }
                                        PlaylistEdit::Edit { id, name, description, cover } => {
                                            library.edit_playlist(&id, name, description).await?;
                                            match cover {
                                                Some(pick) => apply_cover(&library, &id, pick).await,
                                                None => None,
                                            }
                                        }
                                        PlaylistEdit::Create { id, name, description, cover, songs } => {
                                            library.create_playlist(id.clone(), name.clone(), description, None).await?;
                                            if !songs.is_empty() {
                                                library.add_all_to_playlist(songs.into_iter().map(downloads::original_song).collect(), &id).await?;
                                            }
                                            let trouble = match cover {
                                                Some(pick) => apply_cover(&library, &id, pick).await,
                                                None => None,
                                            };
                                            trouble.or_else(|| Some(format!("Made \u{201c}{name}\u{201d}.")))
                                        }
                                        PlaylistEdit::Delete(id) => {
                                            library.delete_playlist(&id).await?;
                                            Some("Playlist deleted.".to_string())
                                        }
                                        PlaylistEdit::TogglePin(id) => {
                                            library.toggle_pin(&id).await?;
                                            None
                                        }
                                        PlaylistEdit::ToggleInMine(id) => Some(if library.toggle_in_my_playlists(&id).await? {
                                            "Added to your playlists.".to_string()
                                        } else {
                                            "Removed from your playlists. It stays in From devices.".to_string()
                                        }),
                                    };
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    note.map(Reply::Toast)
                                }
                                Request::ToggleLike(song) => {
                                    let song = downloads::original_song(song);
                                    let (id, elsewhere) = (song.id.clone(), song.source.is_some());
                                    let liked = library.toggle_like(song).await?;
                                    let settings = library.get_settings().await;
                                    if !elsewhere && innertube.signed_in().await && crate::shell::likes_go_to_youtube(&settings) {
                                        let innertube = innertube.clone();
                                        tokio::spawn(async move { innertube.account_like(&id, liked).await });
                                    }
                                    if lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::RecordPlay { song, at } => {
                                    library.record_play(downloads::original_song(song), at).await?;
                                    None
                                }
                                Request::CheckpointListen(mut pending) => {
                                    pending.song = downloads::original_song(pending.song);
                                    library.checkpoint_listen(&pending);
                                    None
                                }
                                Request::SaveSession(session) => {
                                    library.save_session(session).await?;
                                    None
                                }
                                Request::RecordListen { song, started_ms, listened_ms } => {
                                    library.record_listen(downloads::original_song(song), started_ms, listened_ms).await?;
                                    None
                                }
                                Request::GetSettings => Some(Reply::Settings(library.get_settings().await)),
                                Request::UpdateSettings(number, settings) => {
                                    let _turn = saves.turn.lock().await;
                                    // a newer one holds everything this one does
                                    if number != saves.asked.load(Ordering::SeqCst) {
                                        return Ok(None);
                                    }
                                    let prev = library.get_settings().await;
                                    let saved = library.update_settings(settings).await;
                                    saves.done.store(number, Ordering::SeqCst);
                                    let saved = saved?;
                                    // a phone this computer steers takes the change too, without holding up the save
                                    let hub = link.clone();
                                    tokio::spawn(async move { hub.follow_settings().await });
                                    if saved.shared_folders != prev.shared_folders || saved.local_files != prev.local_files {
                                        local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                        let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                        let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    }
                                    mcp_host.lock().await.sync(crate::mcp::mcp_enabled(&saved)).await;
                                    Some(Reply::Saved(number, saved))
                                }
                                Request::StorageStats => Some(Reply::Storage(compute_storage(&library, &local).await)),
                                Request::ClearCache => {
                                    let cleared = clear_covers_cache(&library);
                                    let stats = compute_storage(&library, &local).await;
                                    let _ = outgoing.send(Reply::Storage(stats));
                                    Some(Reply::Toast(if cleared > 0 {
                                        format!("Cleared cached files ({} freed).", format_bytes(cleared))
                                    } else {
                                        "Cache is already clean.".into()
                                    }))
                                }
                                Request::ExportUserData => {
                                    export_user_data(&library, &outgoing, &wake).await;
                                    None
                                }
                                Request::SaveReport(words) => {
                                    save_report(words, &outgoing, &wake).await;
                                    None
                                }
                                Request::ClearKept => {
                                    let _ = std::fs::remove_dir_all(crate::kept::folder());
                                    None
                                }
                                Request::ImportUserData => {
                                    import_user_data(&library, &outgoing, &lib_outgoing, &wake).await;
                                    None
                                }
                                Request::LocalTracks => Some(Reply::LocalTracks { tracks: local.all().await, scanning: false }),
                                Request::PickMusicFolder => {
                                    if let Some(folder) = crate::system::pick_folder("Add a music folder").await {
                                        let path = folder.to_string_lossy().into_owned();
                                        let mut s = library.get_settings().await;
                                        if !s.shared_folders.contains(&path) {
                                            s.shared_folders.push(path);
                                            let saved = library.update_settings(s).await?;
                                            let _ = outgoing.send(Reply::Settings(saved.clone()));
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                            wake();
                                            let count = local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                            let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                            let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                            let _ = outgoing.send(Reply::Toast(format!("Indexed {count} local tracks.")));
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::PickLocalFiles => {
                                    let picked = crate::system::pick_files("Import audio files (plays straight from disk)", "Audio files", mochy_core::local::AUDIO).await;
                                    if !picked.is_empty() {
                                        let mut s = library.get_settings().await;
                                        let mut added = 0usize;
                                        for p in picked {
                                            // an iphone gets a copy in its songs folder, which is scanned as a whole
                                            if crate::system::MOBILE {
                                                added += usize::from(crate::system::keep_song(&p));
                                                continue;
                                            }
                                            let path = p.to_string_lossy().into_owned();
                                            if !s.local_files.contains(&path) {
                                                s.local_files.push(path);
                                                added += 1;
                                            }
                                        }
                                        if added > 0 {
                                            let saved = library.update_settings(s).await?;
                                            let _ = outgoing.send(Reply::Settings(saved.clone()));
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                            wake();
                                            local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                            let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                            let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                            let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                            let msg = if crate::system::MOBILE {
                                                format!("Added {}.", crate::importing::songs(added))
                                            } else if added == 1 { "Imported 1 song in-place.".into() } else { format!("Imported {added} songs in-place.") };
                                            let _ = outgoing.send(Reply::Toast(msg));
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::ScanOsLocal => {
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                    let _ = outgoing.send(Reply::Toast("Scanning your device for music...".into()));
                                    wake();
                                    let mut s = library.get_settings().await;
                                    let (found_folders, count) = local.scan_os(s.shared_folders.clone(), s.local_files.clone()).await;
                                    let mut new_folders = 0usize;
                                    for f in found_folders {
                                        if !s.shared_folders.contains(&f) {
                                            s.shared_folders.push(f);
                                            new_folders += 1;
                                        }
                                    }
                                    if new_folders > 0 {
                                        let saved = match library.update_settings(s).await {
                                            Ok(saved) => saved,
                                            Err(error) => {
                                                let previous = library.get_settings().await;
                                                local.rescan(previous.shared_folders, previous.local_files).await;
                                                let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                                return Err(error);
                                            }
                                        };
                                        let _ = outgoing.send(Reply::Settings(saved));
                                    }
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    Some(Reply::Toast(format!("Found {count} local songs.")))
                                }
                                Request::RemoveLocalFolder(folder) => {
                                    let mut s = library.get_settings().await;
                                    s.shared_folders.retain(|f| f != &folder);
                                    let saved = library.update_settings(s).await?;
                                    let _ = outgoing.send(Reply::Settings(saved.clone()));
                                    local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::RemoveLocalFile(file) => {
                                    let mut s = library.get_settings().await;
                                    s.local_files.retain(|f| f != &file);
                                    let saved = library.update_settings(s).await?;
                                    let _ = outgoing.send(Reply::Settings(saved.clone()));
                                    local.rescan(saved.shared_folders.clone(), saved.local_files.clone()).await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::RescanLocal => {
                                    let s = library.get_settings().await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: true });
                                    wake();
                                    let count = local.rescan(s.shared_folders, s.local_files).await;
                                    let _ = outgoing.send(Reply::LocalTracks { tracks: local.all().await, scanning: false });
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    let _ = outgoing.send(Reply::Storage(compute_storage(&library, &local).await));
                                    Some(Reply::Toast(format!("Indexed {count} local tracks.")))
                                }
                                Request::LinkState => {
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkOpenPairing => {
                                    let res = link.open_pairing().await;
                                    let _ = link_outgoing.send(LinkReply::PairingResult(res));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkClosePairing => {
                                    link.close_pairing().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkPair { peer_id, address, code } => {
                                    let res = link.pair(peer_id, address, code).await;
                                    let _ = link_outgoing.send(LinkReply::PairResult(res));
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkUpdateDevice { id, patch } => {
                                    link.update_device(&id, patch).await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkUnlink(id) => {
                                    link.unlink(&id).await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkSync(id) => {
                                    let result = link.sync(&id).await;
                                    let _ = link_outgoing.send(LinkReply::SyncResult { id, result });
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    wake();
                                    None
                                }
                                Request::LinkSyncProfile(id) => {
                                    let _ = link.sync_profile_from_device(&id).await;
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkRemoteStart(id) => {
                                    if let Err(e) = link.remote_start(&id).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkRemoteStop => {
                                    link.remote_stop().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkRemoteWatch(open) => {
                                    link.remote_watch(open);
                                    if open {
                                        link.poll_remote().await;
                                        if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                            wake();
                                        }
                                    }
                                    None
                                }
                                Request::LinkRemoteCommand { action, position, value } => {
                                    let mut body = json!({ "action": action });
                                    if let Some(pos) = position {
                                        body["position"] = json!((pos * 1000.0).round() as i64);
                                    }
                                    if let Some(value) = value {
                                        body["value"] = value;
                                    }
                                    if let Err(e) = link.remote_call("/control", Some(body)).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    link.poll_remote().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkRemoteQueue { action, index } => {
                                    let path = if action == "remove" { "/remove" } else { "/jump" };
                                    if let Err(e) = link.remote_call(path, Some(json!({ "index": index }))).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    link.poll_remote().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkHandOver { id, songs, index, position, paused } => {
                                    let has_song = !songs.is_empty();
                                    let result = match link.hand_over(&id, songs, index, position, paused).await {
                                        Ok(name) if has_song => LinkReply::Toast(format!("Playing on {name}.")),
                                        Ok(name) => LinkReply::Toast(format!("Controlling {name}")),
                                        Err(error) => LinkReply::RemoteError(error),
                                    };
                                    let _ = link_outgoing.send(result);
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkTakeOver(id) => {
                                    let result = match link.take_over(&id).await {
                                        Ok(_) => LinkReply::Toast("Playing here again.".into()),
                                        Err(error) => LinkReply::RemoteError(error),
                                    };
                                    let _ = link_outgoing.send(result);
                                    let _ = link_outgoing.send(LinkReply::State(link.state().await));
                                    wake();
                                    None
                                }
                                Request::LinkRemotePlay { songs, index, position, mode, title } => {
                                    if let Err(e) = link.remote_play(songs, index, position, &mode, title).await {
                                        let _ = link_outgoing.send(LinkReply::RemoteError(e));
                                    }
                                    link.poll_remote().await;
                                    if link_outgoing.send(LinkReply::State(link.state().await)).is_ok() {
                                        wake();
                                    }
                                    None
                                }
                                Request::LinkUpdatePlayer(mirror) => {
                                    link.update_player(mirror).await;
                                    None
                                }
                                Request::NowPlaying(accounts, listen) => {
                                    scrobble::now_playing(&innertube.http, &accounts, &listen).await;
                                    None
                                }
                                Request::Scrobble(accounts, listen) => match scrobble::scrobble(&innertube.http, &accounts, &listen).await {
                                    Ok(()) => None,
                                    Err(site) => Some(Reply::Integration(IntegrationNews::ScrobbleFailed(site))),
                                },
                                Request::LastfmConnect { key, secret } => Some(Reply::Integration(lastfm_sign_in(&innertube.http, &key, &secret).await)),
                                Request::Search { query, filter, hide_explicit } => {
                                    let result = match filter.as_deref() {
                                        None => innertube.search_summary(&query).await.map(|s| {
                                            let top = s.top.filter(|item| !hide_explicit || !is_explicit_item(item));
                                            let sections = s
                                                .sections
                                                .into_iter()
                                                .filter_map(|mut sec| {
                                                    sec.items = strip_explicit(sec.items, hide_explicit);
                                                    (!sec.items.is_empty()).then_some(sec)
                                                })
                                                .collect();
                                            SearchOutcome {
                                                top,
                                                sections,
                                                items: Vec::new(),
                                                corrected_query: s.corrected_query,
                                                did_you_mean: s.did_you_mean,
                                                continuation: None,
                                            }
                                        }),
                                        Some(f) => innertube.search(&query, f).await.map(|r| SearchOutcome {
                                            items: strip_explicit(r.items, hide_explicit),
                                            continuation: r.continuation,
                                            ..SearchOutcome::default()
                                        }),
                                    };
                                    Some(Reply::Search { query, filter, result: result.map_err(|_| "Couldn't search right now. Check your connection and try again.".to_string()) })
                                }
                                Request::SearchMore { query, filter, token, hide_explicit } => {
                                    let result = innertube
                                        .search_continuation(&token)
                                        .await
                                        .map(|r| (strip_explicit(r.items, hide_explicit), r.continuation))
                                        .map_err(|_| "Couldn't load more results right now.".to_string());
                                    Some(Reply::SearchMore { query, filter, result })
                                }
                                Request::SearchSuggestions { query, hide_explicit } => match innertube.search_suggestions(&query).await {
                                    Ok(mut suggestions) => {
                                        suggestions.items = strip_explicit(suggestions.items, hide_explicit);
                                        Some(Reply::SearchSuggestions { query, suggestions })
                                    }
                                    Err(_) => None,
                                },
                                Request::DjWords(song) => {
                                    let found = usual_lyrics(&song, &innertube, &lyrics, &library, &mods, false).await.filter(|l| l.is_synced);
                                    let starts = found.map(|l| l.lines.iter().filter(|l| l.text.chars().any(char::is_alphanumeric)).map(|l| l.time * 1000.0).collect()).unwrap_or_default();
                                    Some(Reply::DjWords(song.id, starts))
                                }
                                Request::DjGather { lists, words, kinds } => {
                                    // all at once, since someone's waiting for the music to start
                                    let mut jobs = tokio::task::JoinSet::new();
                                    for (kind, query) in words.into_iter().map(|w| (None, w)).chain(kinds.into_iter().map(|(k, w)| (Some(k), w))) {
                                        let innertube = innertube.clone();
                                        jobs.spawn(async move { (kind, found_songs(&innertube, &query).await) });
                                    }
                                    for list in lists {
                                        let (innertube, library) = (innertube.clone(), library.clone());
                                        jobs.spawn(async move {
                                            let Ok(mut all) = load_collection(&innertube, &library, &CollectionId::Playlist(list)).await else { return (None, Vec::new()) };
                                            // the first pages of a very long one are plenty, and nobody waits for the rest
                                            if all.continuation.is_some() {
                                                let _ = tokio::time::timeout(Duration::from_secs(6), append_playlist_pages(&innertube, &mut all.songs, all.continuation)).await;
                                            }
                                            (None, all.songs)
                                        });
                                    }
                                    let (mut known, mut new) = (Vec::new(), Vec::new());
                                    while let Some(done) = jobs.join_next().await {
                                        match done {
                                            Ok((Some(kind), songs)) => new.extend(songs.into_iter().map(|s| (kind.clone(), s))),
                                            Ok((None, songs)) => known.extend(songs),
                                            Err(_) => {}
                                        }
                                    }
                                    Some(Reply::DjGathered(known, new))
                                }
                                Request::DjAlike(id) => {
                                    let endpoint = WatchEndpoint { video_id: Some(id.clone()), playlist_id: Some(format!("RDAMVM{id}")), params: Some("wAEB".into()), index: None };
                                    Some(Reply::DjAlike(id, innertube.next(endpoint, None).await.map(|n| n.items).unwrap_or_default()))
                                }
                                Request::DjFind(query) => Some(Reply::DjSongs(match innertube.search(&query, "songs").await {
                                    Ok(found) => Ok(found.items.into_iter().filter_map(|item| match item { YTItem::Song(song) => Some(song), _ => None }).take(20).collect()),
                                    Err(_) => Err("Couldn't search right now. Check your connection.".into()),
                                })),
                                Request::Moods => Some(Reply::Moods(innertube.moods_and_genres().await.map_err(|_| "Couldn't load the categories.".to_string()))),
                                Request::Category { browse_id, params } => {
                                    let result = innertube.browse_section(&browse_id, params.as_deref()).await.map_err(|_| "Couldn't open this category. Try again.".to_string());
                                    Some(Reply::Category { browse_id, result })
                                }
                                Request::MoodCovers { browse_id, params } => {
                                    let _permit = mood_gate.acquire_owned().await.ok();
                                    let covers = match innertube.browse_section(&browse_id, params.as_deref()).await {
                                        Ok(items) => pick_mood_covers(&items),
                                        Err(_) => Vec::new(),
                                    };
                                    Some(Reply::MoodCovers { browse_id, params, covers })
                                }
                                Request::Artist(id) => {
                                    let result = match innertube.artist(&id).await {
                                        Ok(page) => {
                                            // publish apple music editorial immediately for logo, still and bio before any fallback video lookup
                                            let http = innertube.http.clone();
                                            let artist_name = page.artist.title.clone();
                                            let top_songs = crate::pages::artist::artist_songs(&page);
                                            let out = outgoing.clone();
                                            let wk = wake.clone();
                                            let aid = id.clone();
                                            tokio::spawn(async move {
                                                let mut apple = crate::canvas::lookup_artist_editorial(&http, &artist_name).await;
                                                if apple.is_some() && out.send(Reply::ArtistEditorial { id: aid.clone(), apple: apple.clone() }).is_ok() {
                                                    wk();
                                                }
                                                let has_video = apple.as_ref().and_then(|a| a.preferred_video()).is_some();
                                                if !has_video {
                                                    if let Some(fb) = crate::canvas::lookup_artist_fallback_video(&http, &artist_name, &top_songs).await {
                                                        apple.get_or_insert_with(Default::default).video = Some(fb);
                                                        if out.send(Reply::ArtistEditorial { id: aid, apple }).is_ok() {
                                                            wk();
                                                        }
                                                    }
                                                }
                                            });
                                            Ok(ArtistData { page, apple: None })
                                        }
                                        Err(_) => Err("Couldn't open this artist. Check your connection and try again.".to_string()),
                                    };
                                    Some(Reply::Artist { id, result })
                                }
                                Request::ArtistEditorial { id, name } => {
                                    let apple = crate::canvas::lookup_artist_editorial(&innertube.http, &name).await;
                                    apple.map(|a| Reply::ArtistEditorial { id, apple: Some(a) })
                                }
                                Request::ArtistClip { id, url, high_quality } => {
                                    let tier = if high_quality { "hq" } else { "lq" };
                                    let side = if high_quality { 1080 } else { 540 };
                                    let clip = crate::canvas::save_clip(&innertube.http, format!("{tier}_artist_{id}"), url, side, 28).await;
                                    Some(Reply::ArtistClip { id, clip })
                                }
                                Request::SongAbout(song) => {
                                    let song_id = song.id.clone();
                                    let out = outgoing.clone();
                                    let wk = wake.clone();
                                    mochy_core::song_about::load(&innertube, &song, move |about| {
                                        if out.send(Reply::SongAbout { song_id: song_id.clone(), about }).is_ok() {
                                            wk();
                                        }
                                    })
                                    .await;
                                    None
                                }
                                Request::VideoStream { song, high_quality } => {
                                    let song_id = song.id.clone();
                                    let stream = match innertube.find_music_video_id(&song).await {
                                        Some(vid) => innertube.video_stream(&vid, high_quality).await.ok(),
                                        None => None,
                                    };
                                    Some(Reply::VideoStream { song_id, stream })
                                }
                                Request::Modules => Some(Reply::Modules(mods.read().await.clone())),
                                Request::ModuleCatalog => Some(Reply::ModuleCatalog(modules::catalog(&innertube.http).await)),
                                Request::ModuleAdd(link) => match modules::fetch(&innertube.http, &library.data_dir(), &link).await {
                                    Ok(module) => {
                                        let mut list = mods.write().await;
                                        let name = module.name.clone();
                                        install_module(&library.data_dir(), &mut list, module)?;
                                        let _ = outgoing.send(Reply::Toast(format!("Added {name}.")));
                                        Some(Reply::Modules(list.clone()))
                                    }
                                    Err(message) => Some(Reply::Toast(message)),
                                },
                                Request::ModulePickFile => {
                                    let picked = crate::system::pick_file("Import a module", "Module archives", &["zip", "mochy", "json"]).await;
                                    if let Some(path) = picked {
                                        let data_dir = library.data_dir();
                                        let res = tokio::task::spawn_blocking(move || modules::install_file(&data_dir, &path))
                                            .await
                                            .unwrap_or_else(|_| Err("Couldn't read that module.".into()));
                                        match res {
                                            Ok(module) => {
                                                let mut list = mods.write().await;
                                                let name = module.name.clone();
                                                install_module(&library.data_dir(), &mut list, module)?;
                                                let _ = outgoing.send(Reply::Toast(format!("Added {name}.")));
                                                Some(Reply::Modules(list.clone()))
                                            }
                                            Err(message) => Some(Reply::Toast(message)),
                                        }
                                    } else {
                                        Some(Reply::Modules(mods.read().await.clone()))
                                    }
                                }
                                Request::ModuleSave(module) => {
                                    let mut list = mods.write().await;
                                    let mut next = list.clone();
                                    if module.enabled && module.theme.is_some() {
                                        for other in next.iter_mut().filter(|other| other.id != module.id && other.theme.is_some()) {
                                            other.enabled = false;
                                        }
                                    }
                                    if let Some(slot) = next.iter_mut().find(|m| m.id == module.id) {
                                        *slot = module;
                                    }
                                    modules::save(&library.data_dir(), &next)?;
                                    *list = next;
                                    Some(Reply::Modules(list.clone()))
                                }
                                Request::ModuleRemove(id) => {
                                    let mut list = mods.write().await;
                                    let next: Vec<_> = list.iter().filter(|m| m.id != id).cloned().collect();
                                    modules::save(&library.data_dir(), &next)?;
                                    for removed in list.iter().filter(|m| m.id == id) {
                                        modules::remove_files(removed);
                                    }
                                    *list = next;
                                    Some(Reply::Modules(list.clone()))
                                }
                                Request::Profile(edit) => {
                                    let news = tokio::task::spawn_blocking(move || match edit {
                                        ProfileEdit::Create(name) => profiles::create(&name).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Rename { id, name } => profiles::rename(&id, &name).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Delete(id) => profiles::delete(&id).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Passcode { id, code } => profiles::set_passcode(&id, code.as_deref()).map(|_| ProfileNews::Changed(profiles::load())).unwrap_or_else(ProfileNews::Failed),
                                        ProfileEdit::Check { id, code } => ProfileNews::Checked { result: profiles::check(&id, &code), id },
                                    })
                                    .await
                                    .unwrap_or_else(|_| ProfileNews::Failed("Something went wrong with the profiles. Try again.".into()));
                                    Some(Reply::Profiles(news))
                                }
                                Request::CheckUpdate { previews, manual } => {
                                    let news = match updater::check(&innertube.http, env!("CARGO_PKG_VERSION"), previews).await {
                                        Ok(Some(release)) => UpdateNews::Available(release),
                                        Ok(None) => UpdateNews::UpToDate { manual },
                                        Err(message) => UpdateNews::CheckFailed { message, manual },
                                    };
                                    Some(Reply::Update(news))
                                }
                                Request::DownloadUpdate(release) => {
                                    // progress goes out every couple of percent so the settings card moves without flooding the ui
                                    let last = std::sync::atomic::AtomicU32::new(0);
                                    let (tx, wk) = (outgoing.clone(), wake.clone());
                                    let result = updater::download(&innertube.http, &release, |p| {
                                        let step = (p * 50.0) as u32;
                                        if last.swap(step, std::sync::atomic::Ordering::Relaxed) != step && tx.send(Reply::Update(UpdateNews::Progress(p))).is_ok() {
                                            wk();
                                        }
                                    })
                                    .await;
                                    Some(Reply::Update(match result {
                                        Ok(prepared) => UpdateNews::Ready(prepared),
                                        Err(message) => UpdateNews::Failed(message),
                                    }))
                                }
                                Request::ListenbrainzCheck(token) => {
                                    Some(Reply::Integration(IntegrationNews::ListenbrainzChecked(scrobble::listenbrainz_user(&innertube.http, &token).await)))
                                }
                                Request::McpRestart => {
                                    let current = library.get_settings().await;
                                    mcp_host.lock().await.stop();
                                    mcp_host.lock().await.sync(crate::mcp::mcp_enabled(&current)).await;
                                    None
                                }
                            }) }.await;
                            let reply = match result {
                                Ok(reply) => reply,
                                Err(message) => {
                                    let _ = lib_outgoing.send(LibraryReply::Snapshot(library.snapshot().await));
                                    let _ = outgoing.send(Reply::Settings(library.get_settings().await));
                                    Some(Reply::Toast(message))
                                }
                            };
                            if let Some(reply) = reply {
                                if outgoing.send(reply).is_ok() {
                                    wake();
                                }
                            }
                        });
                    }
                });
            })
            .map_err(|e| format!("Couldn't start the background worker ({e})."))?;
        let discord = Discord::start(option_env!("DISCORD_CLIENT_ID").unwrap_or_default().to_string());
        Ok(Self { saves, downloads, requests, discord, replies, library_replies, link_replies, mcp_commands })
    }

    pub fn home(&self) {
        let _ = self.requests.send(Request::Home);
    }

    pub fn recommend(&self, hide_explicit: bool) {
        let _ = self.requests.send(Request::Recommend { hide_explicit });
    }

    // blur softens it after scaling, fit preserves full aspect without cropping for transparent wordmarks
    pub fn image(&self, key: String, url: String, width: u32, height: u32, blur: f32, fit: bool) {
        let _ = self.requests.send(Request::Image { key, url, width, height, blur, fit });
    }

    pub fn lyrics(&self, song: SongItem, pick: LyricsPick) {
        let _ = self.requests.send(Request::Lyrics(song, pick));
    }

    pub(crate) fn import_lyrics(&self, song: SongItem) {
        let _ = self.requests.send(Request::ImportLyrics(song));
    }

    pub fn translate_lyrics(&self, song: SongItem, language: &'static str) {
        let _ = self.requests.send(Request::TranslateLyrics(song, language));
    }

    // asks every enabled source, for the source picker's list
    pub fn lyrics_scan(&self, song: SongItem) {
        let _ = self.requests.send(Request::LyricsScan(song));
    }

    pub fn set_lyrics_offset(&self, song_id: String, offset_ms: i32) {
        let _ = self.requests.send(Request::SetLyricsOffset { song_id, offset_ms });
    }

    pub fn canvas(&self, song: SongItem, high_quality: bool) {
        let _ = self.requests.send(Request::Canvas { song, high_quality });
    }

    pub fn collection_canvas(&self, key: String, title: String, artist: String, is_album: bool, first_song: Option<SongItem>, high_quality: bool) {
        let _ = self.requests.send(Request::CollectionCanvas { key, title, artist, is_album, first_song, high_quality });
    }

    // fresh skips the link youtube gave last time, for a retry after it stopped working
    pub fn stream(&self, song: &SongItem, high_quality: bool, fresh: bool) {
        self.stream_for_handoff(song, high_quality, fresh, None);
    }

    pub fn stream_for_handoff(&self, song: &SongItem, high_quality: bool, fresh: bool, handoff: Option<String>) {
        let _ = self.requests.send(Request::Stream { song: song.clone(), high_quality, fresh, handoff });
    }

    pub(crate) fn download_song(&self, song: SongItem, high_quality: bool) {
        let _ = self.requests.send(Request::DownloadSong { song, high_quality });
    }

    pub(crate) fn download_playlist(&self, playlist: DownloadPlaylist, continuation: Option<String>, high_quality: bool) {
        let _ = self.requests.send(Request::DownloadPlaylist { playlist, continuation, high_quality });
    }

    pub(crate) fn retry_download_lyrics(&self, song_id: Option<String>) {
        let _ = self.requests.send(Request::RetryDownloadLyrics(song_id));
    }

    pub(crate) fn save_download_covers(&self) {
        let _ = self.requests.send(Request::SaveDownloadCovers);
    }

    pub(crate) fn ungroup_download(&self, id: String) {
        let _ = self.requests.send(Request::UngroupDownload(id));
    }

    pub(crate) fn remove_download(&self, id: String, cancel: bool) {
        let _ = self.requests.send(Request::RemoveDownload { id, cancel });
    }

    pub fn recover(&self) {
        let _ = self.requests.send(Request::Recover);
    }

    pub fn modules(&self) {
        let _ = self.requests.send(Request::Modules);
    }

    pub(crate) fn module_catalog(&self) {
        let _ = self.requests.send(Request::ModuleCatalog);
    }

    pub fn module_add(&self, link: String) {
        let _ = self.requests.send(Request::ModuleAdd(link));
    }

    pub fn module_pick_file(&self) {
        let _ = self.requests.send(Request::ModulePickFile);
    }

    pub fn module_save(&self, module: Module) {
        let _ = self.requests.send(Request::ModuleSave(module));
    }

    pub fn module_remove(&self, id: String) {
        let _ = self.requests.send(Request::ModuleRemove(id));
    }

    pub fn more(&self, seed: &str, continuation: Option<String>) {
        let _ = self.requests.send(Request::More { seed: seed.to_string(), continuation });
    }

    pub fn collection(&self, id: CollectionId) {
        let _ = self.requests.send(Request::Collection(id));
    }

    pub fn next(&self, song_id: &str) {
        let _ = self.requests.send(Request::Next(song_id.to_string()));
    }

    pub fn correct_song(&self, song: SongItem) {
        let _ = self.requests.send(Request::CorrectSong(song));
    }

    pub fn library(&self) {
        let _ = self.requests.send(Request::Library);
    }

    pub fn set_playlist_cover(&self, playlist_id: String, cover: Option<String>) {
        let _ = self.requests.send(Request::SetPlaylistCover { playlist_id, cover });
    }

    pub fn save_from_device(&self, song: SongItem) {
        let _ = self.requests.send(Request::SaveFromDevice(song));
    }

    // a picture for a playlist that doesn't exist yet, cropped once the playlist is made
    pub fn pick_font(&self) {
        let _ = self.requests.send(Request::PickFont);
    }

    pub fn hear(&self) {
        let _ = self.requests.send(Request::Hear);
    }

    pub fn find_speakers(&self) {
        let _ = self.requests.send(Request::FindSpeakers);
    }

    pub fn cast(&self, speaker: cast::Speaker) {
        let _ = self.requests.send(Request::Cast(speaker));
    }

    pub fn dj_words(&self, song: SongItem) {
        let _ = self.requests.send(Request::DjWords(song));
    }

    pub fn dj_gather(&self, lists: Vec<String>, words: Vec<String>, kinds: Vec<(String, String)>) {
        let _ = self.requests.send(Request::DjGather { lists, words, kinds });
    }

    pub fn dj_alike(&self, id: &str) {
        let _ = self.requests.send(Request::DjAlike(id.into()));
    }

    pub fn dj_find(&self, query: &str) {
        let _ = self.requests.send(Request::DjFind(query.into()));
    }

    pub fn room(&self, ask: RoomAsk, name: String) {
        let _ = self.requests.send(Request::Room(ask, name));
    }

    pub fn backup(&self, ask: BackupAsk) {
        let _ = self.requests.send(Request::Backup(ask));
    }

    pub fn pick_picture(&self) {
        let _ = self.requests.send(Request::PickPicture);
    }

    // asks for the list of speakers, which comes back as an outputs reply
    pub fn outputs(&self) {
        let _ = self.requests.send(Request::Outputs);
    }

    pub fn pick_playlist_cover(&self, playlist_id: String) {
        let _ = self.requests.send(Request::PickPlaylistCover { playlist_id });
    }

    #[cfg(target_os = "ios")]
    pub fn lock_cover(&self, url: String) {
        let _ = self.requests.send(Request::LockCover(url));
    }

    pub fn headphones(&self) {
        let _ = self.requests.send(Request::Headphones);
    }

    pub fn headphone(&self, picked: mochy_core::autoeq::Headphone) {
        let _ = self.requests.send(Request::Headphone(picked));
    }

    pub fn pick_script(&self) {
        let _ = self.requests.send(Request::PickScript);
    }

    pub fn import(&self, ask: ImportAsk) {
        let _ = self.requests.send(Request::Import(ask));
    }

    pub fn playlist(&self, edit: PlaylistEdit) {
        let _ = self.requests.send(Request::Playlist(edit));
    }

    pub fn toggle_like(&self, song: SongItem) {
        let _ = self.requests.send(Request::ToggleLike(song));
    }

    // how long a finished song was really heard, for the stats here and on paired devices
    pub fn record_listen(&self, song: SongItem, started_ms: i64, listened_ms: i64) {
        let _ = self.requests.send(Request::RecordListen { song, started_ms, listened_ms });
    }

    pub fn record_play(&self, song: SongItem, at: i64) {
        let _ = self.requests.send(Request::RecordPlay { song, at });
    }

    // the song playing now, so a listen cut short by quitting is still counted at the next start
    pub fn checkpoint_listen(&self, song: SongItem, started_ms: i64, listened_ms: i64) {
        let _ = self.requests.send(Request::CheckpointListen(PendingListen { song, started_at: started_ms, listened_ms }));
    }

    pub fn save_session(&self, session: PlayerSession) {
        let _ = self.requests.send(Request::SaveSession(session));
    }

    pub fn update_settings(&self, settings: AppSettings) {
        let number = self.saves.asked.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.requests.send(Request::UpdateSettings(number, settings));
    }

    // whether this answer is older than what the window already shows
    pub fn outdated(&self, reply: &Reply) -> bool {
        let asked = self.saves.asked.load(Ordering::SeqCst);
        match reply {
            Reply::Saved(number, _) => *number != asked,
            Reply::Settings(_) => self.saves.done.load(Ordering::SeqCst) != asked,
            _ => false,
        }
    }

    pub fn storage_stats(&self) {
        let _ = self.requests.send(Request::StorageStats);
    }

    pub fn clear_cache(&self) {
        let _ = self.requests.send(Request::ClearCache);
    }

    pub fn save_report(&self, words: String) {
        let _ = self.requests.send(Request::SaveReport(words));
    }

    pub fn clear_kept(&self) {
        let _ = self.requests.send(Request::ClearKept);
    }

    pub fn export_user_data(&self) {
        let _ = self.requests.send(Request::ExportUserData);
    }

    pub fn import_user_data(&self) {
        let _ = self.requests.send(Request::ImportUserData);
    }

    pub fn pick_music_folder(&self) {
        let _ = self.requests.send(Request::PickMusicFolder);
    }

    pub fn pick_local_files(&self) {
        let _ = self.requests.send(Request::PickLocalFiles);
    }

    pub fn scan_os_local(&self) {
        let _ = self.requests.send(Request::ScanOsLocal);
    }

    pub fn local_tracks(&self) {
        let _ = self.requests.send(Request::LocalTracks);
    }

    pub fn remove_local_folder(&self, folder: String) {
        let _ = self.requests.send(Request::RemoveLocalFolder(folder));
    }

    pub fn remove_local_file(&self, file: String) {
        let _ = self.requests.send(Request::RemoveLocalFile(file));
    }

    pub fn rescan_local(&self) {
        let _ = self.requests.send(Request::RescanLocal);
    }

    pub fn link_state(&self) {
        let _ = self.requests.send(Request::LinkState);
    }

    pub fn link_open_pairing(&self) {
        let _ = self.requests.send(Request::LinkOpenPairing);
    }

    pub fn link_close_pairing(&self) {
        let _ = self.requests.send(Request::LinkClosePairing);
    }

    pub fn link_pair(&self, peer_id: Option<String>, address: Option<String>, code: String) {
        let _ = self.requests.send(Request::LinkPair { peer_id, address, code });
    }

    pub fn link_update_device(&self, id: String, patch: Value) {
        let _ = self.requests.send(Request::LinkUpdateDevice { id, patch });
    }

    pub fn link_unlink(&self, id: String) {
        let _ = self.requests.send(Request::LinkUnlink(id));
    }

    pub fn link_sync(&self, id: String) {
        let _ = self.requests.send(Request::LinkSync(id));
    }

    pub fn link_sync_profile(&self, id: String) {
        let _ = self.requests.send(Request::LinkSyncProfile(id));
    }

    pub fn link_remote_start(&self, id: String) {
        let _ = self.requests.send(Request::LinkRemoteStart(id));
    }

    pub fn link_remote_stop(&self) {
        let _ = self.requests.send(Request::LinkRemoteStop);
    }

    pub fn link_remote_watch(&self, open: bool) {
        let _ = self.requests.send(Request::LinkRemoteWatch(open));
    }

    pub fn link_remote_command(&self, action: &str, position: Option<f64>) {
        let _ = self.requests.send(Request::LinkRemoteCommand { action: action.to_string(), position, value: None });
    }

    // a button that says where it wants the phone to end up, like shuffle on or repeat off
    pub fn link_remote_set(&self, action: &str, value: Value) {
        let _ = self.requests.send(Request::LinkRemoteCommand { action: action.to_string(), position: None, value: Some(value) });
    }

    pub fn link_remote_queue(&self, action: &str, index: i64) {
        let _ = self.requests.send(Request::LinkRemoteQueue { action: action.to_string(), index });
    }

    pub fn link_remote_play(&self, songs: Vec<SongItem>, index: usize, position: f64, mode: &str, title: Option<String>) {
        let _ = self.requests.send(Request::LinkRemotePlay { songs, index, position, mode: mode.to_string(), title });
    }

    // what plays here goes over to a paired device, which this computer then steers
    pub fn link_hand_over(&self, id: String, songs: Vec<SongItem>, index: usize, position: f64, paused: bool) {
        let _ = self.requests.send(Request::LinkHandOver { id, songs, index, position, paused });
    }

    pub fn link_take_over(&self, id: String) {
        let _ = self.requests.send(Request::LinkTakeOver(id));
    }

    pub fn link_update_player(&self, mirror: PlayerMirror) {
        let _ = self.requests.send(Request::LinkUpdatePlayer(mirror));
    }

    pub fn now_playing(&self, accounts: Accounts, listen: Listen) {
        let _ = self.requests.send(Request::NowPlaying(accounts, listen));
    }

    pub fn scrobble(&self, accounts: Accounts, listen: Listen) {
        let _ = self.requests.send(Request::Scrobble(accounts, listen));
    }

    pub fn lastfm_connect(&self, key: String, secret: String) {
        let _ = self.requests.send(Request::LastfmConnect { key, secret });
    }

    // none searches everything at once, a filter asks for one kind
    pub fn search(&self, query: &str, filter: Option<&str>, hide_explicit: bool) {
        let _ = self.requests.send(Request::Search { query: query.to_string(), filter: filter.map(str::to_string), hide_explicit });
    }

    pub fn search_more(&self, query: &str, filter: &str, token: &str, hide_explicit: bool) {
        let _ = self.requests.send(Request::SearchMore {
            query: query.to_string(),
            filter: filter.to_string(),
            token: token.to_string(),
            hide_explicit,
        });
    }

    pub fn search_suggestions(&self, query: &str, hide_explicit: bool) {
        let _ = self.requests.send(Request::SearchSuggestions { query: query.to_string(), hide_explicit });
    }

    pub fn moods(&self) {
        let _ = self.requests.send(Request::Moods);
    }

    pub fn category(&self, browse_id: &str, params: Option<&str>) {
        let _ = self.requests.send(Request::Category { browse_id: browse_id.to_string(), params: params.map(str::to_string) });
    }

    pub fn mood_covers(&self, browse_id: &str, params: Option<&str>) {
        let _ = self.requests.send(Request::MoodCovers {
            browse_id: browse_id.to_string(),
            params: params.map(str::to_string),
        });
    }

    pub fn artist(&self, id: &str) {
        let _ = self.requests.send(Request::Artist(id.to_string()));
    }

    pub fn artist_editorial(&self, id: &str, name: &str) {
        let _ = self.requests.send(Request::ArtistEditorial { id: id.to_string(), name: name.to_string() });
    }

    pub fn artist_clip(&self, id: &str, url: &str, high_quality: bool) {
        let _ = self.requests.send(Request::ArtistClip { id: id.to_string(), url: url.to_string(), high_quality });
    }

    pub fn stats(&self, span: mochy_core::library::stats::Span, back: u32) {
        let _ = self.requests.send(Request::Stats(span, back));
    }

    pub fn save_picture(&self, name: &'static str, w: u32, h: u32, pixels: Vec<u8>) {
        let _ = self.requests.send(Request::SavePicture(name, w, h, pixels));
    }

    pub fn song_about(&self, song: SongItem) {
        let _ = self.requests.send(Request::SongAbout(song));
    }

    pub fn video_stream(&self, song: SongItem, high_quality: bool) {
        let _ = self.requests.send(Request::VideoStream { song, high_quality });
    }

    pub fn profile(&self, edit: ProfileEdit) {
        let _ = self.requests.send(Request::Profile(edit));
    }

    pub fn check_update(&self, previews: bool, manual: bool) {
        let _ = self.requests.send(Request::CheckUpdate { previews, manual });
    }

    pub fn download_update(&self, release: Release) {
        let _ = self.requests.send(Request::DownloadUpdate(release));
    }

    pub fn listenbrainz_check(&self, token: String) {
        let _ = self.requests.send(Request::ListenbrainzCheck(token));
    }

    // discord's status lives on its own thread, these only pass a wish along
    pub fn presence(&self, activity: Option<Activity>) {
        self.discord.set(activity);
    }

    pub fn discord_client(&self, id: String) {
        self.discord.set_client_id(id);
    }

    pub fn discord_status(&self) -> DiscordStatus {
        self.discord.status()
    }

    // everything that's landed since the last frame
    pub fn replies(&self) -> mpsc::TryIter<'_, Reply> {
        self.replies.try_iter()
    }

    pub fn library_replies(&self) -> mpsc::TryIter<'_, LibraryReply> {
        self.library_replies.try_iter()
    }

    pub fn link_replies(&self) -> mpsc::TryIter<'_, LinkReply> {
        self.link_replies.try_iter()
    }

    pub fn mcp_commands(&self) -> mpsc::TryIter<'_, crate::mcp::McpCommand> {
        self.mcp_commands.try_iter()
    }

    pub fn mcp_restart(&self) {
        let _ = self.requests.send(Request::McpRestart);
    }
}

// last.fm sign in trades a token approved in the browser for a session, waiting up to three minutes for the approval
async fn lastfm_sign_in(http: &reqwest::Client, key: &str, secret: &str) -> IntegrationNews {
    if key.trim().is_empty() || secret.trim().is_empty() {
        return IntegrationNews::LastfmFailed("Add a Last.fm API key and secret first.".into());
    }
    let token = match scrobble::lastfm_token(http, key, secret).await {
        Ok(t) => t,
        Err(e) => return IntegrationNews::LastfmFailed(format!("Last.fm said: {e}")),
    };
    if !mochy_core::integrations::open_in_browser(&scrobble::lastfm_approve_url(key, &token)) {
        return IntegrationNews::LastfmFailed("Couldn't open your browser for Last.fm.".into());
    }
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Some((user, session)) = scrobble::lastfm_session(http, key, secret, &token).await {
            return IntegrationNews::LastfmSignedIn { user, session };
        }
    }
    IntegrationNews::LastfmFailed("Last.fm wasn't approved in time. Try connecting again.".into())
}

fn read_manual_lyrics(path: &Path) -> Result<Lyrics, &'static str> {
    use mochy_core::lyrics::parser::LyricsParser;
    use std::io::Read;
    const LIMIT: u64 = 512 * 1024;
    let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default();
    let lrc = extension.eq_ignore_ascii_case("lrc");
    if !lrc && !extension.eq_ignore_ascii_case("txt") {
        return Err("Choose a .lrc or .txt lyrics file.");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Couldn't read this lyrics file.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("This lyrics file is larger than 512 KB.");
    }
    let raw = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let pairs = bytes[2..].chunks_exact(2);
        if !pairs.remainder().is_empty() {
            return Err("Save the lyrics file as UTF-8 or UTF-16.");
        }
        let units: Vec<_> = pairs.map(|pair| {
            if little { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) }
        }).collect();
        String::from_utf16(&units).map_err(|_| "Save the lyrics file as UTF-8 or UTF-16.")?
    } else {
        let text = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
            .map_err(|_| "Save the lyrics file as UTF-8 or UTF-16.")?;
        text.to_owned()
    };
    if raw.contains('\0') {
        return Err("Save the lyrics file as UTF-8 or UTF-16.");
    }
    let mut parsed = if lrc {
        let text = raw.lines().filter(|line| {
            let line = line.trim();
            !line.strip_prefix('[').and_then(|line| line.strip_suffix(']')).and_then(|line| line.split_once(':'))
                .is_some_and(|(tag, _)| ["ar", "al", "ti", "au", "by", "re", "ve", "length"].iter().any(|key| tag.eq_ignore_ascii_case(key)))
        }).collect::<Vec<_>>().join("\n");
        LyricsParser::parse(&text, LyricsProvider::Module)
    } else {
        LyricsParser::plain(&raw, LyricsProvider::Module)
    }.ok_or("This file has no lyrics.")?;
    parsed.provider_name = "Imported lyrics".to_owned();
    Ok(parsed)
}

async fn usual_lyrics(song: &SongItem, innertube: &InnerTube, lyrics: &LyricsService, library: &Library, mods: &tokio::sync::RwLock<Vec<Module>>, retry: bool) -> Option<Lyrics> {
    // A provider that stalls should not keep downloaded audio from becoming available.
    let timeout = Duration::from_secs(if retry { 50 } else { 28 });
    tokio::time::timeout(timeout, async {
        let enabled: Vec<_> = mods.read().await.iter().filter(|m| m.enabled && m.has_lyrics()).cloned().collect();
        let original = downloads::original_song(song.clone());
        for module in enabled {
            if let Some(found) = modules::lyrics(&innertube.http, &module, &track_of(&original)).await {
                if !found.lines.is_empty() {
                    return Some(found);
                }
            }
        }
        let settings = library.get_settings().await;
        let providers = settings.ordered_enabled_providers();
        let order_first = settings.prefs.pointer("/nowPlaying/lyricsOrderOverride").and_then(Value::as_bool).unwrap_or(false);
        let query = LyricsQuery::from_song(&original, None, None);
        if retry {
            let candidates = lyrics.all_candidates(query.clone(), &providers).await;
            LyricsService::pick_best(&candidates, &query, providers.len(), order_first).map(|best| best.lyrics)
        } else {
            lyrics.lyrics(query, &providers, order_first).await.best
        }.filter(|found| !found.lines.is_empty())
    }).await.ok().flatten()
}

async fn found_songs(innertube: &InnerTube, query: &str) -> Vec<SongItem> {
    let found = tokio::time::timeout(Duration::from_secs(12), innertube.search(query, "songs")).await;
    found.ok().and_then(Result::ok).map(|f| f.items.into_iter().filter_map(|item| match item { YTItem::Song(song) => Some(song), _ => None }).collect()).unwrap_or_default()
}

async fn append_playlist_pages(innertube: &InnerTube, songs: &mut Vec<SongItem>, mut continuation: Option<String>) -> bool {
    let mut seen = std::collections::HashSet::new();
    while let Some(token) = continuation {
        if !seen.insert(token.clone()) {
            return false;
        }
        let Ok((page, next)) = innertube.playlist_continuation(&token).await else { return false };
        songs.extend(page);
        continuation = next;
    }
    true
}

async fn load_collection(innertube: &InnerTube, library: &Library, id: &CollectionId) -> Result<Collection, String> {
    let sorry = |_| "Couldn't open this. Check your connection and try again.".to_string();
    match id {
        CollectionId::Album(browse_id) => {
            let page = innertube.album(browse_id).await.map_err(sorry)?;
            let artists = page.album.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
            let subtitle = match (artists.is_empty(), page.album.year) {
                (false, Some(y)) => format!("{artists} · {y}"),
                (false, None) => artists,
                (true, Some(y)) => y.to_string(),
                (true, None) => "Album".into(),
            };
            Ok(Collection { title: page.album.title, subtitle, cover: Some(page.album.thumbnail), songs: page.songs, continuation: None })
        }
        CollectionId::Playlist(playlist_id) => {
            if playlist_id == LOCAL_LIKED_ID {
                library.reload().await;
                let snap = library.snapshot().await;
                let cover = snap.liked_songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty());
                let subtitle = song_count_label(snap.liked_songs.len());
                return Ok(Collection { title: "Liked songs".into(), subtitle, cover, songs: snap.liked_songs, continuation: None });
            }
            if let Some((title, cover_choice, description, songs)) = library.playlist_songs(playlist_id).await {
                let picked = cover_choice.filter(|c| local_image_path(c).is_some() || c.starts_with("http://") || c.starts_with("https://") || c.starts_with("link-playlist-art:"));
                let cover = picked.or_else(|| songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty()));
                // what it's about leads, the way the phone puts the description under the title
                let count = song_count_label(songs.len());
                let subtitle = match description {
                    Some(about) => format!("{about} \u{b7} {count}"),
                    None => count,
                };
                return Ok(Collection { title, subtitle, cover, songs, continuation: None });
            }
            let page = innertube.playlist(playlist_id).await.map_err(sorry)?;
            let subtitle = page.playlist.author.clone().or(page.playlist.song_count_text.clone()).unwrap_or_else(|| "Playlist".into());
            Ok(Collection { title: page.playlist.title, subtitle, cover: page.playlist.thumbnail, songs: page.songs, continuation: page.continuation })
        }
    }
}

fn song_count_label(count: usize) -> String {
    let words = match count {
        0 => "No songs yet".into(),
        1 => "1 song".into(),
        n => format!("{n} songs"),
    };
    crate::i18n::tr(words.into()).into_owned()
}

fn install_module(dir: &Path, list: &mut Vec<modules::Module>, module: modules::Module) -> Result<(), String> {
    let validate = |shader: &Path| {
        let result = std::fs::read_to_string(shader).map_err(|e| e.to_string())
            .and_then(|source| crate::gfx::agsl_check(&source));
        if let Err(error) = result {
            crate::diag::log(&format!("Module shader {} ({}): {error}", module.name, shader.display()));
            return Err(format!("Couldn't load theme effect {}.", shader.file_name().unwrap_or_default().to_string_lossy()));
        }
        Ok(())
    };
    let result = if module.theme.is_some() {
        module.theme_shaders().into_iter().try_for_each(|relative| {
            let path = module.theme_asset(relative).ok_or_else(|| format!("Theme effect is missing: {relative}"))?;
            validate(&path)
        })
    } else {
        module.shader.as_deref().map_or(Ok(()), |path| validate(Path::new(path)))
    };
    if let Err(error) = result {
        modules::remove_files(&module);
        return Err(error);
    }
    modules::replace(dir, list, module)
}

// asks the user for a picture, crops it to a 720px square in playlist_covers, and updates the library
async fn pick_and_save_cover(library: &Library, playlist_id: &str, out: &mpsc::Sender<LibraryReply>, wake: &Wake) {
    let Some(source) = crate::system::pick_file("Choose a playlist cover", "Pictures", &["png", "jpg", "jpeg", "webp"]).await else { return };
    let covers_dir = library.covers_dir();
    let pid = playlist_id.to_string();
    let saved = tokio::task::spawn_blocking(move || save_picked_cover(&covers_dir, &pid, &source))
        .await
        .unwrap_or_else(|_| Err("Couldn't save that picture. Try again.".into()));
    let result = match saved {
        Ok(path) => {
            library.reload().await;
            library.set_playlist_cover(playlist_id, Some(path)).await
        }
        Err(message) => Err(message),
    };
    match result {
        Ok(_) => {
            if out.send(LibraryReply::Snapshot(library.snapshot().await)).is_ok() {
                wake();
            }
        }
        Err(message) => {
            if out.send(LibraryReply::CoverError(message)).is_ok() {
                wake();
            }
        }
    }
}

// sets a chosen cover, cropping and saving a picked picture first, and hands back what to tell the listener if the picture didn't work
async fn apply_cover(library: &Library, playlist_id: &str, pick: CoverPick) -> Option<String> {
    let cover = match pick {
        CoverPick::Style(key) => key,
        CoverPick::Picture(source) => {
            let (covers_dir, pid) = (library.covers_dir(), playlist_id.to_string());
            let saved = tokio::task::spawn_blocking(move || save_picked_cover(&covers_dir, &pid, &source)).await;
            match saved.unwrap_or_else(|_| Err("Couldn't save that picture. Try again.".into())) {
                Ok(path) => path,
                Err(message) => return Some(message),
            }
        }
    };
    library.set_playlist_cover(playlist_id, Some(cover)).await.err()
}

// center-crops a picked image to a 720px square jpeg under playlist_covers, matching the phone's export size
pub fn save_picked_cover(covers_dir: &Path, playlist_id: &str, source: &Path) -> Result<String, String> {
    let bytes = std::fs::read(source).map_err(|_| "Couldn't read that picture.".to_string())?;
    let decoded = image::load_from_memory(&bytes).map_err(|_| "Couldn't open that picture. Try a PNG, JPEG, or WebP image.".to_string())?;
    let square = decoded.resize_to_fill(PICKED_COVER_SIZE, PICKED_COVER_SIZE, image::imageops::FilterType::Lanczos3).to_rgb8();
    std::fs::create_dir_all(covers_dir).map_err(|_| "Couldn't create the covers folder.".to_string())?;
    let safe_id: String = playlist_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dest = covers_dir.join(format!("img.{safe_id}.{stamp}.jpg"));
    let mut out = std::fs::File::create(&dest).map_err(|_| "Couldn't save that picture.".to_string())?;
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, PICKED_COVER_QUALITY);
    encoder.encode_image(&square).map_err(|_| "Couldn't save that picture.".to_string())?;
    Ok(dest.to_string_lossy().into_owned())
}

async fn compute_storage(library: &Library, local: &LocalMusic) -> StorageStats {
    let tracks = local.all().await;
    let local_bytes: u64 = tracks.iter().map(|t| t.bytes).sum();
    let covers_bytes = dir_bytes(&library.covers_dir());
    StorageStats {
        library_bytes: library.store_size_bytes(),
        local_bytes,
        covers_bytes,
        kept_bytes: dir_bytes(&crate::kept::folder()),
    }
}

fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

fn clear_covers_cache(library: &Library) -> u64 {
    let cache = library.data_dir().join("cache");
    let freed = dir_bytes(&cache);
    let _ = std::fs::remove_dir_all(&cache);
    let songs = crate::kept::folder();
    let freed = freed + if songs.starts_with(&cache) { 0 } else { dir_bytes(&songs) };
    let _ = std::fs::remove_dir_all(&songs);
    freed
}

// every recommendation row at once, each kind sent home the moment it lands, with the artist pages fetched once for all the rows that use them
async fn recommend(recommender: &Recommender, library: &Library, hide_explicit: bool, out: &mpsc::Sender<Reply>, wake: &Wake) {
    let send = |reply: Reply| {
        if out.send(reply).is_ok() {
            wake();
        }
    };
    let taste = Taste::new(&library.listening().await);
    let songs = async {
        send(Reply::Recommended(RowKind::BecauseYouLike, recommender.because_you_like(&taste, hide_explicit).await));
    };
    let genres = async {
        let (yours, fresh) = recommender.genres(&taste, hide_explicit).await;
        send(Reply::Recommended(RowKind::YourGenre, yours));
        send(Reply::Recommended(RowKind::NewGenre, fresh));
    };
    let artists = async {
        let pages = recommender.artist_pages(&taste).await;
        let (live, music) = recommend::artist_videos(&pages, hide_explicit);
        send(Reply::ArtistVideos { live, music });
        send(Reply::Recommended(RowKind::NewFromArtists, recommend::new_from_artists(&pages, hide_explicit).into_iter().collect()));
        send(Reply::Recommended(RowKind::MoreLike, recommender.more_like(&taste, &pages, hide_explicit).await));
    };
    tokio::join!(songs, genres, artists);
}

// asks where a shared picture goes, saying nothing when they changed their mind
async fn save_picture(name: &str, w: u32, h: u32, pixels: Vec<u8>) -> Option<String> {
    let file = crate::system::save_file("Save picture", name, "PNG", &["png"]).await?;
    if image::save_buffer(&file, &pixels, w, h, image::ExtendedColorType::Rgba8).is_err() {
        return Some("Couldn't save this picture.".into());
    }
    crate::system::hand_over(&file).await.then(|| "Saved the picture.".into())
}

// a copy of a picked font beside the library, with the name it calls itself, none when it isn't one
fn keep_font(file: &Path, folder: &Path) -> Option<(String, String)> {
    const FONT_LIMIT: u64 = 12 * 1024 * 1024;
    if std::fs::metadata(file).ok()?.len() > FONT_LIMIT {
        return None;
    }
    let name = crate::gfx::font_name(&std::fs::read(file).ok()?)?;
    std::fs::create_dir_all(folder).ok()?;
    let kept = folder.join(file.file_name()?);
    if kept != file {
        std::fs::copy(file, &kept).ok()?;
    }
    Some((name, kept.to_string_lossy().into_owned()))
}

async fn backup(ask: BackupAsk, library: &Library, http: &reqwest::Client, out: &mpsc::Sender<Reply>, lib_out: &mpsc::Sender<LibraryReply>) {
    let toast = |words: String| drop(out.send(Reply::Toast(words)));
    match ask {
        BackupAsk::Look => {}
        BackupAsk::Now => match backup::run(library, http).await {
            Ok(_) => toast("Backed up.".into()),
            Err(e) => toast(e),
        },
        BackupAsk::Often(every_days) => {
            if let Err(e) = (Plan { every_days, ..Plan::read(library) }).save(library) {
                toast(e);
            }
        }
        BackupAsk::PickFolder => {
            if let Some(folder) = crate::system::pick_folder("Choose a folder for backups").await {
                let plan = Plan { place: Place::Folder { path: folder.to_string_lossy().into_owned() }, every_days: 1, ..Plan::default() };
                if let Err(e) = plan.save(library) {
                    toast(e);
                }
            }
        }
        // a server is asked first, so a wrong password is caught while the form's still there
        BackupAsk::Set(plan) => match backup::list(http, &plan.place).await.and_then(|_| plan.save(library)) {
            Ok(()) => {}
            Err(e) => toast(e),
        },
        BackupAsk::Restore(name) => match backup::fetch(http, &Plan::read(library).place, &name).await {
            Ok(raw) => match library.import_json(&raw).await {
                Ok(snap) => {
                    let _ = lib_out.send(LibraryReply::Snapshot(snap));
                    let _ = out.send(Reply::Settings(library.get_settings().await));
                    toast("Your backup is back.".into());
                }
                Err(e) => toast(format!("Couldn't import that backup ({e}).")),
            },
            Err(e) => toast(e),
        },
    }
    let plan = Plan::read(library);
    let files = (plan.place != Place::Off).then_some(());
    let files = match files {
        Some(()) => Some(backup::list(http, &plan.place).await),
        None => None,
    };
    let _ = out.send(Reply::Backup { plan, files });
}

async fn export_user_data(library: &Library, out: &mpsc::Sender<Reply>, wake: &Wake) {
    let Some(file) = crate::system::save_file("Export Hummoth backup", "hummoth-backup.json", "JSON", &["json"]).await else { return };
    let msg = match library.export_json().await {
        Ok(json) => match std::fs::write(&file, json) {
            Ok(()) if !crate::system::hand_over(&file).await => return,
            Ok(()) => "Exported your library and settings.".into(),
            Err(_) => "Couldn't write the backup file.".into(),
        },
        Err(e) => format!("Couldn't export your data ({e})."),
    };
    if out.send(Reply::Toast(msg)).is_ok() {
        wake();
    }
}

// the file goes where it's asked to, or on an iphone to whoever it's shared with
async fn save_report(words: String, out: &mpsc::Sender<Reply>, wake: &Wake) {
    let Some(file) = crate::system::save_file("Save the report", "hummoth-report.txt", "Text", &["txt"]).await else { return };
    let msg = match std::fs::write(&file, words) {
        Ok(()) if !crate::system::hand_over(&file).await => return,
        Ok(()) => "Report saved.",
        Err(_) => "Couldn't write the report.",
    };
    if out.send(Reply::Toast(msg.into())).is_ok() {
        wake();
    }
}

async fn import_user_data(library: &Library, out: &mpsc::Sender<Reply>, lib_out: &mpsc::Sender<LibraryReply>, wake: &Wake) {
    let Some(file) = crate::system::pick_file("Import Hummoth backup", "JSON", &["json"]).await else { return };
    let msg = match std::fs::read_to_string(&file) {
        Ok(raw) => match library.import_json(&raw).await {
            Ok(snap) => {
                let _ = lib_out.send(LibraryReply::Snapshot(snap));
                let _ = out.send(Reply::Settings(library.get_settings().await));
                "Imported your backup.".into()
            }
            Err(e) => format!("Couldn't import that backup ({e})."),
        },
        Err(_) => "Couldn't read that file.".into(),
    };
    if out.send(Reply::Toast(msg)).is_ok() {
        wake();
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

// what a module is asked about, the song's name, its first artist, album and length
fn track_of(song: &SongItem) -> modules::Track {
    modules::Track {
        title: song.title.clone(),
        artist: song.artists.first().map(|a| a.name.clone()).unwrap_or_default(),
        album: song.album.as_ref().map(|a| a.name.clone()),
        duration_secs: song.duration,
    }
}

// a song living on a paired phone plays from the phone over the wi-fi, and a file on this computer straight from the disk, while anything else is youtube's
async fn linked_or_local(link: &Arc<LinkHub>, local: &LocalMusic, song: &SongItem) -> Option<Result<Playable, String>> {
    let source = song.source.as_deref()?;
    let duration = song.duration.map(|d| d as f64);
    if let Some(device_id) = source.strip_prefix("link:") {
        return Some(start_device_stream(link, device_id, song, duration).await);
    }
    if source != "local" {
        return None;
    }
    let Some(track) = local.get(&song.id).await else {
        return Some(Err("Couldn't find this song's file on this device any more.".into()));
    };
    let ext = Path::new(&track.path).extension().and_then(|e| e.to_str()).unwrap_or("").to_uppercase();
    let Some(buffer) = StreamBuffer::from_file(PathBuf::from(&track.path)) else {
        return Some(Err("Couldn't find this song's file on this device any more.".into()));
    };
    let file_size = Some(buffer.len());
    let meta = StreamMeta {
        provider: "Local file".into(),
        codec: if ext.is_empty() { "FILE".into() } else { track.quality() },
        mime: Some(track.mime.clone()),
        sample_rate: track.sample_rate.map(i64::from),
        bitrate: None,
        loudness_db: None,
        file_size,
        media_id: song.id.clone(),
        device: None,
    };
    Some(Ok(Playable { buffer, duration, loudness_db: None, meta }))
}

// a song living on a paired phone, found again first when it moved, then downloaded over the wi-fi and never asked of youtube
async fn start_device_stream(link: &Arc<LinkHub>, device_id: &str, song: &SongItem, duration: Option<f64>) -> Result<Playable, String> {
    let path = format!("/file/{}", song.id);
    let away = "This song lives on a phone that isn't around right now. Open Hummoth there and try again.";
    let url = link.reach_file(device_id, &path, false).await.ok_or(away)?;
    let file = link.file_of(device_id, &song.id).await;
    let mime = file.as_ref().map(|f| f.mime.clone()).filter(|m| !m.is_empty());
    let meta = StreamMeta {
        provider: "Mochy Link".into(),
        // left empty so the stream info names what the decoder really found, a phone's mime can't tell aac from alac
        codec: String::new(),
        mime,
        file_size: file.as_ref().map(|f| f.bytes).filter(|b| *b > 0),
        media_id: song.id.clone(),
        device: link.device_name(device_id).await,
        ..StreamMeta::default()
    };
    let buffer = StreamBuffer::new();
    tokio::spawn(download_from_device(link.clone(), device_id.to_string(), path, url, buffer.clone()));
    Ok(Playable { buffer, duration, loudness_db: None, meta })
}

// a module's stream downloads the same way as youtube's, it just never asks youtube for a fresh link
fn start_module_stream(innertube: &Arc<InnerTube>, song_id: &str, found: modules::Found) -> Playable {
    let provider = if found.module.is_empty() { "Module".into() } else { found.module.clone() };
    let codec = if found.format.is_empty() { "MODULE".into() } else { found.format.to_uppercase() };
    let info = StreamInfo {
        url: found.url,
        proxy_url: String::new(),
        headers: Default::default(),
        codec: codec.clone(),
        sample_rate: None,
        bitrate: None,
        loudness_db: None,
        expires_at_unix: 0,
        is_hls: false,
        approx_duration: None,
        format_label: String::new(),
        content_length: None,
        mime_type: None,
        patched_init: None,
    };
    let buffer = StreamBuffer::new();
    tokio::spawn(download(innertube.clone(), song_id.to_string(), false, info, buffer.clone()));
    let meta = StreamMeta { provider, codec, media_id: song_id.to_string(), ..StreamMeta::default() };
    Playable { buffer, duration: None, loudness_db: None, meta }
}

// turns youtube's reason into a plain sentence, so a dropped connection isn't blamed on youtube
fn classify_stream_error(reason: &str) -> String {
    let lower = reason.to_lowercase();
    // the bot check is youtube doubting this computer for a while, not this song needing an account
    if lower.contains("not a bot") {
        return "YouTube is checking this isn't a bot. Try again in a moment.".into();
    }
    if lower.contains("sign in") || lower.contains("age") || lower.contains("login_required") {
        return "YouTube wants you signed in to play this one, so it was skipped.".into();
    }
    if lower.contains("network error") || lower.contains("dns") || lower.contains("timed out") {
        return "Couldn't reach YouTube. Check your connection and try again.".into();
    }
    "YouTube wouldn't hand over this song. Try again in a moment.".into()
}

async fn youtube_audio(innertube: &InnerTube, song_id: &str, high_quality: bool) -> Result<StreamInfo, String> {
    // youtube's player answer sometimes never comes, and past this saying so beats a song that silently never starts
    let asked = tokio::time::timeout(STREAM_TIMEOUT, innertube.stream(song_id, high_quality)).await;
    let info = match asked {
        Ok(Ok(info)) => info,
        Ok(Err(reason)) => {
            // youtube's own words go to the log, since the popup only says it in plain terms
            crate::diag::log(&format!("no link for {song_id}: {reason}"));
            return Err(classify_stream_error(&reason));
        }
        Err(_) => {
            crate::diag::log(&format!("no link for {song_id}: youtube didn't answer within {} seconds", STREAM_TIMEOUT.as_secs()));
            return Err("YouTube took too long to answer. Check your connection and try again.".into());
        }
    };
    if info.codec != "AAC" && info.codec != "Opus" {
        return Err("This song comes in a format the app can't play yet.".into());
    }
    Ok(info)
}

fn youtube_meta(song_id: &str, info: &StreamInfo) -> StreamMeta {
    StreamMeta {
        provider: "YouTube Music".into(),
        codec: info.codec.clone(),
        mime: info.mime_type.clone(),
        sample_rate: info.sample_rate,
        bitrate: info.bitrate,
        loudness_db: info.loudness_db,
        file_size: info.content_length,
        media_id: song_id.to_string(),
        device: None,
    }
}

// asks youtube where the song lives and starts downloading it, answering as soon as the first bytes can
async fn start_stream(innertube: &Arc<InnerTube>, song_id: &str, high_quality: bool) -> Result<Playable, String> {
    if let Some(kept) = crate::kept::find(&crate::kept::folder(), song_id, high_quality) {
        return Ok(kept);
    }
    let info = youtube_audio(innertube, song_id, high_quality).await?;
    let buffer = StreamBuffer::new();
    let (duration, loudness_db) = (info.approx_duration, info.loudness_db);
    let meta = youtube_meta(song_id, &info);
    let (innertube, id, whole, about) = (innertube.clone(), song_id.to_string(), buffer.clone(), meta.clone());
    tokio::spawn(async move {
        download(innertube, id.clone(), high_quality, info, whole.clone()).await;
        let _ = tokio::task::spawn_blocking(move || crate::kept::keep(&crate::kept::folder(), &id, high_quality, &whole, &about, duration)).await;
    });
    Ok(Playable { buffer, duration, loudness_db, meta })
}

#[allow(clippy::too_many_arguments)]
async fn save_download(innertube: &InnerTube, downloads: &Downloads, song: &SongItem, generation: u64, high_quality: bool, wake: &Wake, lyrics: impl std::future::Future<Output = Option<Lyrics>>, cover: impl std::future::Future<Output = Option<Vec<u8>>>) -> Result<(), String> {
    let save_error = |_| "Couldn't save the downloaded audio.".to_string();
    let pending = downloads.pending(generation).map_err(save_error)?;
    let report = |bytes, total| {
        downloads.progress(&song.id, generation, bytes, total);
        wake();
    };
    let audio = async {
        let info = youtube_audio(innertube, &song.id, high_quality).await?;
        let meta = youtube_meta(&song.id, &info);
        let duration = info.approx_duration;
        let mut file = FileTarget::new(std::fs::File::create(pending.audio()).map_err(save_error)?, &report);
        transfer_audio(innertube, &song.id, high_quality, info, &mut Transfer::File(&mut file)).await?;
        file.file.sync_all().map_err(save_error)?;
        let bytes = file.bytes;
        drop(file);
        crate::audio::verify_download(pending.audio())?;
        downloads.progress(&song.id, generation, bytes, Some(bytes));
        wake();
        Ok::<_, String>((meta, duration, bytes))
    };
    let ((meta, duration, bytes), lyrics, cover) = tokio::try_join!(audio, async { Ok(lyrics.await) }, async { Ok(cover.await) })?;
    if let Some(lyrics) = lyrics {
        if let Err(error) = pending.write_lyrics(&lyrics) {
            crate::diag::log(&format!("Couldn't save offline lyrics for {}: {error}", song.id));
        }
    }
    if let Some(cover) = cover {
        if let Err(error) = pending.write_cover(&cover) {
            crate::diag::log(&format!("Couldn't save offline cover for {}: {error}", song.id));
        }
    }
    downloads.commit(song, generation, &pending, &meta, duration, bytes).map_err(save_error)
}

// the whole song a chunk at a time into the buffer the decoder reads from, a link that stops working is swapped for a fresh one and the download carries on from the same byte
async fn download(innertube: Arc<InnerTube>, song_id: String, high_quality: bool, info: StreamInfo, buffer: Arc<StreamBuffer>) {
    let ok = transfer_audio(&innertube, &song_id, high_quality, info, &mut Transfer::Stream(&buffer)).await.is_ok();
    buffer.finish(ok);
}

enum Transfer<'a, 'report> {
    Stream(&'a Arc<StreamBuffer>),
    File(&'a mut FileTarget<'report>),
}

impl Transfer<'_, '_> {
    fn unwanted(&self) -> bool {
        matches!(self, Self::Stream(buffer) if unwanted(buffer))
    }

    fn set_total(&mut self, total: u64) {
        match self {
            Self::Stream(buffer) => buffer.set_total(total),
            Self::File(file) => file.total = Some(total),
        }
    }

    fn push(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Stream(buffer) => {
                buffer.push(bytes);
                Ok(())
            }
            Self::File(file) => file.write(bytes),
        }
    }
}

async fn transfer_audio(innertube: &InnerTube, song_id: &str, high_quality: bool, mut info: StreamInfo, target: &mut Transfer<'_, '_>) -> Result<(), String> {
    let mut at = 0u64;
    let mut total: Option<u64> = None;
    let mut refreshes = 0;
    let mut stalls = 0;
    loop {
        if target.unwanted() {
            return Err("Download cancelled.".into());
        }
        // asked for each piece, so a song still downloading moves onto the new connections once playback starts fresh
        let http = innertube.play_http();
        let mut fetched = None;
        for attempt in 0..DOWNLOAD_TRIES {
            let mut request = http.get(&info.url).header("Range", format!("bytes={}-{}", at, at + DOWNLOAD_CHUNK - 1)).timeout(Duration::from_secs(20));
            for (k, v) in &info.headers {
                request = request.header(k, v);
            }
            match request.send().await.and_then(|r| r.error_for_status()) {
                Ok(r) => {
                    fetched = Some(r);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await,
            }
        }
        let Some(response) = fetched else {
            // the link probably ran out, so a fresh one for the same format picks up where this stopped, and a module's link has no expiry so youtube isn't asked about it
            if refreshes < MAX_REFRESHES && info.expires_at_unix > 0 {
                refreshes += 1;
                innertube.invalidate_stream(song_id).await;
                if let Ok(Ok(fresh)) = tokio::time::timeout(STREAM_TIMEOUT, innertube.stream(song_id, high_quality)).await {
                    if fresh.codec == info.codec {
                        info = fresh;
                        continue;
                    }
                }
            }
            return Err("Couldn't download this song. Check your connection and try again.".into());
        };
        let before = at;
        match take_answer(response, target, &mut at, &mut total).await {
            Taken::Finished => return Ok(()),
            Taken::Stop => return Err("The audio transfer stopped before it could be saved.".into()),
            Taken::WriteFailed => return Err("Couldn't write the downloaded audio to disk.".into()),
            Taken::More => {}
        }
        // a connection that keeps dropping without moving forward is given up on
        stalls = if at > before { 0 } else { stalls + 1 };
        if stalls > DOWNLOAD_TRIES {
            return Err("The audio download was interrupted.".into());
        }
    }
}

// nothing will ever read this song, the player let go of it or skipped past it
fn unwanted(buffer: &Arc<StreamBuffer>) -> bool {
    Arc::strong_count(buffer) == 1 || buffer.dropped()
}

// how one ranged answer went, the whole song is here, more is still to come, or the download has to stop
enum Taken {
    Finished,
    More,
    Stop,
    WriteFailed,
}

// pours one ranged answer into the buffer from where the download got to
async fn take_answer(mut response: reqwest::Response, target: &mut Transfer<'_, '_>, at: &mut u64, total: &mut Option<u64>) -> Taken {
    // the content range header says the whole size, and a plain 200 means the server sent everything at once
    let is_partial = response.status().as_u16() == 206;
    let range = response.headers().get("content-range").and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes ")).and_then(|v| v.split_once('/'))
        .and_then(|(range, total)| Some((range.split_once('-')?.0.parse::<u64>().ok()?, total.parse::<u64>().ok()?)));
    if matches!(target, Transfer::File(_)) && is_partial && !range.is_some_and(|(start, size)| start == *at && start < size) {
        return Taken::Stop;
    }
    let size = range.map(|(_, size)| size).or(if response.status().as_u16() == 200 { response.content_length() } else { None });
    match (*total, size) {
        (None, Some(t)) => {
            *total = Some(t);
            target.set_total(t);
        }
        // a fresh link to a different file would splice two songs together, so it's better to stop
        (Some(known), Some(t)) if known != t => return Taken::Stop,
        _ => {}
    }
    let mut cut = false;
    // a server that ignored the range sent the song from its start, so what's already here is skipped
    let mut skip = if response.status().as_u16() == 200 { *at as usize } else { 0 };
    loop {
        if target.unwanted() {
            return Taken::Stop;
        }
        match response.chunk().await {
            Ok(Some(bytes)) => {
                mochy_core::usage::add(bytes.len());
                let fresh = &bytes[skip.min(bytes.len())..];
                skip -= skip.min(bytes.len());
                if matches!(target, Transfer::File(_)) && total.is_some_and(|size| *at + fresh.len() as u64 > size) {
                    return Taken::Stop;
                }
                if target.push(fresh).is_err() {
                    return Taken::WriteFailed;
                }
                *at += fresh.len() as u64;
            }
            Ok(None) => break,
            Err(_) => {
                cut = true;
                break;
            }
        }
    }
    if total.is_none_or(|t| *at >= t) && !cut {
        Taken::Finished
    } else {
        Taken::More
    }
}

// a phone's song a few megabytes at a time, and a dropped piece looks for the phone again and carries on from the same byte
async fn download_from_device(link: Arc<LinkHub>, device_id: String, path: String, mut url: String, buffer: Arc<StreamBuffer>) {
    let client = link.stream_client().clone();
    let mut at = 0u64;
    let mut total: Option<u64> = None;
    let mut misses = 0usize;
    loop {
        if unwanted(&buffer) {
            return buffer.finish(false);
        }
        let asked = client.get(&url).header("Range", format!("bytes={}-{}", at, at + LINK_CHUNK - 1)).timeout(Duration::from_secs(30)).send().await;
        let response = match asked {
            Ok(r) if r.status().is_success() => Some(r),
            // sharing switched off or the file gone, so asking again won't help
            Ok(r) if matches!(r.status().as_u16(), 403 | 404 | 416) => return buffer.finish(false),
            _ => None,
        };
        let before = at;
        if let Some(response) = response {
            match take_answer(response, &mut Transfer::Stream(&buffer), &mut at, &mut total).await {
                Taken::Finished => return buffer.finish(true),
                Taken::Stop | Taken::WriteFailed => return buffer.finish(false),
                Taken::More => {}
            }
        }
        misses = if at > before { 0 } else { misses + 1 };
        if misses > LINK_TRIES {
            return buffer.finish(false);
        }
        if misses > 0 {
            tokio::time::sleep(Duration::from_millis(500 * misses as u64)).await;
            // the phone may have moved to another address, or the wi-fi blinked, so it's said hello to again and the link signed fresh
            if let Some(fresh) = link.reach_file(&device_id, &path, misses >= 2).await {
                url = fresh;
            }
        }
    }
}

// a cover kept inside a song file on this computer or on a paired phone, none for a web url, and an empty answer when the file has no picture or the phone is away
async fn own_art(link: &LinkHub, local: &LocalMusic, url: &str) -> Option<Option<Vec<u8>>> {
    if let Some(id) = url.strip_prefix("local-art:") {
        return Some(local.art(id).await.map(|(bytes, _)| bytes));
    }
    if let Some(rest) = url.strip_prefix("link-playlist-art:") {
        let (device, pid) = rest.split_once(':')?;
        for ep in [format!("/playlist-cover/{pid}"), format!("/cover/playlist/{pid}")] {
            let Some(signed) = link.file_url(device, &ep).await else { return Some(None) };
            if let Some(answer) = link.stream_client().get(signed).timeout(IMAGE_TIMEOUT).send().await.ok().and_then(|r| r.error_for_status().ok()) {
                if let Ok(bytes) = answer.bytes().await {
                    if !bytes.is_empty() {
                        return Some(Some(bytes.to_vec()));
                    }
                }
            }
        }
        return Some(None);
    }
    let (device, song) = url.strip_prefix("link-art:")?.split_once(':')?;
    let Some(signed) = link.file_url(device, &format!("/cover/{song}")).await else { return Some(None) };
    let answer = link.stream_client().get(signed).timeout(IMAGE_TIMEOUT).send().await.ok().and_then(|r| r.error_for_status().ok());
    let Some(answer) = answer else { return Some(None) };
    Some(answer.bytes().await.ok().map(|b| b.to_vec()))
}

async fn download_cover(innertube: &InnerTube, url: &str, gate: &tokio::sync::Semaphore) -> Option<Vec<u8>> {
    const COVER_LIMIT: usize = 8 * 1024 * 1024;
    let _permit = gate.acquire().await.ok()?;
    let local = local_image_path(url);
    let bytes = if let Some(path) = local {
        tokio::task::spawn_blocking(move || {
            if std::fs::metadata(&path).ok()?.len() > COVER_LIMIT as u64 { return None; }
            std::fs::read(path).ok()
        }).await.ok()??
    } else {
        let sized = crate::images::sized_cover(url, 480);
        let mut response = innertube.http.get(sized).timeout(IMAGE_TIMEOUT).send().await.ok()?.error_for_status().ok()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            mochy_core::usage::add(chunk.len());
            if bytes.len() + chunk.len() > COVER_LIMIT { return None; }
            bytes.extend_from_slice(&chunk);
        }
        bytes
    };
    let trim = url.contains("i.ytimg.com/");
    tokio::task::spawn_blocking(move || {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        reader.limits(limits);
        let art = reader.decode().ok()?;
        let art = if trim { trim_letterbox(art) } else { art };
        let art = art.thumbnail(480, 480).to_rgb8();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&art).ok()?;
        Some(jpeg)
    }).await.ok()?
}

async fn download_song_cover(innertube: &InnerTube, song: &SongItem, gate: &tokio::sync::Semaphore) -> Option<Vec<u8>> {
    if !song.thumbnail.is_empty() {
        if let Some(cover) = download_cover(innertube, &song.thumbnail, gate).await {
            return Some(cover);
        }
    }
    download_cover(innertube, &format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", song.id), gate).await
}

async fn save_missing_covers(downloads: &Arc<Downloads>, innertube: &Arc<InnerTube>, library: &Arc<Library>, gate: &Arc<tokio::sync::Semaphore>, wake: &Wake) -> (usize, usize) {
    let mut jobs = tokio::task::JoinSet::new();
    for track in downloads.rows().into_iter().filter(|track| matches!(track.status, downloads::Status::Ready { .. }) && track.cover_file.is_none()) {
        let (downloads, innertube, gate, wake) = (downloads.clone(), innertube.clone(), gate.clone(), wake.clone());
        jobs.spawn(async move {
            let song = track.song;
            let Some(bytes) = download_song_cover(&innertube, &song, &gate).await else { return false };
            let saved = downloads.save_track_cover(&song, &bytes).is_ok();
            if saved { wake(); }
            saved
        });
    }
    for playlist in downloads.playlists().into_iter().filter(|playlist| playlist.cover_file.is_none()) {
        let (downloads, innertube, library, gate, wake) = (downloads.clone(), innertube.clone(), library.clone(), gate.clone(), wake.clone());
        jobs.spawn(async move {
            let cover = match playlist.cover {
                Some(cover) => Some(cover),
                None => load_collection(&innertube, &library, &CollectionId::Playlist(playlist.id.clone())).await.ok().and_then(|collection| collection.cover),
            };
            let Some(cover) = cover else { return false };
            let Some(bytes) = download_cover(&innertube, &cover, &gate).await else { return false };
            let saved = downloads.save_playlist_cover(&playlist.id, &bytes).is_ok();
            if saved { wake(); }
            saved
        });
    }
    let total = jobs.len();
    let mut saved = 0;
    while let Some(result) = jobs.join_next().await {
        saved += usize::from(matches!(result, Ok(true)));
    }
    (saved, total)
}

async fn fetch_image(innertube: &InnerTube, url: String, width: u32, height: u32, blur: f32, fit: bool) -> Option<Pixels> {
    if let Some(path) = local_image_path(&url) {
        return tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&path).ok()?;
            cover_pixels(&bytes, width, height, blur, false, fit)
        })
        .await
        .ok()?;
    }
    let is_ytimg = url.contains("i.ytimg.com/");
    let bytes = match fetch_bytes(innertube, &url).await {
        Some(bytes) => bytes,
        // not every video has a big still, so a missing one falls back to the small one that always exists
        None if url.contains("/maxresdefault.jpg") => fetch_bytes(innertube, &url.replace("/maxresdefault.jpg", "/hqdefault.jpg")).await?,
        None => return None,
    };
    tokio::task::spawn_blocking(move || cover_pixels(&bytes, width, height, blur, is_ytimg && !fit, fit)).await.ok()?
}

// recognizes picked cover files on disk (plain paths or file uris) without touching network urls
fn local_image_path(url: &str) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") {
        return None;
    }
    let path = Path::new(url.strip_prefix("file://").unwrap_or(url));
    path.is_absolute().then(|| crate::system::rehome(path))
}

// a cover that never answers would sit loading forever, so past the timeout it's given up on like any failed one
async fn fetch_bytes(innertube: &InnerTube, url: &str) -> Option<Vec<u8>> {
    let response = innertube.http.get(url).timeout(IMAGE_TIMEOUT).send().await.ok()?.error_for_status().ok()?;
    let bytes = response.bytes().await.ok()?;
    mochy_core::usage::add(bytes.len());
    Some(bytes.to_vec())
}

// decoded, cropped to fill covers or aspect fitted for transparent wordmarks, analysed and premultiplied off the main thread
fn cover_pixels(bytes: &[u8], width: u32, height: u32, blur: f32, trim: bool, fit: bool) -> Option<Pixels> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let image = if trim { trim_letterbox(decoded) } else { decoded };
    let (tw, th) = (width.max(1), height.max(1));
    let mut filled = if !fit && image.width() == tw && image.height() == th {
        image.into_rgba8()
    } else if fit {
        if image.width() == tw && image.height() == th {
            image.into_rgba8()
        } else {
            image.resize(tw, th, image::imageops::FilterType::Lanczos3).into_rgba8()
        }
    } else {
        image.resize_to_fill(tw, th, image::imageops::FilterType::CatmullRom).into_rgba8()
    };
    if blur > 0.0 {
        filled = image::imageops::blur(&filled, blur);
    }
    let (w, h) = (filled.width(), filled.height());
    let mut rgba = filled.into_raw();
    let sharp = blur <= 0.0;
    let grid = if fit { Vec::new() } else { crate::images::compute_grid(w, h, &rgba) };
    let theme = (sharp && !fit && w == h).then(|| crate::images::compute_theme_rgb(w, h, &rgba));
    let look = (sharp && !fit && w == h).then(|| crate::look::Look::from_cover(w, h, &rgba));
    // premultiply in place on this worker thread so the main thread only calls write_texture
    for p in rgba.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            p[0] = ((p[0] as u32 * a + 127) / 255) as u8;
            p[1] = ((p[1] as u32 * a + 127) / 255) as u8;
            p[2] = ((p[2] as u32 * a + 127) / 255) as u8;
        }
    }
    Some(Pixels { width: w, height: h, rgba, grid, theme, look })
}

// video stills come 4 by 3 with black bars over and under the picture, cut off so a crop never shows them
fn trim_letterbox(image: image::DynamicImage) -> image::DynamicImage {
    let gray = image.to_luma8();
    let (w, h) = gray.dimensions();
    let dark = |y: u32| (0..w).step_by(4).all(|x| gray.get_pixel(x, y)[0] < 20);
    let top = (0..h / 4).take_while(|&y| dark(y)).count() as u32;
    let bottom = (0..h / 4).take_while(|&y| dark(h - 1 - y)).count() as u32;
    // both bars or neither, so a cover that's simply dark along one edge keeps it
    if top < 4 || bottom < 4 {
        return image;
    }
    image.crop_imm(0, top, w, h - top - bottom)
}

fn is_explicit_item(item: &YTItem) -> bool {
    match item {
        YTItem::Song(s) => s.explicit,
        YTItem::Album(a) => a.explicit,
        _ => false,
    }
}

fn strip_explicit(items: Vec<YTItem>, hide: bool) -> Vec<YTItem> {
    if !hide {
        return items;
    }
    items.into_iter().filter(|i| !is_explicit_item(i)).collect()
}

// picks up to 2 unique non-empty cover URLs from a mood category, prioritising playlists and songs first
fn pick_mood_covers(items: &[YTItem]) -> Vec<String> {
    fn push_unique(out: &mut Vec<String>, url: Option<&str>) {
        if out.len() >= 2 {
            return;
        }
        if let Some(u) = url.map(str::trim).filter(|s| !s.is_empty()) {
            if !out.iter().any(|existing| existing == u) {
                out.push(u.to_string());
            }
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(2);
    for item in items {
        if matches!(item, YTItem::Playlist(_) | YTItem::Song(_)) {
            push_unique(&mut out, item.thumbnail());
        }
        if out.len() >= 2 {
            return out;
        }
    }
    for item in items {
        if !matches!(item, YTItem::Playlist(_) | YTItem::Song(_)) {
            push_unique(&mut out, item.thumbnail());
        }
        if out.len() >= 2 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires the four Android ZIPs in MOCHY_THEME_FIXTURES and a writable MOCHY_THEME_TEST_DIR"]
    fn install_android_theme_archives() {
        let fixtures = std::path::PathBuf::from(std::env::var_os("MOCHY_THEME_FIXTURES").expect("Android module fixture folder"));
        let output = std::path::PathBuf::from(std::env::var_os("MOCHY_THEME_TEST_DIR").expect("theme test profiles"));
        for (zip, id, shader_count, family, page_count) in [
            ("hiyuki-theme-v2_25_0.zip", "hiyuki-test", 0, None, 0),
            ("Kanso v1.3.2.zip", "kanso", 3, Some("Montserrat"), 1),
            ("mahiru-ui.zip", "com.mahiru.music", 4, Some("Lora"), 2),
            ("spotify-style-v4_4_mochyymodule.zip", "spotify-style", 0, None, 0),
        ] {
            let root = output.join(id).join("Hummoth");
            let module = mochy_core::modules::install_file(&root, &fixtures.join(zip))
                .unwrap_or_else(|error| panic!("{zip}: {error}"));
            assert!(module.theme.is_some(), "{zip}");
            assert_eq!(module.theme_shaders().len(), shader_count, "{zip}");
            let mut modules = mochy_core::modules::load(&root);
            super::install_module(&root, &mut modules, module)
                .unwrap_or_else(|error| panic!("{zip}: {error}"));
            let persisted = mochy_core::modules::load(&root);
            assert_eq!(persisted.iter().filter(|module| module.enabled).count(), 1);
            assert_eq!(persisted.last().unwrap().id, format!("zip.{id}"));
            let module = persisted.last().unwrap();
            let theme = module.theme.as_ref().unwrap();
            assert_eq!(theme["pages"].as_array().map_or(0, Vec::len), page_count);
            if let Some(expected) = family {
                let fonts = ["regular", "bold"].map(|key| module.theme_asset(theme["font"][key].as_str().unwrap()).unwrap());
                let mut text = crate::gfx::TextSystem::new();
                let style = crate::theme::font(20.0, crate::gfx::Color::WHITE);
                let sample = "Golden Hour · Live Player Preview";
                let regular = text.measure(sample, &style).0;
                text.set_module_fonts(&fonts, true);
                assert_eq!(text.module_family(), Some(expected));
                assert_ne!(regular, text.measure(sample, &style).0);
                text.set_module_fonts(&[], false);
                assert_eq!(regular, text.measure(sample, &style).0);
            }
            println!("{zip}: imported and reopened ({shader_count} effects, {page_count} pages, font {family:?})");
        }
    }

    use super::*;

    fn download_fixture() -> (PathBuf, Downloads, SongItem) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "mochy-offline-test-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let downloads = Downloads::new(&path);
        let song = serde_json::from_value(json!({
            "id": "offline_001", "title": "Offline test", "artists": [], "thumbnail": ""
        })).unwrap();
        (path, downloads, song)
    }

    #[test]
    fn imported_lyrics_keep_timing_and_survive_restart_without_the_original_file() {
        let (profile, downloads, song) = download_fixture();
        std::fs::create_dir_all(&profile).unwrap();
        let lrc = profile.join("song.LRC");
        let sample = "[ti:Test song]\r\n[offset:100]\r\n[00:01.20]日本語のテスト\r\n[00:03.40]次の行";
        let bytes: Vec<_> = [0xff, 0xfe].into_iter().chain(sample.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(&lrc, bytes).unwrap();
        let lyrics = read_manual_lyrics(&lrc).unwrap();
        assert!(lyrics.is_synced);
        assert_eq!(lyrics.lines.iter().find(|line| !line.text.is_empty()).unwrap().text, "日本語のテスト");
        assert!((lyrics.lines.iter().find(|line| !line.text.is_empty()).unwrap().time - 1.1).abs() < 0.002);
        downloads.save_manual_lyrics(&song, lyrics.clone()).unwrap();
        std::fs::remove_file(&lrc).unwrap();
        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        let mut offline = song.clone();
        offline.source = Some(downloads::SOURCE.into());
        let restored = reopened.manual_lyrics(&offline).unwrap();
        assert_eq!(restored.sync, lyrics.sync);
        assert_eq!(restored.lines.len(), lyrics.lines.len());
        for (saved, original) in restored.lines.iter().zip(&lyrics.lines) {
            assert_eq!(saved.text, original.text);
            assert!((saved.time - original.time).abs() < 1e-6);
        }
        let txt = profile.join("song.txt");
        std::fs::write(&txt, "\u{feff}日本語のテスト\r\n次の行").unwrap();
        let plain = read_manual_lyrics(&txt).unwrap();
        assert!(!plain.is_synced);
        assert_eq!(plain.lines.len(), 2);
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn translated_captions_reopen_by_language_without_replacing_the_original() {
        use mochy_core::lyrics::parser::LyricsParser;
        let (profile, downloads, song) = download_fixture();
        let original = LyricsParser::parse("[00:02.000]Original", LyricsProvider::Module).unwrap();
        let spanish = LyricsParser::parse("[00:02.000]Traducción", LyricsProvider::YouTubeCaptions).unwrap();
        downloads.save_manual_lyrics(&song, original).unwrap();
        downloads.cache_translation(&song.id, "es", &spanish).unwrap();
        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        let translated = reopened.translated_lyrics(&song.id, "es").unwrap();
        assert!(translated.is_synced);
        assert!(translated.lines.iter().any(|line| line.text == "Traducción" && line.time == 2.0));
        assert!(reopened.translated_lyrics(&song.id, "ja").is_none());
        assert!(reopened.manual_lyrics(&song).unwrap().lines.iter().any(|line| line.text == "Original"));
        assert!(downloads.cache_translation(&song.id, "../escape", &spanish).is_err());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[tokio::test]
    async fn offline_download_reopens_and_decodes_after_the_server_stops() {
        use std::io::{Read, Write};
        let (profile, downloads, song) = download_fixture();
        let (generation, _cancel) = downloads.begin(song.clone()).unwrap();
        let pending = downloads.pending(generation).unwrap();
        let sample_count = 9_600u32;
        let sample_bytes = sample_count * 2;
        let mut wave = Vec::new();
        wave.extend(b"RIFF");
        wave.extend((36 + sample_bytes).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16u32.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(48_000u32.to_le_bytes());
        wave.extend(96_000u32.to_le_bytes());
        wave.extend(2u16.to_le_bytes());
        wave.extend(16u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(sample_bytes.to_le_bytes());
        for index in 0..sample_count {
            let phase = (index % 109) as i16 - 54;
            wave.extend((phase * 140).to_le_bytes());
        }
        let total = wave.len() as u64;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let served = wave.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                socket.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n", total - 1).unwrap();
            socket.write_all(&served).unwrap();
        });
        let report = |bytes, total| downloads.progress(&song.id, generation, bytes, total);
        let mut file = FileTarget::new(std::fs::File::create(pending.audio()).unwrap(), &report);
        let response = reqwest::Client::builder().no_proxy().build().unwrap().get(url).send().await.unwrap();
        let (mut position, mut size) = (0, None);
        assert!(matches!(take_answer(response, &mut Transfer::File(&mut file), &mut position, &mut size).await, Taken::Finished));
        server.join().unwrap();
        assert_eq!((file.bytes, position, size), (total, total, Some(total)));
        drop(file);
        crate::audio::verify_download(pending.audio()).unwrap();
        let lyrics = mochy_core::lyrics::parser::LyricsParser::parse(
            "[00:00.00]First test line\n[00:00.10]Second test line", LyricsProvider::LrcLib,
        ).unwrap();
        downloads.commit(&song, generation, &pending, &StreamMeta::default(), Some(0.2), total).unwrap();
        assert!(downloads.ready_without_lyrics(&song));
        assert!(downloads.save_lyrics(&song, &lyrics, true).unwrap());
        assert!(!downloads.save_lyrics(&song, &lyrics, true).unwrap());
        let mut cover = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut cover).encode_image(&image::RgbImage::new(2, 2)).unwrap();
        downloads.save_track_cover(&song, &cover).unwrap();
        assert_eq!(std::fs::read(profile.join("Downloads").join(&song.id).join("audio")).unwrap(), wave);
        drop(downloads);

        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        let playable = reopened.playable(&song).unwrap();
        assert_eq!(playable.buffer.len(), total);
        assert_eq!(playable.duration, Some(0.2));
        let offline = downloads::offline_song(&reopened.rows()[0]).unwrap();
        assert_eq!(reopened.lyrics(&offline), Some(lyrics));
        assert_eq!(offline.thumbnail, song.thumbnail);
        assert_eq!(std::fs::read(reopened.song_cover(&offline)).unwrap(), cover);
        crate::audio::verify_download(profile.join("Downloads").join(&song.id).join("audio")).unwrap();
        // A late cancel cannot delete a completed download.
        reopened.cancel_or_delete(&song.id, true).unwrap();
        assert!(reopened.playable(&song).is_some());
        reopened.cancel_or_delete(&song.id, false).unwrap();
        reopened.load_saved();
        assert!(reopened.rows().is_empty());
        assert!(reopened.playable(&song).is_none());
        assert!(reopened.lyrics(&song).is_none());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn offline_playlist_order_survives_reopening_and_updates() {
        let (profile, downloads, first) = download_fixture();
        let mut second = first.clone();
        second.id = "offline_002".into();
        let playlist = DownloadPlaylist { id: "VLtest".into(), title: "Offline list".into(), songs: vec![second, first.clone(), first], cover: None, cover_file: None };
        downloads.update_playlist("VLtest", Some(playlist.clone())).unwrap();
        let cover = b"test cover bytes";
        downloads.save_playlist_cover("VLtest", cover).unwrap();

        let reopened = Downloads::new(&profile);
        reopened.load_saved();
        assert_eq!(reopened.playlists()[0].songs.iter().map(|song| song.id.as_str()).collect::<Vec<_>>(),
            ["offline_002", "offline_001", "offline_001"]);
        let path = reopened.playlists()[0].cover_file.clone().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), cover);
        reopened.update_playlist("VLtest", Some(DownloadPlaylist { title: "Updated".into(), ..playlist })).unwrap();
        reopened.load_saved();
        assert_eq!(reopened.playlists()[0].title, "Updated");
        reopened.update_playlist("VLtest", None).unwrap();
        reopened.load_saved();
        assert!(reopened.playlists().is_empty());
        assert!(!std::path::Path::new(&path).exists());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[tokio::test]
    async fn offline_download_cancel_removes_partial_data_without_affecting_a_retry() {
        let (profile, downloads, song) = download_fixture();
        let (old, cancelled) = downloads.begin(song.clone()).unwrap();
        assert!(downloads.begin(song.clone()).is_none());
        let pending = downloads.pending(old).unwrap();
        let audio = pending.audio();
        std::fs::write(&audio, b"partial file").unwrap();
        downloads.progress(&song.id, old, 12, Some(100));
        assert!(matches!(downloads.rows()[0].status, downloads::Status::Downloading { bytes: 12, total: Some(100) }));
        downloads.cancel_or_delete(&song.id, true).unwrap();
        cancelled.await.unwrap();
        drop(pending);
        assert!(!audio.exists());
        let (retry, _cancel) = downloads.begin(song.clone()).unwrap();
        assert_ne!(retry, old);
        downloads.fail(&song.id, old, "obsolete failure".into());
        assert!(matches!(downloads.rows()[0].status, downloads::Status::Downloading { bytes: 0, .. }));
        assert!(downloads.playable(&song).is_none());
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn local_image_paths_stay_separate_from_urls() {
        let abs = std::env::temp_dir().join("cover.jpg");
        assert_eq!(local_image_path("https://example.com/a.jpg"), None);
        assert_eq!(local_image_path("http://example.com/a.jpg"), None);
        assert_eq!(local_image_path("gt"), None);
        assert_eq!(local_image_path(abs.to_str().unwrap()), Some(abs));
        assert_eq!(local_image_path("file:///tmp/cover.jpg"), Some(PathBuf::from("/tmp/cover.jpg")));
    }

    #[test]
    fn picked_cover_crops_to_720_square() {
        let dir = std::env::temp_dir().join(format!("mochy-cover-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("wide.png");
        let img = image::RgbImage::from_pixel(400, 200, image::Rgb([180, 60, 120]));
        img.save(&src).unwrap();

        let saved = save_picked_cover(&dir.join("playlist_covers"), "pl.1", &src).unwrap();
        let bytes = std::fs::read(&saved).unwrap();
        let out = image::load_from_memory(&bytes).unwrap();
        assert_eq!((out.width(), out.height()), (720, 720));

        let px = cover_pixels(&bytes, 160, 160, 0.0, false, false).unwrap();
        assert_eq!((px.width, px.height), (160, 160));
        let fit_px = cover_pixels(&bytes, 160, 160, 0.0, false, true).unwrap();
        assert_eq!((fit_px.width, fit_px.height), (160, 160));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stream_error_messages_distinguish_network_from_youtube() {
        assert_eq!(
            classify_stream_error("VISIONOS: Network error: error sending request"),
            "Couldn't reach YouTube. Check your connection and try again."
        );
        assert_eq!(
            classify_stream_error("VISIONOS: LOGIN_REQUIRED"),
            "YouTube wants you signed in to play this one, so it was skipped."
        );
        assert_eq!(
            classify_stream_error("VISIONOS: only serves the start of the song"),
            "YouTube wouldn't hand over this song. Try again in a moment."
        );
    }

    #[test]
    fn pick_mood_covers_prioritizes_playlists_and_songs_with_dedupe() {
        use mochy_core::youtube::models::{AlbumItem, PlaylistItem};
        let album = YTItem::Album(AlbumItem {
            browse_id: "a1".into(),
            playlist_id: None,
            title: "Album".into(),
            artists: vec![],
            year: None,
            thumbnail: "https://example.com/album.jpg".into(),
            explicit: false,
        });
        let empty_pl = YTItem::Playlist(PlaylistItem {
            id: "p0".into(),
            title: "Empty".into(),
            author: None,
            song_count_text: None,
            thumbnail: Some("   ".into()),
        });
        let song1 = YTItem::Song(SongItem {
            id: "s1".into(),
            title: "Song 1".into(),
            artists: vec![],
            album: None,
            duration: None,
            thumbnail: "https://example.com/1.jpg".into(),
            explicit: false,
            music_video_type: None,
            source: None,
        });
        let dup_pl = YTItem::Playlist(PlaylistItem {
            id: "p1".into(),
            title: "Dup".into(),
            author: None,
            song_count_text: None,
            thumbnail: Some("https://example.com/1.jpg".into()),
        });
        let pl2 = YTItem::Playlist(PlaylistItem {
            id: "p2".into(),
            title: "Playlist 2".into(),
            author: None,
            song_count_text: None,
            thumbnail: Some("https://example.com/2.jpg".into()),
        });
        let picks = pick_mood_covers(&[album.clone(), empty_pl, song1, dup_pl, pl2]);
        assert_eq!(picks, vec!["https://example.com/1.jpg", "https://example.com/2.jpg"]);

        let fallback = pick_mood_covers(&[album]);
        assert_eq!(fallback, vec!["https://example.com/album.jpg"]);
    }
}
