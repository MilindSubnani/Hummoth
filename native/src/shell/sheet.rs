// the sheet every menu shares, the phone's song menu look (YouTubeSongMenu.kt), big cards up top and groups of rows under, rising from the button or pointer that opened it

use super::settings_prefs::{animated_covers_enabled, blur_enabled, canvas_high_quality, high_quality_stream, pref_bool, set_pref, yt_video_enabled};
use super::Shell;
use crate::backend::{CollectionId, PlaylistEdit, LOCAL_LIKED_ID};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::pages::Opened;
use crate::theme::{bold, font, BORDER_GLASS, GLASS_BLUR, GLASS_SATURATION, GLASS_TINT, PANEL as THEME_PANEL, SURFACE, SURFACE_HOVER, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, text, El, Id, Ui};
use crate::widgets::{bounce, hover};
use mochy_core::youtube::models::{AlbumItem, PlaylistItem, SongItem, YTItem};
use serde_json::json;

pub(super) const PANEL: Color = THEME_PANEL;
pub(super) const TILE: Color = SURFACE;
pub(super) const TILE_LIT: Color = SURFACE_HOVER;
const DANGER: Color = Color::hex(0xff8a80);

// fixed sizes, so the panel's height is known before it's laid out and it can sit right on its button
const WIDTH: f32 = 290.0;
const PAD: f32 = 10.0;
const GAP: f32 = 8.0;
const CARD_H: f32 = 74.0;
const ROW_H: f32 = 40.0;
const HEAD_H: f32 = 40.0;
const NOTE_H: f32 = 40.0;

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
    SharePicture,
    ShareLyrics,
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
    StreamInfo,
    Rewind,
    Forward,
    ThemeSettings,
    RelatedSearch,
    Repeat,
    Speed,
    Translation,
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
    AboutSong,
    AboutSource,
    StreamInfo,
    SleepTimer,
    Output,
    Repeat,
    Speed,
    Translation,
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
            Page::AboutSource => self.page = Page::AboutSong,
            Page::AboutSong | Page::StreamInfo => self.page = Page::SongDetails,
            Page::SongDetails | Page::SleepTimer | Page::Output | Page::Repeat | Page::Speed | Page::Translation if self.return_to_actions => self.page = Page::Actions,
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
    s.anchor = anchor;
    s.at = at;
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

// the cards and groups of rows each kind of sheet shows, in the phone's order
fn layout(shell: &Shell, target: &Target) -> ([Item; 2], Vec<Vec<Item>>) {
    let play = [Item(Act::Play, "play", "Play"), Item(Act::Shuffle, "shuffle", "Shuffle")];
    let lists = [Item(Act::PlayNext, "playlistPlay", "Play next"), Item(Act::AddToQueue, "queueMusic", "Add to queue"), Item(Act::AddToPlaylist, "playlistAdd", "Add to a playlist"), Item(Act::Dj, "graphicEq", "Mix with the DJ")];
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
                        (_, Some("speed"), _) if shell.steer.is_none() => Item(Act::Speed, "play", "Playback speed"),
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
                if shell.sung_words().is_some() {
                    groups.push(vec![Item(Act::SharePicture, "share", "Share as a picture"), Item(Act::ShareLyrics, "lyrics", "Share this line as a picture")]);
                } else {
                    groups.push(vec![Item(Act::SharePicture, "share", "Share as a picture")]);
                }
                let mut defaults = vec![
                    Item(Act::Repeat, "repeat", "Repeat"),
                    Item(Act::Translation, "lyrics", "Translate lyrics"),
                    Item(Act::SongDetails, "info", "Song details"),
                    Item(Act::ToggleYtVideo, "play", "YouTube video"),
                    Item(Act::ToggleHqCovers, "sparkles", "High quality covers"),
                    Item(Act::SleepTimer, "clock", "Sleep timer"),
                    Item(Act::Output, "volume", "Device output"),
                    Item(Act::Together, "artist", "Listen together"),
                    Item(Act::Dj, "graphicEq", "Hummoth DJ"),
                ];
                if shell.steer.is_none() {
                    defaults.insert(1, Item(Act::Speed, "play", "Playback speed"));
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
                groups.push(vec![Item(Act::HideSong, "mute", "Don't recommend this song"), Item(Act::BlockArtist, "close", "Block this artist")]);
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
                Some(s) if s.starts_with("link:") => "Copy to this computer",
                _ => "Download",
            };
            ([Item(Act::Download, "download", download), Item(Act::PlayNext, "playlistPlay", "Play next")], groups)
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
                groups.push(vec![Item(Act::Edit, "list", "Edit"), Item(Act::Pin, "pin", if pinned { "Unpin" } else { "Pin" }), Item(Act::Delete, "close", "Delete")]);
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
        Target::Artist { .. } => ([Item(Act::Shuffle, "shuffle", "Shuffle"), Item(Act::StartRadio, "radio", "Start radio")], vec![vec![Item(Act::Share, "share", "Share")]]),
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
        page @ (Page::SongDetails | Page::AboutSong | Page::AboutSource | Page::StreamInfo) => {
            if let Target::Song { song, .. } = target {
                super::song_details::clicks(shell, ui, page, &song);
            }
        }
        Page::SleepTimer => super::sleep_timer::clicks(shell, ui),
        Page::Output => super::play_on::clicks(shell, ui),
        Page::Repeat | Page::Speed | Page::Translation => playback_option_clicks(shell, ui),
    }
}

fn action_clicks(shell: &mut Shell, ui: &Ui, target: Target) {
    let (cards, groups) = layout(shell, &target);
    let Some(act) = cards.iter().chain(groups.iter().flatten()).map(|i| i.0).find(|a| ui.clicked(act_id(*a))) else { return };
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
        _ => None,
    };
    if let Some(page) = next_page {
        if page == Page::SongDetails {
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
            Some("local") | Some(crate::downloads::SOURCE) => shell.toast("This song is already on this computer.".into()),
            _ if crate::downloads::supported(song) => {
                shell.backend.download_song(song.clone(), high_quality_stream(&shell.settings));
                shell.show_downloads();
            }
            _ => shell.toast("This source doesn't support offline downloads.".into()),
        },
        (Act::PlayNext, Target::Song { song, .. }) => {
            let again = shell.current.as_ref().is_some_and(|c| c.id == song.id);
            shell.play_next(song.clone());
            shell.toast(if again { "It'll play again right after this." } else { "It'll play next." }.into());
        }
        (Act::AddToQueue, Target::Song { song, .. }) => {
            shell.add_to_queue(song.clone());
            shell.toast("Added to the end of the queue.".into());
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
        (Act::Together, _) => shell.show_together(),
        (Act::Dj, Target::Song { .. }) => shell.show_dj(),
        (Act::Dj, _) => with_songs(shell, &target, Then::Dj),
        (Act::Share, _) => share(shell, &target),
        (Act::SharePicture, _) => shell.share = Some(super::share::Share::Song),
        (Act::ShareLyrics, _) => shell.share = shell.sung_words().map(super::share::Share::Lyrics),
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
                shell.toast("Taken out of the queue.".into());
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
        Target::Own { .. } => return shell.toast("Playlists on this computer don't have a link to share yet.".into()),
    };
    let copied = crate::system::copy_text(link);
    shell.toast(if copied { "Link copied." } else { "Couldn't copy the link. Try again in a moment." }.into());
}

// the dj mixes a playlist once its songs have loaded
pub(super) fn dj_with(shell: &mut Shell, list: CollectionId) {
    shell.backend.collection(list.clone());
    shell.sheet.pending = Some((Waiting::Collection(list), Then::Dj));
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
        Then::Shuffle => {
            shell.play_list(songs, 0);
            shell.set_shuffle(true);
        }
        Then::PlayNext => {
            // each one goes straight after the playing song, so going backwards keeps them in order
            for song in songs.into_iter().rev() {
                shell.play_next(song);
            }
            shell.toast(if count == 1 { "It'll play next.".into() } else { format!("{count} songs will play next.") });
        }
        Then::AddToQueue => {
            for song in songs {
                shell.add_to_queue(song);
            }
            shell.toast(if count == 1 { "Added to the end of the queue.".into() } else { format!("Added {count} songs to the queue.") });
        }
        Then::Radio => {
            shell.pick(first);
            shell.toast("Starting a radio.".into());
        }
        Then::AddTo(playlist_id, name) => shell.backend.playlist(PlaylistEdit::AddAll { songs, playlist_id, name }),
        Then::NewPlaylist => super::playlist_form::open_new(shell, songs),
    }
}

// the middle of the screen for a sheet of its own, clear of an iphone's notch and home bar, and up top while a keyboard covers the lower half
pub(super) fn centred(shell: &Shell, ui: &Ui, w: f32, h: f32, width: f32, height: f32) -> Rect {
    let safe = shell.insets;
    let width = width.min(w - 24.0);
    let height = height.min(h - safe.top - safe.bottom - 32.0);
    let y = if shell.phone && ui.has_focus() { safe.top + 16.0 } else { safe.top + (h - safe.top - safe.bottom - height) * 0.5 };
    Rect::new((w - width) * 0.5, y, width, height)
}

// under its button (or the pointer) when there's room, above it otherwise, left aligned for left side anchors and right aligned for right side anchors
pub(super) fn place(ui: &Ui, safe: super::Insets, anchor: Id, at: Option<(f32, f32)>, w: f32, h: f32, width: f32, ph: f32) -> (Rect, f32) {
    let anchor = match at {
        Some((x, y)) => Rect::new(x + width, y, 0.0, 0.0),
        None => ui.rect(anchor).unwrap_or(Rect::new(w - 64.0, h - 128.0, 36.0, 36.0)),
    };
    let below = anchor.bottom() + 8.0 + ph <= h - safe.bottom - 16.0;
    let y = if below { anchor.bottom() + 8.0 } else { (anchor.y - 10.0 - ph).max(safe.top + 16.0) };
    let x = if at.is_none() && anchor.x + anchor.w * 0.5 < w * 0.5 { anchor.x } else { anchor.right() - width };
    let rect = Rect::new(x.clamp(16.0, (w - width - 16.0).max(16.0)), y, width, ph);
    (rect, if below { -1.0 } else { 1.0 })
}

// the sheet's own card, frosted glassmorphism on floating overlay sheets
pub(super) fn panel<'a>(me: Id, open: f32, rise: f32, width: f32, ph: f32, pad: f32, glass: bool) -> El<'a> {
    let mut el = col()
        .id(me)
        .w_full()
        .h_full()
        .p(pad)
        .gap(GAP)
        .radius(16.0)
        .bg(if glass { GLASS_TINT } else { PANEL })
        .stroke(1.0, BORDER_GLASS)
        .shadow(16.0, 40.0, Color::BLACK.with_alpha(0.45))
        .opacity(open)
        .scale(0.94 + 0.06 * open)
        .offset(width * 0.03 * (1.0 - open), rise * ph * 0.04 * (1.0 - open));
    if glass {
        el = el.glass(GLASS_BLUR, GLASS_SATURATION);
    }
    el
}

// a light dim, and a click anywhere outside puts the sheet away
pub(super) fn scrim(ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, me: Id, open: f32, w: f32, h: f32) {
    let full = Rect::new(0.0, 0.0, w, h);
    scene.fill(full, 0.0, Color::BLACK.with_alpha(0.3 * open));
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
    let width = match page {
        Page::Actions | Page::Playlists | Page::Delete => WIDTH,
        Page::SongDetails | Page::AboutSource | Page::SleepTimer | Page::Output | Page::Repeat | Page::Speed | Page::Translation => 320.0,
        Page::AboutSong | Page::StreamInfo => 360.0,
    }
    .min((w - 32.0).max(260.0));
    let (body, ph) = match page {
        Page::Actions => actions(shell, ui, &target),
        Page::Playlists => playlists(shell, ui, &target),
        Page::Delete => confirm_delete(ui, &target),
        Page::SongDetails | Page::AboutSong | Page::AboutSource | Page::StreamInfo => match &target {
            Target::Song { song, .. } => super::song_details::build(shell, ui, page, song, show_back, scale),
            _ => (Vec::new(), 120.0),
        },
        Page::SleepTimer => super::sleep_timer::build(shell, ui, show_back),
        Page::Output => super::play_on::build(shell, ui, show_back),
        Page::Repeat | Page::Speed | Page::Translation => playback_options(shell, ui, page),
    };
    let draggable = shell.theme.active() && anchor == id("fp-more");
    let handle = id("theme-sheet-handle");
    let handle_height = if draggable { 18.0 } else { 0.0 };
    let clamped = (ph + handle_height).min((h - shell.insets.top - shell.insets.bottom - 32.0).max(240.0));
    let (mut rect, rise) = place(ui, shell.insets, anchor, at, w, h, width, clamped);
    if draggable {
        let delta = ui.gesture_origin(handle).zip(ui.input.pointer)
            .map_or(0.0, |((_, from), (_, to))| (to - from).max(0.0));
        if ui.dragging(handle) { rect.y += delta.min(h * 0.6); }
        if ui.released_from(handle) && delta >= 44.0 { shell.sheet.close(); }
    }
    let scrollable = ph + handle_height > clamped || matches!(page, Page::AboutSong | Page::StreamInfo | Page::SongDetails | Page::SleepTimer);
    let inner = if scrollable {
        col().scroll_y(id("sheet-scroll")).w_full().grow(1.0).min_h(0.0).gap(GAP).children(body)
    } else {
        col().w_full().gap(GAP).children(body)
    };
    let sheet = panel(id("sheet-panel"), open, rise, width, clamped, PAD, blur_enabled(&shell.settings))
        .child_if(draggable, || row().id(handle).w_full().h(handle_height).no_shrink().center()
            .child(div().size(32.0, 4.0).radius(2.0).bg(Color::WHITE.with_alpha(0.30))))
        .child(inner);
    ui.render(scene, text_system, sheet, rect);
}

fn actions<'a>(shell: &Shell, ui: &mut Ui, target: &Target) -> (Vec<El<'a>>, f32) {
    let (cards, groups) = layout(shell, target);
    let rows: usize = groups.iter().map(Vec::len).sum();
    let ph = PAD * 2.0 + CARD_H + GAP * groups.len() as f32 + ROW_H * rows as f32;
    let mut body = vec![cards.iter().fold(row().gap(GAP), |r, item| r.child(card(ui, *item)))];
    for group in &groups {
        body.push(group.iter().fold(col().radius(16.0).bg(TILE).clip(), |list, item| list.child(menu_row(shell, ui, *item))));
    }
    (body, ph)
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
                shell.player.set_playback_rate(rate);
                set_pref(&mut shell.settings, &["playback", "speed"], json!(rate));
                shell.backend.update_settings(shell.settings.clone());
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

fn playback_options<'a>(shell: &Shell, ui: &mut Ui, page: Page) -> (Vec<El<'a>>, f32) {
    use super::settings::action_pill;
    let mut options = row().wrap().gap(7.0);
    let (title, note) = match page {
        Page::Repeat => {
            for (i, mode) in REPEAT_CHOICES.into_iter().enumerate() {
                options = options.child(action_pill(ui, id_at("repeat-menu-choice", i), super::playback::repeat_label(mode), false, shell.repeat == mode));
            }
            ("Repeat", "")
        }
        Page::Speed => {
            for (i, (rate, label)) in RATES.into_iter().enumerate() {
                options = options.child(action_pill(ui, id_at("speed-menu-choice", i), label, false, shell.player.playback_rate() == rate));
            }
            ("Playback speed", "Changing speed also changes pitch.")
        }
        _ => {
            let translated = shell.translated_lyrics.as_ref();
            options = options.child(action_pill(ui, id("translation-original"), "Original", false, translated.is_none()));
            for (i, (code, label)) in LANGUAGES.into_iter().enumerate() {
                let selected = translated.is_some_and(|(language, _)| *language == code);
                options = options.child(action_pill(ui, id_at("translation-language", i), label, false, selected));
            }
            let loading = translated.is_some_and(|(_, lyrics)| matches!(lyrics, super::LyricsState::Finding));
            ("Translate lyrics", if loading { "Loading translated captions…" } else { "Uses available YouTube captions for this song." })
        }
    };
    let mut body = vec![head(ui, title), options];
    if !note.is_empty() {
        body.push(text(note, font(13.0, TEXT_SECONDARY)));
    }
    (body, if page == Page::Translation { 205.0 } else { 175.0 })
}

// the playlist picker, a new one made from these songs up top, then yours
fn playlists<'a>(shell: &mut Shell, ui: &mut Ui, target: &Target) -> (Vec<El<'a>>, f32) {
    let lists = writable_playlists(shell, target);
    let list_h = (lists.len() as f32 * ROW_H).min(ROW_H * 7.0);
    let ph = PAD * 2.0 + HEAD_H + GAP + ROW_H + if lists.is_empty() { 0.0 } else { GAP + list_h };
    let create = id("sheet-create");
    let create_lit = hover(ui, create);
    let new_row = row()
        .id(create)
        .h(ROW_H)
        .px(14.0)
        .gap(12.0)
        .radius(16.0)
        .align_center()
        .bg(TILE.lerp(TILE_LIT, create_lit))
        .child(icon("plus", 15.0, TEXT))
        .child(text("New playlist", bold(13.5, TEXT)));
    let mut body = vec![head(ui, "Add to a playlist"), new_row];
    if !lists.is_empty() {
        let mut list = col().scroll_y(id("sheet-lists")).h(list_h).radius(16.0).bg(TILE).clip();
        for (i, (_, name)) in lists.into_iter().enumerate() {
            let me = id_at("sheet-list", i);
            let lit = hover(ui, me);
            list = list.child(
                row()
                    .id(me)
                    .h(ROW_H)
                    .px(14.0)
                    .gap(12.0)
                    .align_center()
                    .bg(TILE_LIT.with_alpha(lit))
                    .child(icon("playlistAdd", 15.0, Color::WHITE.with_alpha(0.85)))
                    .child(text(name, font(13.5, TEXT).lines(1)).grow(1.0).min_w(0.0)),
            );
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
    let note = text(crate::i18n::tr(format!("\u{201c}{name}\u{201d} will be gone from this computer. Its songs stay in your library.").into()), font(13.0, TEXT_SECONDARY).line_height(1.35)).w_full().h(NOTE_H).px(4.0);
    (vec![head(ui, "Delete this playlist?"), note, wide_button(ui, id("sheet-confirm"), "Delete", true, true), wide_button(ui, id("sheet-cancel"), "Keep it", true, false)], ph)
}

// a back button and the form's title
pub(super) fn head<'a>(ui: &mut Ui, title: &'static str) -> El<'a> {
    let back = id("sheet-back");
    let lit = hover(ui, back);
    row()
        .h(HEAD_H)
        .gap(10.0)
        .align_center()
        .child(row().id(back).size(32.0, 32.0).radius(16.0).center().bg(Color::WHITE.with_alpha(0.08 + 0.08 * lit)).child(icon("arrowLeft", 14.0, TEXT)))
        .child(text(title, bold(14.5, TEXT)))
}

fn wide_button<'a>(ui: &mut Ui, me: Id, label: &'static str, ready: bool, danger: bool) -> El<'a> {
    let lit = if ready { hover(ui, me) } else { 0.0 };
    let press = bounce(ui, me, 1.0, 0.97);
    let (bg, fg) = match (ready, danger) {
        (false, _) => (TILE, Color::WHITE.with_alpha(0.4)),
        (true, true) => (Color::rgba(1.0, 0.35, 0.35, 0.16 + 0.08 * lit), DANGER),
        (true, false) => (TILE.lerp(TILE_LIT, lit), TEXT),
    };
    row().id(me).h(ROW_H).radius(14.0).center().bg(bg).scale(press).child(text(label, bold(13.5, fg)))
}

// a big card with its icon up top and its name along the bottom
fn card<'a>(ui: &mut Ui, Item(act, glyph, name): Item) -> El<'a> {
    let me = act_id(act);
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.95);
    col()
        .id(me)
        .grow(1.0)
        .h(CARD_H)
        .p(13.0)
        .radius(16.0)
        .justify_between()
        .bg(TILE.lerp(TILE_LIT, lit))
        .scale(press)
        .child(icon(glyph, 18.0, TEXT))
        .child(text(name, bold(13.5, TEXT)))
}

fn menu_row<'a>(shell: &Shell, ui: &mut Ui, Item(act, glyph, name): Item) -> El<'a> {
    let me = act_id(act);
    let lit = hover(ui, me);
    let tint = if matches!(act, Act::Delete) { DANGER } else { TEXT };
    let badge: Option<(String, bool)> = match act {
        Act::ToggleYtVideo => {
            let on = yt_video_enabled(&shell.settings);
            Some((if on { "On".into() } else { "Off".into() }, on))
        }
        Act::ToggleHqCovers => {
            let hq = canvas_high_quality(&shell.settings);
            Some((if hq { "Best".into() } else { "Light".into() }, hq))
        }
        Act::SleepTimer => shell.sleep_timer.badge().map(|b| (b, true)),
        _ => None,
    };
    let mut line = row()
        .id(me)
        .h(ROW_H)
        .px(14.0)
        .gap(12.0)
        .align_center()
        .bg(TILE_LIT.with_alpha(lit))
        .child(icon(glyph, 16.0, tint.with_alpha(0.85)))
        .child(text(name, font(13.5, tint)).grow(1.0).min_w(0.0));
    if let Some((label, active)) = badge {
        line = line.child(
            row()
                .px(8.0)
                .py(3.0)
                .radius(999.0)
                .no_shrink()
                .bg(if active { Color::WHITE.with_alpha(0.9) } else { Color::WHITE.with_alpha(0.1) })
                .child(text(crate::i18n::tr((label).into()), bold(11.0, if active { Color::BLACK } else { TEXT_SECONDARY }))),
        );
    }
    line
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_tall_menu_stays_clear_of_the_notch_and_home_bar() {
        let safe = super::super::Insets { top: 59.0, bottom: 34.0, ..Default::default() };
        let (rect, _) = super::place(&crate::ui::Ui::new(), safe, 1, None, 393.0, 852.0, 290.0, 727.0);
        assert!(rect.y >= 59.0 && rect.bottom() <= 852.0 - 34.0, "{rect:?}");
    }
}
