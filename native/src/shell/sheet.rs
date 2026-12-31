// the sheet every menu shares, the phone's song menu look (YouTubeSongMenu.kt), big cards up top and groups of rows under, rising from the button or pointer that opened it

use super::settings_prefs::{animated_covers_enabled, canvas_high_quality, high_quality_stream, pref_bool, set_pref, yt_video_enabled};
use super::toast::ToastAct;
use super::Shell;
use crate::backend::{CollectionId, PlaylistEdit, LOCAL_LIKED_ID};
use crate::gfx::{Align, Color, Rect, Scene, TextSystem};
use crate::pages::Opened;
use crate::theme::{bold, font, title, ACCENT, ACCENT_INK, LIFT, LINE, PANEL as THEME_PANEL, SURFACE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, text, El, Id, Ui};
use crate::widgets::{bounce, hover, icon_button, slider, word_button};
use mochy_core::youtube::models::{AlbumItem, PlaylistItem, SongItem, YTItem};
use serde_json::json;

pub(super) const PANEL: Color = THEME_PANEL;
pub(super) const TILE: Color = SURFACE;
const DANGER: Color = Color::hex(0xff8a80);

// fixed sizes, so the panel's height is known before it's laid out and it can sit right on its button
pub(super) const WIDTH: f32 = 460.0;
pub(super) const PAD: f32 = 24.0;
const GAP: f32 = 8.0;
pub(super) const ROW_H: f32 = 54.0;
const HEAD_H: f32 = 44.0;
const NOTE_H: f32 = 48.0;
const TILE_H: f32 = 88.0;
// a menu opened by a right click sits at the pointer, and is a little smaller there
const MENU_W: f32 = 330.0;

// what a sheet is about
#[derive(Clone, Debug)]
pub(crate) enum Target {
    // a song, with the playlist of yours or the queue spot it was opened from so it can be taken out of there
    Song { song: SongItem, playlist: Option<String>, queued: Option<usize> },
    Album(AlbumItem),
    Playlist(PlaylistItem),
    // a playlist living here, editable when it was made on this computer rather than mirrored from a phone or the liked songs
    Own { id: String, name: String, editable: bool },
    Artist { id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    HideSong,
    BlockArtist,
    Together,
    Dj,
    StartDj,
    SharePicture,
    ImportLyrics,
    Download,
    PlayNext,
    AddToPlaylist,
    Share,
    ViewAlbum,
    ViewArtist,
    StartRadio,
    AddToQueue,
    Play,
    Shuffle,
    RemoveFromPlaylist,
    RemoveFromQueue,
    Edit,
    Pin,
    Delete,
    SongDetails,
    ToggleYtVideo,
    ToggleHqCovers,
    SleepTimer,
    Output,
    InMyPlaylists,
    Equalizer,
    Strings,
    StreamInfo,
    Rewind,
    Forward,
    ThemeSettings,
    RelatedSearch,
    Repeat,
    Speed,
    Translation,
    KeepBit,
    PlayAlong,
    Sing,
}

// one card or row, what it does, its icon and its words
#[derive(Clone, Copy)]
struct Item(Act, &'static str, &'static str);

// what the sheet shows, its actions or one of the sub views that open in the same panel
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Actions,
    Playlists,
    Delete,
    SongDetails,
    AboutSource,
    StreamInfo,
    SleepTimer,
    Output,
    Repeat,
    Speed,
    Translation,
    // a picture of the song or one of its lines, looked at before it's saved
    Picture,
    // a song picked in the middle of a set, mixed in or played right away
    MixIn,
}

// what to do with a list of songs once they're here
#[derive(Clone, Debug)]
enum Then {
    Play,
    Shuffle,
    PlayNext,
    AddToQueue,
    Radio,
    Dj,
    Ready,
    AddTo(String, String),
    NewPlaylist,
}

// whose songs a sheet is waiting on
#[derive(Clone, Debug, PartialEq, Eq)]
enum Waiting {
    Collection(CollectionId),
    Artist(String),
}

#[derive(Default)]
pub(crate) struct SheetState {
    open: bool,
    // kept after it closes, so the sheet fades out showing what it showed
    target: Option<Target>,
    page: Page,
    // true when a sub view was entered from the actions page so back returns there instead of closing
    return_to_actions: bool,
    anchor: Id,
    at: Option<(f32, f32)>,
    // a play, shuffle or add that's waiting for an album's, playlist's or artist's songs to arrive
    pending: Option<(Waiting, Then)>,
    // a song's rarer actions are showing too
    more: bool,
    // what was picked in the middle of a set, and the spot in it
    picked: Option<(Vec<SongItem>, usize)>,
}

impl SheetState {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub(super) fn set_page(&mut self, page: Page) {
        self.page = page;
    }

    // steps back one nested page inside the same panel before closing the sheet
    pub fn step_back(&mut self) -> bool {
        if !self.open {
            return false;
        }
        match self.page {
            Page::AboutSource => self.page = Page::SongDetails,
            Page::SongDetails | Page::StreamInfo | Page::Picture | Page::SleepTimer | Page::Output | Page::Repeat | Page::Speed | Page::Translation if self.return_to_actions => self.page = Page::Actions,
            Page::Playlists | Page::Delete => self.page = Page::Actions,
            _ => self.open = false,
        }
        true
    }
}

// opens a sheet beside the button it came from, or at the pointer for a right click
pub(super) fn open(shell: &mut Shell, target: Target, anchor: Id, at: Option<(f32, f32)>) {
    let s = &mut shell.sheet;
    s.open = true;
    s.target = Some(target);
    s.page = Page::Actions;
    s.return_to_actions = true;
    s.more = false;
    s.anchor = anchor;
    s.at = at;
}

// what to do with a song picked while the dj plays
pub(super) fn ask_mix_in(shell: &mut Shell, songs: Vec<SongItem>, index: usize) {
    let Some(song) = songs.get(index).cloned() else { return };
    open(shell, Target::Song { song, playlist: None, queued: None }, id("mix-in"), None);
    shell.sheet.page = Page::MixIn;
    shell.sheet.picked = Some((songs, index));
}

// one of the menu's own pages, for a snapshot
pub(super) fn show_page(shell: &mut Shell, page: Option<&str>) {
    let Some(song) = shell.current.clone() else { return };
    shell.sheet.page = match page {
        Some("details") => Page::SongDetails,
        Some("sound") => Page::StreamInfo,
        Some("source") => Page::AboutSource,
        Some("timer") => Page::SleepTimer,
        Some("output") => Page::Output,
        Some("speed") => Page::Speed,
        Some("repeat") => Page::Repeat,
        Some("translation") => Page::Translation,
        Some("playlists") => Page::Playlists,
        Some("line") => Page::Picture,
        Some("picture") => Page::Picture,
        Some("more") => {
            shell.sheet.more = true;
            return;
        }
        Some("list") => {
            shell.sheet.anchor = id("pointer-menu");
            return;
        }
        Some("mix") => {
            let songs = shell.queue.clone();
            return ask_mix_in(shell, songs, 0);
        }
        Some("edit") => {
            shell.sheet.close();
            return super::marks::open_edit(shell, &song);
        }
        _ => return,
    };
    shell.picture_line = (page == Some("line")).then(|| "Quiet as a glass harbour, boats asleep in a row".into());
    shell.song_about.prepare(&song);
}

// opens song details right over the title and artist text in the same menu panel style
pub(super) fn open_song_details(shell: &mut Shell, song: SongItem, anchor: Id) {
    shell.lyrics_menu = None;
    shell.song_about.prepare(&song);
    shell.backend.song_about(song.clone());
    let s = &mut shell.sheet;
    s.open = true;
    s.target = Some(Target::Song { song, playlist: None, queued: None });
    s.page = Page::SongDetails;
    s.return_to_actions = false;
    s.anchor = anchor;
    s.at = None;
}

// opens the sleep timer right over its badge in the same menu panel style
pub(super) fn open_sleep_timer(shell: &mut Shell, anchor: Id) {
    let Some(song) = shell.current.clone() else { return };
    shell.lyrics_menu = None;
    let s = &mut shell.sheet;
    s.open = true;
    s.target = Some(Target::Song { song, playlist: None, queued: None });
    s.page = Page::SleepTimer;
    s.return_to_actions = false;
    s.anchor = anchor;
    s.at = None;
}

// the speakers, tvs and devices the music can play on
pub(super) fn open_output(shell: &mut Shell, anchor: Id) {
    let Some(song) = shell.current.clone() else { return };
    open(shell, Target::Song { song, playlist: None, queued: None }, anchor, None);
    shell.sheet.page = Page::Output;
    shell.sheet.return_to_actions = false;
}

// a right click on any card or row, songs, albums, playlists and artists each get their own sheet
pub(super) fn open_item(shell: &mut Shell, item: YTItem, anchor: Id, at: Option<(f32, f32)>) {
    let target = match item {
        YTItem::Song(song) => Target::Song { song, playlist: None, queued: None },
        YTItem::Album(album) => Target::Album(album),
        YTItem::Artist(artist) => Target::Artist { id: artist.id },
        YTItem::Playlist(p) => match own_playlist(shell, &p.id) {
            Some(editable) => Target::Own { id: p.id, name: p.title, editable },
            None => Target::Playlist(p),
        },
    };
    open(shell, target, anchor, at);
}

// the album or playlist whose page is open
pub(super) fn open_list(shell: &mut Shell, list: CollectionId, anchor: Id) {
    let Some(page) = shell.route.as_ref() else { return };
    let (name, cover) = (page.opened.title.clone(), page.cover().map(str::to_string));
    let artists = page.songs().first().map(|s| s.artists.clone()).unwrap_or_default();
    let item = match list {
        CollectionId::Album(browse_id) => YTItem::Album(AlbumItem { browse_id, playlist_id: None, title: name, artists, year: None, thumbnail: cover.unwrap_or_default(), explicit: false }),
        CollectionId::Playlist(id) => YTItem::Playlist(PlaylistItem { id, title: name, author: None, song_count_text: None, thumbnail: cover }),
    };
    open_item(shell, item, anchor, None);
}

// a song in an open album or playlist, and in one of yours it can be taken out from here
pub(super) fn open_listed(shell: &mut Shell, song: SongItem, list: &CollectionId, anchor: Id, at: Option<(f32, f32)>) {
    let playlist = match list {
        CollectionId::Playlist(pid) if own_playlist(shell, pid) == Some(true) => Some(pid.clone()),
        _ => None,
    };
    open(shell, Target::Song { song, playlist, queued: None }, anchor, at);
}

// a song in the queue, which can be taken out of it from here
pub(super) fn open_queued(shell: &mut Shell, song: SongItem, spot: usize, anchor: Id, at: Option<(f32, f32)>) {
    open(shell, Target::Song { song, playlist: None, queued: Some(spot) }, anchor, at);
}

// one of the playlists made on this computer, the ones you can change
pub(super) fn is_yours(shell: &Shell, playlist_id: &str) -> bool {
    own_playlist(shell, playlist_id) == Some(true)
}

// whether a playlist lives here, and if so whether it can be changed
fn own_playlist(shell: &Shell, playlist_id: &str) -> Option<bool> {
    if playlist_id == LOCAL_LIKED_ID {
        return Some(false);
    }
    let snap = shell.library.snapshot()?;
    let found = snap.playlists.iter().chain(&snap.device_playlists).find(|p| p.id == playlist_id)?;
    Some(found.device_id.is_none())
}

// what most people open a song's menu for, as big buttons over its rows
fn tiles(shell: &Shell, song: &SongItem) -> [Item; 4] {
    let mix = if shell.dj.on() && shell.current.as_ref().is_none_or(|c| c.id != song.id) { "Mix it in" } else { "Start DJ" };
    [Item(Act::StartDj, "dj", mix), Item(Act::PlayNext, "playlistPlay", "Play next"), Item(Act::Sing, "mic", "Sing"), Item(Act::PlayAlong, "vinyl", "Play along")]
}

// the rows a song's menu always shows, the rest waiting under more
fn first_rows(shell: &Shell) -> &'static [Act] {
    if shell.sheet.anchor == id("fp-more") { &[Act::AddToPlaylist, Act::KeepBit, Act::SleepTimer, Act::Output] } else { &[Act::AddToPlaylist, Act::AddToQueue, Act::Download, Act::RemoveFromPlaylist, Act::RemoveFromQueue] }
}

// the cards and groups of rows each kind of sheet shows, in the phone's order
fn layout(shell: &Shell, target: &Target) -> (Vec<Item>, Vec<Vec<Item>>) {
    let play = vec![Item(Act::Play, "play", "Play"), Item(Act::Shuffle, "shuffle", "Shuffle")];
    let lists = [Item(Act::PlayNext, "playlistPlay", "Play next"), Item(Act::AddToQueue, "queueMusic", "Add to queue"), Item(Act::AddToPlaylist, "playlistAdd", "Add to a playlist"), Item(Act::Dj, "dj", "Mix with the DJ")];
    match target {
        Target::Song { song, playlist, queued } => {
            let from_player = shell.sheet.anchor == id("fp-more");
            let mut groups = vec![
                vec![Item(Act::AddToPlaylist, "playlistAdd", "Add to a playlist"), Item(Act::Share, "share", "Share"), Item(Act::ViewAlbum, "album", "View album"), Item(Act::ViewArtist, "artist", "View artist")],
                vec![Item(Act::StartRadio, "radio", "Start radio"), Item(Act::AddToQueue, "queueMusic", "Add to queue")],
            ];
            if from_player {
                let mut themed = Vec::new();
                for entry in shell.theme.player_menu() {
                    let item = match (entry["action"].as_str(), entry["sheet"].as_str(), entry["page"].as_str()) {
                        (Some("equalizer"), _, _) => Item(Act::Equalizer, "graphicEq", "Equalizer"),
                        (_, _, Some(_)) => Item(Act::ThemeSettings, "settings", "Theme settings"),
                        (_, Some("sleepTimer"), _) => Item(Act::SleepTimer, "clock", "Sleep timer"),
                        (_, Some("output"), _) => Item(Act::Output, "volume", "Device output"),
                        (_, Some("speed"), _) if shell.steer.is_none() => Item(Act::Speed, "speed", "Playback speed"),
                        (_, Some("lyricsTranslation"), _) => Item(Act::Translation, "lyrics", "Translate lyrics"),
                        _ => continue,
                    };
                    if !themed.iter().any(|other: &Item| other.0 == item.0) {
                        themed.push(item);
                    }
                }
                for (action, item) in [
                    ("streamInfo", Item(Act::StreamInfo, "info", "Stream info")),
                    ("rewind", Item(Act::Rewind, "prev", "Back 10 seconds")),
                    ("forward", Item(Act::Forward, "next", "Forward 10 seconds")),
                ] {
                    if shell.theme.declares_action(action) {
                        themed.push(item);
                    }
                }
                if shell.theme.related_search().is_some() {
                    themed.push(Item(Act::RelatedSearch, "search", "Find live versions"));
                }
                groups.push(vec![Item(Act::SharePicture, "share", "Share as a picture")]);
                let mut defaults = vec![
                    Item(Act::Strings, "equaliser", "Sound strings"),
                    Item(Act::KeepBit, "gem", "Keep the best bit"),
                    Item(Act::Repeat, "repeat", "Repeat"),
                    Item(Act::Translation, "lyrics", "Translate lyrics"),
                    Item(Act::SongDetails, "info", "About this song"),
                    Item(Act::ToggleYtVideo, "play", "YouTube video"),
                    Item(Act::ToggleHqCovers, "sparkles", "High quality covers"),
                    Item(Act::SleepTimer, "clock", "Sleep timer"),
                    Item(Act::Output, "volume", "Device output"),
                    Item(Act::Together, "artist", "Listen together"),
                    Item(Act::Dj, "dj", "Hummoth DJ"),
                ];
                if shell.steer.is_none() {
                    defaults.insert(3, Item(Act::Speed, "speed", "Playback speed"));
                }
                let extra = defaults.into_iter().filter(|item| !themed.iter().any(|theme| theme.0 == item.0)).collect();
                if !themed.is_empty() {
                    groups.push(themed);
                }
                groups.push(extra);
            }
            groups.push(vec![Item(Act::Edit, "edit", "Edit song"), Item(Act::ImportLyrics, "lyrics", "Import lyrics")]);
            // a song out of a phone or this computer is never suggested to begin with
            if song.source.is_none() && !song.artists.is_empty() {
                groups.push(vec![Item(Act::HideSong, "block", "Don't recommend this song"), Item(Act::BlockArtist, "block", "Block this artist")]);
            }
            let mut take_out = Vec::new();
            if playlist.is_some() {
                take_out.push(Item(Act::RemoveFromPlaylist, "close", "Remove from this playlist"));
            }
            // the playing song can't leave the queue from under itself
            if queued.is_some_and(|i| i != shell.index) {
                take_out.push(Item(Act::RemoveFromQueue, "close", "Remove from queue"));
            }
            if !take_out.is_empty() {
                groups.push(take_out);
            }
            let download = match song.source.as_deref() {
                Some(s) if s.starts_with("link:") => "Copy to this device",
                _ => "Download",
            };
            groups.insert(0, vec![Item(Act::Download, "download", download)]);
            (Vec::new(), groups)
        }
        Target::Album(album) => {
            let mut more = vec![Item(Act::Share, "share", "Share")];
            if album.artists.iter().any(|a| a.id.is_some()) {
                more.push(Item(Act::ViewArtist, "artist", "View artist"));
            }
            (play, vec![lists.to_vec(), more])
        }
        Target::Playlist(_) => (play, vec![lists.to_vec(), vec![Item(Act::StartRadio, "radio", "Start radio"), Item(Act::Share, "share", "Share")]]),
        Target::Own { id, editable, .. } => {
            let mut groups = vec![lists.to_vec()];
            if *editable {
                let pinned = shell.library.snapshot().is_some_and(|s| s.playlists.iter().any(|p| p.id == *id && p.is_pinned));
                groups.push(vec![Item(Act::Edit, "edit", "Edit"), Item(Act::Pin, "pin", if pinned { "Unpin" } else { "Pin" }), Item(Act::Delete, "trash", "Delete")]);
            } else if let Some(shown) = shell.library.snapshot().and_then(|s| s.device_playlists.iter().find(|p| p.id == *id).map(|p| p.in_my_playlists)) {
                // a device's playlist can't be changed here, but it can sit among your own
                groups.push(vec![if shown {
                    Item(Act::InMyPlaylists, "close", "Hide from my playlists")
                } else {
                    Item(Act::InMyPlaylists, "playlistAdd", "Show in my playlists")
                }]);
            }
            (play, groups)
        }
        Target::Artist { .. } => (vec![Item(Act::Shuffle, "shuffle", "Shuffle"), Item(Act::StartRadio, "radio", "Start radio"), Item(Act::Dj, "dj", "Mix with the DJ")], vec![vec![Item(Act::Share, "share", "Share")]]),
    }
}

fn act_id(act: Act) -> Id {
    id_at("sheet-act", act as usize)
}

// what the sheet's clicks do, most put it away
pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("fp-more")) {
        match shell.current.clone().filter(|_| !(shell.sheet.open && shell.sheet.anchor == id("fp-more"))) {
            Some(song) => open(shell, Target::Song { song, playlist: None, queued: None }, id("fp-more"), None),
            None => shell.sheet.open = false,
        }
        return;
    }
    if ui.clicked(id("fp-song-info")) {
        match shell.current.clone().filter(|_| !(shell.sheet.open && shell.sheet.anchor == id("fp-song-info"))) {
            Some(song) => open_song_details(shell, song, id("fp-song-info")),
            None => shell.sheet.open = false,
        }
        return;
    }
    if ui.clicked(id("fp-sleep-badge")) {
        if shell.sheet.open && shell.sheet.anchor == id("fp-sleep-badge") {
            shell.sheet.open = false;
        } else {
            open_sleep_timer(shell, id("fp-sleep-badge"));
        }
        return;
    }
    if !shell.sheet.open {
        return;
    }
    if ui.clicked(id("sheet-scrim")) {
        shell.sheet.open = false;
        return;
    }
    let Some(target) = shell.sheet.target.clone() else { return };
    match shell.sheet.page {
        Page::Actions => action_clicks(shell, ui, target),
        Page::Playlists => playlist_clicks(shell, ui, target),
        Page::Delete => delete_clicks(shell, ui, target),
        page @ (Page::SongDetails | Page::AboutSource | Page::StreamInfo) => {
            if let Target::Song { song, .. } = target {
                super::song_details::clicks(shell, ui, page, &song);
            }
        }
        Page::SleepTimer => super::sleep_timer::clicks(shell, ui),
        Page::Output => super::play_on::clicks(shell, ui),
        Page::Repeat | Page::Speed | Page::Translation => playback_option_clicks(shell, ui),
        Page::Picture => super::share::clicks(shell, ui),
        Page::MixIn => mix_in_clicks(shell, ui),
    }
}

fn action_clicks(shell: &mut Shell, ui: &Ui, target: Target) {
    if ui.clicked(id("sheet-more")) {
        shell.sheet.more = true;
        return;
    }
    let (cards, groups) = layout(shell, &target);
    let big = if let Target::Song { song, .. } = &target { tiles(shell, song).to_vec() } else { Vec::new() };
    let Some(act) = big.iter().chain(&cards).chain(groups.iter().flatten()).map(|i| i.0).find(|a| ui.clicked(act_id(*a))) else { return };
    // these open a sub view in the same anchored panel instead of creating a new sheet
    let next_page = match act {
        Act::AddToPlaylist => Some(Page::Playlists),
        Act::Delete => Some(Page::Delete),
        Act::SongDetails => Some(Page::SongDetails),
        Act::StreamInfo => Some(Page::StreamInfo),
        Act::SleepTimer => Some(Page::SleepTimer),
        Act::Output => Some(Page::Output),
        Act::Repeat => Some(Page::Repeat),
        Act::Speed => Some(Page::Speed),
        Act::Translation => Some(Page::Translation),
        Act::SharePicture => Some(Page::Picture),
        _ => None,
    };
    if let Some(page) = next_page {
        if page == Page::Picture {
            shell.picture_line = shell.sung_words();
        }
        if matches!(page, Page::SongDetails | Page::StreamInfo) {
            if let Target::Song { song, .. } = &target {
                shell.song_about.prepare(song);
                shell.backend.song_about(song.clone());
            }
        }
        shell.sheet.return_to_actions = true;
        shell.sheet.page = page;
        return;
    }
    // these keep the sheet open while flipping a player toggle in place
    if matches!(act, Act::ToggleYtVideo | Act::ToggleHqCovers) {
        match act {
            Act::ToggleYtVideo => {
                let was = pref_bool(&shell.settings, &["nowPlaying", "ytVideoBackground"], false);
                set_pref(&mut shell.settings, &["nowPlaying", "ytVideoBackground"], json!(!was));
                shell.backend.update_settings(shell.settings.clone());
                if yt_video_enabled(&shell.settings) {
                    if let Some(song) = shell.current.clone() {
                        shell.backend.video_stream(song, canvas_high_quality(&shell.settings));
                    }
                    shell.toast("YouTube video enabled.".into());
                } else {
                    shell.toast("YouTube video turned off.".into());
                }
            }
            Act::ToggleHqCovers => {
                let was = pref_bool(&shell.settings, &["nowPlaying", "canvasBestQuality"], true);
                set_pref(&mut shell.settings, &["nowPlaying", "canvasBestQuality"], json!(!was));
                shell.backend.update_settings(shell.settings.clone());
                let hq = canvas_high_quality(&shell.settings);
                if let Some(song) = shell.current.clone() {
                    if animated_covers_enabled(&shell.settings) {
                        shell.backend.canvas(song.clone(), hq);
                    }
                    if yt_video_enabled(&shell.settings) {
                        shell.backend.video_stream(song, hq);
                    }
                }
            }
            _ => {}
        }
        return;
    }
    shell.sheet.open = false;
    match (act, &target) {
        (Act::Strings, _) => shell.open_settings(Some("audiolab"), Some("strings")),
        (Act::Equalizer, _) => shell.open_settings(Some("audiolab"), Some("eq")),
        (Act::ThemeSettings, _) => {
            let page = shell.theme.player_menu().find_map(|entry| entry["page"].as_str()).map(str::to_owned);
            if let Some(page) = page {
                shell.open_settings(Some("modules"), Some(&page));
            }
        }
        (Act::Rewind, _) => shell.seek((shell.position() - 10.0).max(0.0)),
        (Act::Forward, _) => shell.seek((shell.position() + 10.0).min(shell.duration())),
        (Act::RelatedSearch, Target::Song { song, .. }) => {
            if let Some(query) = shell.theme.related_search() {
                let query = query.replace("{title}", &song.title).replace("{artist}", &song.artist_names());
                shell.full_open = false;
                shell.close_route();
                shell.close_artist();
                shell.snapshot_search(&query);
            }
        }
        (Act::ImportLyrics, Target::Song { song, .. }) => shell.backend.import_lyrics(song.clone()),
        (Act::Download, Target::Song { song, .. }) => match song.source.as_deref() {
            Some(s) if s.starts_with("link:") => {
                shell.backend.save_from_device(song.clone());
                shell.toast("Copying from the phone...".into());
            }
            Some("local") | Some(crate::downloads::SOURCE) => shell.toast("This song is already on this device.".into()),
            _ if crate::downloads::supported(song) => {
                shell.backend.download_song(song.clone(), high_quality_stream(&shell.settings));
                shell.show_downloads();
            }
            _ => shell.toast("This source doesn't support offline downloads.".into()),
        },
        (Act::PlayNext, Target::Song { song, .. }) => {
            let again = shell.current.as_ref().is_some_and(|c| c.id == song.id);
            shell.play_next(song.clone());
            shell.toast_with(if again { "It'll play again right after this." } else { "It'll play next." }.into(), "Undo", ToastAct::TakeOut(vec![song.id.clone()]));
        }
        (Act::AddToQueue, Target::Song { song, .. }) => {
            shell.add_to_queue(song.clone());
            shell.toast_with("Added to the end of the queue.".into(), "Undo", ToastAct::TakeOut(vec![song.id.clone()]));
        }
        (Act::StartRadio, Target::Song { song, .. }) => {
            // the playing song keeps going with its radio behind it, and any other song starts its own
            if shell.current.as_ref().is_some_and(|c| c.id == song.id) {
                shell.start_radio();
            } else {
                shell.pick(song.clone());
            }
            shell.toast("Starting a radio from this song.".into());
        }
        (Act::KeepBit, _) => shell.open_bit(),
        (Act::PlayAlong | Act::Sing, Target::Song { song, .. }) => {
            if shell.current.as_ref().is_none_or(|c| c.id != song.id) {
                shell.stop_dj();
                shell.pick(song.clone());
            }
            super::along::open(shell, if act == Act::Sing { super::along::Mode::Sing } else { super::along::Mode::Play });
        }
        (Act::StartDj, Target::Song { song, .. }) => {
            if shell.current.as_ref().is_some_and(|c| c.id == song.id) {
                shell.dj_this_queue();
            } else if shell.dj.on() {
                shell.play_next(song.clone());
                shell.toast_with(format!("{} is mixed in next.", song.title), "Undo", ToastAct::TakeOut(vec![song.id.clone()]));
            } else {
                shell.dj_with(vec![song.clone()]);
            }
        }
        (Act::Together, _) => shell.show_together(),
        (Act::Dj, Target::Song { .. }) => shell.show_dj(),
        (Act::Dj, _) => with_songs(shell, &target, Then::Dj),
        (Act::Share, _) => share(shell, &target),
        (Act::ViewAlbum, Target::Song { song, .. }) => match song.album.clone() {
            Some(album) => {
                shell.full_open = false;
                shell.open(Opened { id: CollectionId::Album(album.id), title: album.name, cover: Some(song.thumbnail.clone()) }, ui.clicked_rect());
            }
            None => shell.toast("This song isn't part of an album.".into()),
        },
        (Act::ViewArtist, _) => {
            let artists = match &target {
                Target::Song { song, .. } => song.artists.clone(),
                Target::Album(album) => album.artists.clone(),
                _ => Vec::new(),
            };
            match artists.into_iter().find(|a| a.id.is_some()) {
                Some(a) => {
                    shell.full_open = false;
                    shell.open_artist(a.id.unwrap_or_default(), a.name, ui.clicked_rect());
                }
                None => shell.toast("This artist doesn't have a page on YouTube Music.".into()),
            }
        }
        (Act::RemoveFromPlaylist, Target::Song { song, playlist: Some(playlist_id), .. }) => {
            shell.backend.playlist(PlaylistEdit::Remove { song_id: song.id.clone(), playlist_id: playlist_id.clone() });
        }
        (Act::RemoveFromQueue, Target::Song { song, queued: Some(at), .. }) => {
            // the queue may have moved on since the sheet opened, so the song is found again by id
            let still_there = shell.queue.get(*at).is_some_and(|s| s.id == song.id);
            let spot = if still_there { Some(*at) } else { shell.queue.iter().enumerate().skip(shell.index + 1).find(|(_, s)| s.id == song.id).map(|(i, _)| i) };
            if let Some(spot) = spot {
                shell.remove_from_queue(spot);
                shell.toast_with("Taken out of the queue.".into(), "Undo", ToastAct::PutBack(Box::new(song.clone()), spot));
            }
        }
        (Act::Pin, Target::Own { id, .. }) => shell.backend.playlist(PlaylistEdit::TogglePin(id.clone())),
        (Act::InMyPlaylists, Target::Own { id, .. }) => shell.backend.playlist(PlaylistEdit::ToggleInMine(id.clone())),
        (Act::Edit, Target::Song { song, .. }) => super::marks::open_edit(shell, song),
        (Act::HideSong, Target::Song { song, .. }) => shell.hide_song(song, false),
        (Act::BlockArtist, Target::Song { song, .. }) => shell.hide_song(song, true),
        (Act::Edit, Target::Own { id, .. }) => super::playlist_form::open_edit(shell, id),
        (Act::Play, _) => with_songs(shell, &target, Then::Play),
        (Act::Shuffle, _) => with_songs(shell, &target, Then::Shuffle),
        (Act::PlayNext, _) => with_songs(shell, &target, Then::PlayNext),
        (Act::AddToQueue, _) => with_songs(shell, &target, Then::AddToQueue),
        (Act::StartRadio, _) => with_songs(shell, &target, Then::Radio),
        _ => {}
    }
}

// the picker's clicks, back, a new playlist made with these songs, or one of yours
fn playlist_clicks(shell: &mut Shell, ui: &Ui, target: Target) {
    if ui.clicked(id("sheet-back")) {
        shell.sheet.page = Page::Actions;
        return;
    }
    if ui.clicked(id("sheet-create")) {
        shell.sheet.open = false;
        with_songs(shell, &target, Then::NewPlaylist);
        return;
    }
    let lists = writable_playlists(shell, &target);
    if let Some((pid, pname)) = lists.into_iter().enumerate().find(|(i, _)| ui.clicked(id_at("sheet-list", *i))).map(|(_, l)| l) {
        shell.sheet.open = false;
        with_songs(shell, &target, Then::AddTo(pid, pname));
    }
}

fn delete_clicks(shell: &mut Shell, ui: &Ui, target: Target) {
    if ui.clicked(id("sheet-back")) || ui.clicked(id("sheet-cancel")) {
        shell.sheet.page = Page::Actions;
        return;
    }
    if let (true, Target::Own { id: playlist_id, .. }) = (ui.clicked(id("sheet-confirm")), &target) {
        shell.sheet.open = false;
        shell.backend.playlist(PlaylistEdit::Delete(playlist_id.clone()));
    }
}

// the playlists made on this computer, leaving out the one the sheet is about (the ones mirrored from a phone can't take new songs here)
fn writable_playlists(shell: &Shell, target: &Target) -> Vec<(String, String)> {
    let skip = match target {
        Target::Own { id, .. } => Some(id.as_str()),
        _ => None,
    };
    let Some(snap) = shell.library.snapshot() else { return Vec::new() };
    snap.playlists.iter().filter(|p| p.device_id.is_none() && Some(p.id.as_str()) != skip).map(|p| (p.id.clone(), p.name.clone())).collect()
}

fn share(shell: &mut Shell, target: &Target) {
    let link = match target {
        Target::Song { song, .. } => format!("https://music.youtube.com/watch?v={}", song.id),
        Target::Album(album) => match &album.playlist_id {
            Some(list) => format!("https://music.youtube.com/playlist?list={list}"),
            None => format!("https://music.youtube.com/browse/{}", album.browse_id),
        },
        Target::Playlist(p) => format!("https://music.youtube.com/playlist?list={}", p.id.strip_prefix("VL").unwrap_or(&p.id)),
        Target::Artist { id, .. } => format!("https://music.youtube.com/channel/{id}"),
        Target::Own { .. } => return shell.toast("Playlists made here don't have a link to share yet.".into()),
    };
    let copied = crate::system::copy_text(link);
    shell.toast(if copied { "Link copied." } else { "Couldn't copy the link. Try again in a moment." }.into());
}

// the dj mixes a playlist once its songs have loaded
pub(super) fn dj_with(shell: &mut Shell, list: CollectionId) {
    shell.backend.collection(list.clone());
    shell.sheet.pending = Some((Waiting::Collection(list), Then::Dj));
}

// the same songs fetched and studied for another day
pub(super) fn ready_with(shell: &mut Shell, list: CollectionId) {
    shell.backend.collection(list.clone());
    shell.sheet.pending = Some((Waiting::Collection(list), Then::Ready));
}

// does then with the target's songs, straight away for a song or a collection that's already open, otherwise once they've loaded
fn with_songs(shell: &mut Shell, target: &Target, then: Then) {
    let waiting = match target {
        Target::Song { song, .. } => return finish(shell, vec![song.clone()], then),
        Target::Album(album) => Waiting::Collection(CollectionId::Album(album.browse_id.clone())),
        Target::Playlist(p) => Waiting::Collection(CollectionId::Playlist(p.id.clone())),
        Target::Own { id, .. } => Waiting::Collection(CollectionId::Playlist(id.clone())),
        Target::Artist { id, .. } => Waiting::Artist(id.clone()),
    };
    if let Waiting::Collection(cid) = &waiting {
        let open = shell.route.as_ref().filter(|r| r.opened.id == *cid).and_then(|r| r.loaded.as_ref()).and_then(|l| l.as_ref().ok());
        if let Some(songs) = open.map(|c| c.songs.clone()) {
            return finish(shell, songs, then);
        }
    }
    match &waiting {
        Waiting::Collection(cid) => shell.backend.collection(cid.clone()),
        Waiting::Artist(artist_id) => shell.backend.artist(artist_id),
    }
    shell.sheet.pending = Some((waiting, then));
}

// an album's or playlist's songs came in, and a sheet may be waiting on them
pub(super) fn collection_arrived(shell: &mut Shell, cid: &CollectionId, songs: Option<Vec<SongItem>>) {
    arrived(shell, &Waiting::Collection(cid.clone()), songs);
}

pub(super) fn artist_arrived(shell: &mut Shell, artist_id: &str, songs: Option<Vec<SongItem>>) {
    arrived(shell, &Waiting::Artist(artist_id.to_string()), songs);
}

fn arrived(shell: &mut Shell, what: &Waiting, songs: Option<Vec<SongItem>>) {
    if shell.sheet.pending.as_ref().is_none_or(|(w, _)| w != what) {
        return;
    }
    let Some((_, then)) = shell.sheet.pending.take() else { return };
    match songs {
        Some(songs) => finish(shell, songs, then),
        None => shell.toast("Couldn't load the songs. Check your connection and try again.".into()),
    }
}

fn finish(shell: &mut Shell, songs: Vec<SongItem>, then: Then) {
    let Some(first) = songs.first().cloned() else {
        return shell.toast("nothing here".into());
    };
    let count = songs.len();
    match then {
        Then::Play => shell.play_list(songs, 0),
        Then::Dj => shell.dj_with(songs),
        Then::Ready => shell.get_ready(songs),
        Then::Shuffle => {
            shell.play_list(songs, 0);
            shell.set_shuffle(true);
        }
        Then::PlayNext => {
            // each one goes straight after the playing song, so going backwards keeps them in order
            let ids = songs.iter().map(|s| s.id.clone()).collect();
            for song in songs.into_iter().rev() {
                shell.play_next(song);
            }
            shell.toast_with(if count == 1 { "It'll play next.".into() } else { format!("{count} songs will play next.") }, "Undo", ToastAct::TakeOut(ids));
        }
        Then::AddToQueue => {
            let ids = songs.iter().map(|s| s.id.clone()).collect();
            for song in songs {
                shell.add_to_queue(song);
            }
            shell.toast_with(if count == 1 { "Added to the end of the queue.".into() } else { format!("Added {count} songs to the queue.") }, "Undo", ToastAct::TakeOut(ids));
        }
        Then::Radio => {
            shell.pick(first);
            shell.toast("Starting a radio.".into());
        }
        Then::AddTo(playlist_id, name) => shell.backend.playlist(PlaylistEdit::AddAll { songs, playlist_id, name }),
        Then::NewPlaylist => super::playlist_form::open_new(shell, songs),
    }
}

// where a sheet goes: across the foot of a phone, up top while the keyboard covers the lower half, and the middle of a computer's window
pub(super) fn centred(shell: &Shell, ui: &Ui, w: f32, h: f32, width: f32, height: f32) -> Rect {
    seat(shell.phone, ui.has_focus(), shell.insets, (w, h), width, height)
}

fn seat(phone: bool, typing: bool, safe: super::Insets, (w, h): (f32, f32), width: f32, height: f32) -> Rect {
    if phone {
        let height = (height + safe.bottom).min(h - safe.top - 24.0);
        return Rect::new(0.0, if typing { safe.top + 16.0 } else { h - height }, w, height);
    }
    let (width, height) = (width.min(w - 24.0), height.min(h - 32.0));
    Rect::new((w - width) * 0.5, (h - height) * 0.5, width, height)
}

// how tall a sheet has to be, going by how much was in it last frame, and it glides there when its page changes
pub(super) fn fit(ui: &mut Ui, inside: Id, open: f32, guess: f32) -> f32 {
    let tall = ui.rect(inside).map_or(guess, |r| r.h);
    ui.anim(crate::ui::sub(inside, 1), tall, if open < 0.5 { 0.0 } else { 0.26 }, crate::ui::Curve::Ios)
}

// whether any sheet lies over the page, so a finger on it doesn't move what's behind
pub(super) fn any_open(shell: &Shell) -> bool {
    shell.sheet.open || shell.playlist_form.is_open() || shell.song_form.is_open() || shell.import_sheet.is_open() || shell.together.is_open() || shell.lyrics_menu.is_some() || shell.bits_ui.is_open()
}

// how far down a finger has to pull an open sheet to put it away
const PULL_SHUT: f32 = 90.0;

// on a phone an open sheet comes down with the finger once it's at its top, and goes away when it's let go far enough down
pub(super) fn follow_pull(shell: &mut Shell, ui: &mut Ui) {
    let open: [(bool, &str, &[&str]); 8] = [
        (shell.sheet.open, "sheet-scroll", &["sheet-lists"]),
        (shell.playlist_form.is_open(), "pf-scroll", &[]),
        (shell.song_form.is_open(), "sf-scroll", &[]),
        (shell.import_sheet.is_open(), "im-scroll", &["im-account-list", "im-found", "im-missing", "im-choices"]),
        (shell.together.is_open(), "tg-body", &[]),
        (shell.lyrics_menu.is_some(), "lm-scroll", &["lm-list"]),
        (shell.bits_ui.is_open(), "", &[]),
        (super::dj_page::how_open(ui), "dj-how-body", &[]),
    ];
    let on_top = open.iter().position(|(on, ..)| *on).filter(|_| shell.phone);
    let (dy, dt) = (ui.input.raw_scroll_y(), ui.dt());
    let Some(at) = on_top else {
        // it keeps going down from where it was let go, then the next one starts fresh
        shell.sheet_pull = if shell.sheet_pull < 0.5 { 0.0 } else { shell.sheet_pull * (-dt * 5.0).exp() };
        return;
    };
    if !ui.input.touching {
        // a finger that scrolls back up to the top only does that, the next one can pull
        shell.sheet_rests = std::iter::once(&open[at].1).chain(open[at].2).all(|view| ui.scroll_offset(id(view)) < 1.0);
    }
    if ui.input.touching {
        if shell.sheet_rests {
            shell.sheet_pull = (shell.sheet_pull - dy).max(0.0);
        }
    } else if shell.sheet_pull > PULL_SHUT {
        match at {
            0 => shell.sheet.close(),
            1 => shell.playlist_form.close(),
            2 => shell.song_form.close(),
            3 => shell.import_sheet.close(),
            4 => shell.together.close(),
            5 => shell.lyrics_menu = None,
            6 => shell.bits_ui.close(),
            _ => super::dj_page::shut_how(ui),
        }
        ui.blur();
    } else if shell.sheet_pull > 0.0 {
        shell.sheet_pull *= (-dt * 16.0).exp();
        if shell.sheet_pull < 0.5 {
            shell.sheet_pull = 0.0;
        }
    }
    if shell.sheet_pull > 0.0 {
        ui.keep_moving();
    }
}

// a menu at the pointer that asked for it, turned up or to the left where there's no room
fn at_pointer((x, y): (f32, f32), w: f32, h: f32, width: f32, height: f32) -> Rect {
    let height = height.min(h - 32.0);
    let y = if y + height <= h - 16.0 { y } else { (y - height).max(16.0) };
    let x = if x + width <= w - 16.0 { x } else { x - width };
    Rect::new(x.clamp(16.0, (w - width - 16.0).max(16.0)), y, width, height)
}

// the sheet itself, coming up from a phone's foot or settling into place on a computer
pub(super) fn panel<'a>(shell: &Shell, me: Id, open: f32, rect: Rect, pad: f32) -> El<'a> {
    let radius = if shell.phone { 30.0 } else { 26.0 };
    // it runs on below a phone's screen, so its lower corners never show
    let beyond = if shell.phone { -500.0 } else { 0.0 };
    let back = div().absolute(Some(0.0), Some(0.0), Some(beyond), Some(0.0)).radius(radius).bg(PANEL).shadow(16.0, 60.0, Color::BLACK.with_alpha(0.5));
    let foot = if shell.phone { shell.insets.bottom.max(pad) } else { pad };
    let sheet = col().id(me).w_full().h_full().pad(pad, pad, foot, pad).gap(GAP).child(back);
    if shell.phone {
        let grip = row().absolute(Some(9.0), Some(0.0), None, Some(0.0)).h(4.0).justify_center().child(div().size(38.0, 4.0).radius(2.0).bg(TEXT.with_alpha(0.24)));
        sheet.child(grip).offset(0.0, (rect.h + 30.0) * (1.0 - open) + shell.sheet_pull)
    } else {
        sheet.opacity(open).scale(0.97 + 0.03 * open).offset(0.0, 14.0 * (1.0 - open))
    }
}

// the page goes dark behind it, and a click anywhere outside puts the sheet away
pub(super) fn scrim(ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, me: Id, open: f32, w: f32, h: f32) {
    let full = Rect::new(0.0, 0.0, w, h);
    scene.fill(full, 0.0, Color::BLACK.with_alpha(0.66 * open));
    ui.render(scene, text_system, div().id(me).w_full().h_full(), full);
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, scale: f32) {
    let showing = shell.sheet.open;
    let open = ui.flag(id("sheet"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    let Some(target) = shell.sheet.target.clone() else { return };
    let page = shell.sheet.page;
    let show_back = shell.sheet.return_to_actions;
    let anchor = shell.sheet.anchor;
    let at = shell.sheet.at;
    scrim(ui, scene, text_system, id("sheet-scrim"), open, w, h);
    let menu = at.filter(|_| !shell.phone && matches!(page, Page::Actions | Page::Playlists));
    let (body, ph) = match page {
        Page::Actions => actions(shell, ui, &target, scale),
        Page::Playlists => playlists(shell, ui, &target),
        Page::Delete => confirm_delete(ui, &target),
        Page::SongDetails | Page::AboutSource | Page::StreamInfo => match &target {
            Target::Song { song, .. } => super::song_details::build(shell, ui, page, song, scale),
            _ => (Vec::new(), 120.0),
        },
        Page::SleepTimer => super::sleep_timer::build(shell, ui, show_back),
        Page::Output => super::play_on::build(shell, ui, show_back),
        Page::Repeat | Page::Speed | Page::Translation => playback_options(shell, ui, page),
        Page::Picture => super::share::build(shell, ui),
        Page::MixIn => mix_in(shell, ui, scale),
    };
    let draggable = shell.theme.active() && anchor == id("fp-more");
    let handle = id("theme-sheet-handle");
    let handle_height = if draggable { 18.0 } else { 0.0 };
    let ph = fit(ui, id("sheet-body"), open, ph - PAD * 2.0) + PAD * 2.0;
    let mut rect = match menu {
        Some(at) => at_pointer(at, w, h, MENU_W, ph + handle_height),
        None => centred(shell, ui, w, h, WIDTH, ph + handle_height),
    };
    if draggable {
        let delta = ui.gesture_origin(handle).zip(ui.input.pointer)
            .map_or(0.0, |((_, from), (_, to))| (to - from).max(0.0));
        if ui.dragging(handle) { rect.y += delta.min(h * 0.6); }
        if ui.released_from(handle) && delta >= 44.0 { shell.sheet.close(); }
    }
    let gap = if page == Page::Actions { 0.0 } else { GAP };
    let inner = col().scroll_y(id("sheet-scroll")).no_scrollbar().w_full().grow(1.0).min_h(0.0).child(col().id(id("sheet-body")).w_full().no_shrink().gap(gap).children(body));
    let sheet = panel(shell, id("sheet-panel"), open, rect, PAD)
        .child_if(draggable, || row().id(handle).w_full().h(handle_height).no_shrink().center()
            .child(div().size(32.0, 4.0).radius(2.0).bg(Color::WHITE.with_alpha(0.30))))
        .child(inner);
    ui.render(scene, text_system, sheet, rect);
}

fn actions<'a>(shell: &mut Shell, ui: &mut Ui, target: &Target, scale: f32) -> (Vec<El<'a>>, f32) {
    let (first, groups) = layout(shell, target);
    let mut body = Vec::new();
    let mut ph = PAD * 2.0;
    let mut rows: Vec<Item> = first.into_iter().chain(groups.into_iter().flatten()).collect();
    let mut hidden = false;
    if let Target::Song { song, .. } = target {
        body.push(about_song(shell, ui, song, scale));
        let mut big = row().w_full().gap(8.0).no_shrink().margin(0.0, 0.0, 8.0, 0.0);
        for (i, Item(act, glyph, name)) in tiles(shell, song).into_iter().enumerate() {
            big = big.child(tile(ui, act_id(act), glyph, name, i == 0));
        }
        body.push(big);
        ph += 66.0 + TILE_H + 8.0;
        let always = first_rows(shell);
        rows.sort_by_key(|item| always.iter().position(|a| *a == item.0).unwrap_or(always.len()));
        if !shell.sheet.more {
            let all = rows.len();
            rows.retain(|item| always.contains(&item.0));
            hidden = rows.len() < all;
        }
    }
    ph += ROW_H * (rows.len() + usize::from(hidden)) as f32;
    let last = rows.len().saturating_sub(1);
    body.extend(rows.into_iter().enumerate().map(|(i, item)| menu_row(shell, ui, item, i < last || hidden)));
    if hidden {
        body.push(plain_row(ui, id("sheet-more"), "more", crate::i18n::tr_str("More").into(), Some(icon("chevron", 18.0, TEXT_SECONDARY)), false));
    }
    (body, ph)
}

// the song a menu is about, with its heart
fn about_song<'a>(shell: &mut Shell, ui: &mut Ui, song: &SongItem, scale: f32) -> El<'a> {
    let url = shell.backend.downloads.song_cover(song);
    let art = match shell.covers(scale).get(&url, 52.0, 52.0) {
        Some(picture) => crate::ui::image(picture).size(52.0, 52.0).radius(crate::theme::cover_corner(8.0)),
        None => div().size(52.0, 52.0).no_shrink().radius(crate::theme::cover_corner(8.0)).bg(TILE),
    };
    let words = col().grow(1.0).min_w(0.0).child(crate::ui::text_raw(song.title.clone(), bold(16.0, TEXT).lines(1))).child(crate::ui::text_raw(song.artist_names(), font(14.5, TEXT_SECONDARY).lines(1)));
    let love = id("sheet-love");
    if ui.clicked(love) {
        shell.love(song.clone());
    }
    let heart = icon_button(ui, love, if shell.liked_ids.contains(&song.id) { "heartFilled" } else { "heart" }, (23.0, 23.0), 44.0, 1.0);
    row().h(64.0).gap(15.0).no_shrink().margin(-4.0, 0.0, 6.0, 0.0).child(art).child(words).child(heart)
}

fn tile<'a>(ui: &mut Ui, me: Id, glyph: &'static str, name: &'static str, main: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.94);
    let (fill, ink) = if main { (ACCENT, ACCENT_INK) } else { (LIFT.with_alpha(LIFT.a + 0.06 * lit), TEXT) };
    col().id(me).grow(1.0).w(0.0).h(TILE_H).radius(20.0).gap(8.0).px(4.0).align_center().justify_center().bg(fill).scale(press).child(icon(glyph, 23.0, ink)).child(text(name, bold(13.5, ink).lines(2).align(Align::Center)))
}

// a song picked in the middle of a set: on the beat, the whole list with it, or right now
fn mix_in<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32) -> (Vec<El<'a>>, f32) {
    let Some((songs, at)) = shell.sheet.picked.clone() else { return (Vec::new(), 200.0) };
    let mut body = vec![
        about_song(shell, ui, &songs[at], scale),
        text("The DJ is playing", title(22.0, TEXT)),
        text("It can bring this song in on the beat.", font(16.0, TEXT_SECONDARY)).margin(0.0, 0.0, 12.0, 0.0),
        crate::widgets::go(ui, id("mix-in-next"), "Mix it in next", true).w_full(),
    ];
    if songs.len() > 1 {
        body.push(crate::widgets::go(ui, id("mix-in-list"), "Mix the whole list", false).w_full());
    }
    body.push(crate::widgets::go(ui, id("mix-in-now"), "Play it now and stop the DJ", false).w_full());
    (body, PAD * 2.0 + 280.0)
}

fn mix_in_clicks(shell: &mut Shell, ui: &Ui) {
    let (next, list, now) = (ui.clicked(id("mix-in-next")), ui.clicked(id("mix-in-list")), ui.clicked(id("mix-in-now")));
    if !(next || list || now) {
        return;
    }
    shell.sheet.open = false;
    let Some((songs, at)) = shell.sheet.picked.take() else { return };
    if next {
        let song = songs[at].clone();
        let said = format!("{} is mixed in next.", song.title);
        let undo = ToastAct::TakeOut(vec![song.id.clone()]);
        shell.play_next(song);
        shell.toast_with(said, "Undo", undo);
    } else if list {
        shell.dj_with(songs[at..].iter().chain(&songs[..at]).cloned().collect());
    } else {
        shell.stop_dj();
        shell.play_list(songs, at);
    }
}

const RATES: [(f32, &str); 7] = [
    (0.5, "0.5×"), (0.75, "0.75×"), (1.0, "1×"), (1.25, "1.25×"),
    (1.5, "1.5×"), (1.75, "1.75×"), (2.0, "2×"),
];
const LANGUAGES: [(&str, &str); 6] = [
    ("es", "Español"), ("en", "English"), ("pt", "Português"),
    ("fr", "Français"), ("ja", "日本語"), ("ko", "한국어"),
];
const REPEAT_CHOICES: [u8; 3] = [super::playback::REPEAT_OFF, super::playback::REPEAT_ALL, super::playback::REPEAT_ONE];

pub(super) fn open_translation(shell: &mut Shell, anchor: Id) {
    let Some(song) = shell.current.clone() else { return };
    open(shell, Target::Song { song, playlist: None, queued: None }, anchor, None);
    shell.sheet.page = Page::Translation;
    shell.sheet.return_to_actions = false;
}

fn playback_option_clicks(shell: &mut Shell, ui: &Ui) {
    match shell.sheet.page {
        Page::Repeat => {
            if let Some(mode) = REPEAT_CHOICES.iter().enumerate().find_map(|(i, mode)| ui.clicked(id_at("repeat-menu-choice", i)).then_some(*mode)) {
                shell.set_repeat(mode);
            }
        }
        Page::Speed if shell.steer.is_none() => {
            if let Some(rate) = RATES.iter().enumerate().find_map(|(i, (rate, _))| ui.clicked(id_at("speed-menu-choice", i)).then_some(*rate)) {
                set_speed(shell, rate);
            }
        }
        Page::Translation => {
            if ui.clicked(id("translation-original")) {
                shell.translated_lyrics = None;
            } else if let Some(language) = LANGUAGES.iter().enumerate().find_map(|(i, (language, _))| ui.clicked(id_at("translation-language", i)).then_some(*language)) {
                if let Some(song) = shell.current.clone() {
                    shell.translated_lyrics = Some((language, super::LyricsState::Finding));
                    shell.backend.translate_lyrics(song, language);
                }
            }
        }
        _ => {}
    }
}

fn set_speed(shell: &mut Shell, rate: f32) {
    set_pref(&mut shell.settings, &["playback", "speed"], json!(rate));
    shell.backend.update_settings(shell.settings.clone());
    shell.give_strings(false);
}

fn playback_options<'a>(shell: &mut Shell, ui: &mut Ui, page: Page) -> (Vec<El<'a>>, f32) {
    let mut options = row().wrap().gap(20.0);
    let mut speed = None;
    let (name, note) = match page {
        Page::Repeat => {
            for (i, mode) in REPEAT_CHOICES.into_iter().enumerate() {
                options = options.child(word_button(ui, id_at("repeat-menu-choice", i), super::playback::repeat_label(mode), shell.repeat == mode));
            }
            ("Repeat", "")
        }
        Page::Speed => {
            let now = shell.player.playback_rate();
            let (pull, moved) = slider(ui, id("speed-pull"), now, 0.5, 2.0, 0.05);
            if let Some(rate) = moved {
                set_speed(shell, rate);
            }
            let said = format!("{}×", (moved.unwrap_or(now) * 100.0).round() / 100.0);
            speed = Some(col().w_full().child(crate::ui::text_raw(said, title(44.0, TEXT))).child(pull));
            for (i, (rate, label)) in RATES.into_iter().enumerate() {
                options = options.child(word_button(ui, id_at("speed-menu-choice", i), label, shell.player.playback_rate() == rate));
            }
            ("Playback speed", "The pitch stays as it is.")
        }
        _ => {
            let translated = shell.translated_lyrics.as_ref();
            options = options.child(word_button(ui, id("translation-original"), "Original", translated.is_none()));
            for (i, (code, label)) in LANGUAGES.into_iter().enumerate() {
                let selected = translated.is_some_and(|(language, _)| *language == code);
                options = options.child(word_button(ui, id_at("translation-language", i), label, selected));
            }
            let loading = translated.is_some_and(|(_, lyrics)| matches!(lyrics, super::LyricsState::Finding));
            ("Translate lyrics", if loading { "Loading translated captions…" } else { "Uses the YouTube captions this song has." })
        }
    };
    let mut body = vec![head(ui, name)];
    body.extend(speed);
    body.push(options);
    if !note.is_empty() {
        body.push(text(note, font(15.0, TEXT_SECONDARY)));
    }
    (body, PAD * 2.0 + HEAD_H + if page == Page::Repeat { 60.0 } else { 150.0 })
}

// the playlist picker, a new one made from these songs up top, then yours
fn playlists<'a>(shell: &mut Shell, ui: &mut Ui, target: &Target) -> (Vec<El<'a>>, f32) {
    let lists = writable_playlists(shell, target);
    let list_h = (lists.len() as f32 * ROW_H).min(ROW_H * 7.0);
    let ph = PAD * 2.0 + HEAD_H + GAP + ROW_H + if lists.is_empty() { 0.0 } else { GAP + list_h };
    let mut body = vec![head(ui, "Add to a playlist"), plain_row(ui, id("sheet-create"), "plus", "New playlist".into(), None, true)];
    if !lists.is_empty() {
        let last = lists.len() - 1;
        let mut list = col().scroll_y(id("sheet-lists")).no_scrollbar().h(list_h);
        for (i, (_, name)) in lists.into_iter().enumerate() {
            list = list.child(plain_row(ui, id_at("sheet-list", i), "playlistAdd", name.into(), None, i < last));
        }
        body.push(list);
    }
    (body, ph)
}

fn confirm_delete<'a>(ui: &mut Ui, target: &Target) -> (Vec<El<'a>>, f32) {
    let ph = PAD * 2.0 + HEAD_H + GAP + NOTE_H + GAP + ROW_H + GAP + ROW_H;
    let name = match target {
        Target::Own { name, .. } => name.clone(),
        _ => String::new(),
    };
    let note = text(crate::i18n::tr(format!("\u{201c}{name}\u{201d} will be gone from this device. Its songs stay in your library.").into()), font(16.0, TEXT_SECONDARY)).w_full().margin(0.0, 0.0, 10.0, 0.0);
    (vec![head(ui, "Delete this playlist?"), note, wide_button(ui, id("sheet-confirm"), "Delete", true, true), wide_button(ui, id("sheet-cancel"), "Keep it", true, false)], ph)
}

// a form's title, for a sheet with nothing to go back to
pub(super) fn plain_head<'a>(name: &'static str) -> El<'a> {
    row().h(HEAD_H).no_shrink().margin(-8.0, 0.0, 0.0, 0.0).child(text(name, title(19.0, TEXT).lines(1)))
}

// a back button and the form's title
pub(super) fn head<'a>(ui: &mut Ui, name: &'static str) -> El<'a> {
    row().h(HEAD_H).gap(6.0).no_shrink().margin(-8.0, 0.0, 0.0, -10.0).child(icon_button(ui, id("sheet-back"), "arrowLeft", (22.0, 22.0), HEAD_H, 1.0)).child(text(name, title(19.0, TEXT).lines(1)))
}

fn wide_button<'a>(ui: &mut Ui, me: Id, label: &'static str, ready: bool, danger: bool) -> El<'a> {
    if !danger {
        return crate::widgets::go(ui, me, label, false).h(ROW_H - 4.0).opacity(if ready { 1.0 } else { 0.4 });
    }
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.97);
    row().id(me).h(ROW_H - 4.0).radius(27.0).center().no_shrink().bg(Color::rgba(1.0, 0.35, 0.35, 0.16 + 0.08 * lit)).scale(press).child(text(label, bold(16.0, DANGER)))
}

// one line of a menu, its glyph in the song's colour and a thin line under all but the last
pub(super) fn plain_row<'a>(ui: &mut Ui, me: Id, glyph: &'static str, name: std::borrow::Cow<'a, str>, right: Option<El<'a>>, lined: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.985);
    row()
        .id(me)
        .w_full()
        .h(ROW_H)
        .gap(16.0)
        .no_shrink()
        .child(div().absolute(Some(3.0), Some(-10.0), Some(3.0), Some(-10.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.06 * lit)))
        .child(row().grow(1.0).min_w(0.0).gap(16.0).scale(press).child(icon(glyph, 22.0, ACCENT)).child(text(name, bold(15.5, TEXT).lines(1)).grow(1.0).min_w(0.0)).child_opt(right))
        .child_if(lined, || div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE))
}

fn menu_row<'a>(shell: &Shell, ui: &mut Ui, Item(act, glyph, name): Item, lined: bool) -> El<'a> {
    let state = match act {
        Act::ToggleYtVideo => Some(if yt_video_enabled(&shell.settings) { "On".into() } else { "Off".into() }),
        Act::ToggleHqCovers => Some(if canvas_high_quality(&shell.settings) { "Best".into() } else { "Light".into() }),
        Act::SleepTimer => shell.sleep_timer.badge(),
        Act::Speed => Some(format!("{}×", shell.player.playback_rate())),
        _ => None,
    };
    let right = state.map(|label| text(crate::i18n::tr(label.into()), font(14.5, TEXT_SECONDARY)));
    plain_row(ui, act_id(act), glyph, crate::i18n::tr_str(name).into(), right, lined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_menu_stays_clear_of_the_notch_and_home_bar() {
        let safe = super::super::Insets { top: 59.0, bottom: 34.0, ..Default::default() };
        let rect = seat(true, false, safe, (393.0, 852.0), WIDTH, 1200.0);
        assert!(rect.y >= 59.0 && rect.bottom() <= 852.0 && rect.w == 393.0, "{rect:?}");
        let rect = seat(false, false, Default::default(), (1160.0, 720.0), WIDTH, 1200.0);
        assert!(rect.y >= 16.0 && rect.bottom() <= 704.0 && rect.w == WIDTH, "{rect:?}");
        let rect = at_pointer((1150.0, 700.0), 1160.0, 720.0, MENU_W, 500.0);
        assert!(rect.x >= 16.0 && rect.right() <= 1144.0 && rect.y >= 16.0 && rect.bottom() <= 704.0, "{rect:?}");
    }
}
