// what someone changed on a song by hand, and the songs and artists they don't want suggested, laid over everything youtube sends (the phone's SongEdits.kt and BlockedArtists.kt)

use super::settings_prefs::{blur_enabled, pref_bool, pref_value, set_pref};
use super::sheet::{panel, scrim, TILE};
use super::Shell;
use crate::backend::Reply;
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, cover_corner, font, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, image, row, text, Id, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};
use mochy_core::library::{AppSettings, LibrarySnapshot};
use mochy_core::youtube::models::{AlbumRef, ArtistRef, SongItem, YTItem};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

// a song as it was changed, and as it was before, for putting it back
#[derive(Clone, Serialize, Deserialize)]
struct Edit {
    now: SongItem,
    was: SongItem,
}

#[derive(Default)]
pub(crate) struct Marks {
    edits: HashMap<String, Edit>,
    // channel id, or the name in small letters for an artist without one, to the name shown in settings
    artists: HashMap<String, String>,
    songs: HashMap<String, String>,
    // whether songs that say they're made by ai stay out of what's suggested
    no_ai: bool,
}

// the words ai music goes by in its own titles, the phone's list
fn says_ai(text: &str) -> bool {
    static WORDS: OnceLock<regex::Regex> = OnceLock::new();
    let words = WORDS.get_or_init(|| {
        regex::Regex::new(concat!(
            r"(?i)\b(ai[\s-]*(covers?|generated|made|music|songs?|remix|version|voice|vocals?|singer|sung)|a\.i\.\s*(covers?|generated|music|songs?)|suno\s*(ai|v\d+)|udio|riffusion|mubert|(made|created|generated|produced|composed|sung)\s*(with|by|using|in)\s*(ai|suno|udio))\b",
            r"|[(\[【]\s*(ai|suno|udio)\s*[)\]】]|#(ai|aimusic|aisongs?|aicovers?|aigenerated|suno|sunoai|udio)\b|\bai\s*(カバー|歌ってみた|翻唱|커버)"
        ))
        .expect("ai words")
    });
    words.is_match(text)
}

fn artist_key(artist: &ArtistRef) -> String {
    artist.id.clone().filter(|id| !id.is_empty()).unwrap_or_else(|| artist.name.trim().to_lowercase())
}

impl Marks {
    pub fn read(settings: &AppSettings) -> Self {
        Self { edits: pref_value(settings, &["songEdits"]), artists: pref_value(settings, &["blockedArtists"]), songs: pref_value(settings, &["notRecommended"]), no_ai: pref_bool(settings, &["behavior", "hideAiMusic"], true) }
    }

    pub fn wear(&self, song: &mut SongItem) {
        if let Some(edit) = self.edits.get(&song.id) {
            song.title = edit.now.title.clone();
            song.artists = edit.now.artists.clone();
            song.album = edit.now.album.clone();
            song.thumbnail = edit.now.thumbnail.clone();
        }
    }

    pub fn wear_all(&self, songs: &mut [SongItem]) {
        if !self.edits.is_empty() {
            songs.iter_mut().for_each(|s| self.wear(s));
        }
    }

    fn blocks(&self, artists: &[ArtistRef]) -> bool {
        // an artist blocked by their page is known by name too, since some rows leave the page out
        !self.artists.is_empty() && artists.iter().any(|a| self.artists.contains_key(&artist_key(a)) || self.artists.values().any(|name| name.eq_ignore_ascii_case(&a.name)))
    }

    fn ai(&self, title: &str, artists: &[ArtistRef]) -> bool {
        self.no_ai && (says_ai(title) || artists.iter().any(|a| says_ai(&a.name)))
    }

    pub fn unwanted(&self, song: &SongItem) -> bool {
        self.songs.contains_key(&song.id) || self.blocks(&song.artists) || self.ai(&song.title, &song.artists) || song.album.as_ref().is_some_and(|a| self.ai(&a.name, &[]))
    }

    fn unwanted_item(&self, item: &YTItem) -> bool {
        match item {
            YTItem::Song(song) => self.unwanted(song),
            YTItem::Album(album) => self.blocks(&album.artists) || self.ai(&album.title, &album.artists),
            YTItem::Playlist(list) => self.no_ai && says_ai(&list.title),
            YTItem::Artist(artist) => self.artists.contains_key(&artist.id),
        }
    }

    fn items(&self, items: &mut Vec<YTItem>, suggested: bool) {
        if suggested {
            items.retain(|i| !self.unwanted_item(i));
        }
        for item in items {
            if let YTItem::Song(song) = item {
                self.wear(song);
            }
        }
    }

    fn songs(&self, songs: &mut Vec<SongItem>) {
        songs.retain(|s| !self.unwanted(s));
        self.wear_all(songs);
    }

    // goes over an answer before anything keeps it, only what's suggested loses songs and what was asked for keeps them all
    pub fn polish(&self, reply: &mut Reply) {
        if !self.no_ai && self.edits.is_empty() && self.artists.is_empty() && self.songs.is_empty() {
            return;
        }
        match reply {
            Reply::Home(Ok(page)) => {
                page.sections.iter_mut().for_each(|s| self.items(&mut s.items, true));
                page.sections.retain(|s| !s.items.is_empty());
            }
            Reply::Recommended(_, rows) => {
                rows.iter_mut().for_each(|s| self.items(&mut s.items, true));
                rows.retain(|s| !s.items.is_empty());
            }
            Reply::ArtistVideos { live, music } => {
                self.songs(live);
                self.songs(music);
            }
            // the song a radio grew from stays, whoever it's by
            Reply::Next { song_id, result: Ok(next) } => {
                next.items.retain(|s| s.id == *song_id || !self.unwanted(s));
                next.current_index = None;
                self.wear_all(&mut next.items);
            }
            Reply::More { result: Ok(next), .. } => self.songs(&mut next.items),
            // saved before the edit was made, or by a crash that came first
            Reply::Session(Some(session)) => self.wear_all(&mut session.queue),
            Reply::Collection { result: Ok(page), .. } => self.wear_all(&mut page.songs),
            Reply::Artist { result: Ok(data), .. } => data.page.sections.iter_mut().for_each(|s| self.items(&mut s.items, false)),
            Reply::Search { result: Ok(found), .. } => {
                if let Some(YTItem::Song(song)) = &mut found.top {
                    self.wear(song);
                }
                found.sections.iter_mut().for_each(|s| self.items(&mut s.items, false));
                self.items(&mut found.items, false);
            }
            Reply::SearchMore { result: Ok((items, _)), .. } => self.items(items, false),
            Reply::LocalTracks { tracks, .. } => {
                for track in tracks {
                    if let Some(edit) = self.edits.get(&track.id) {
                        track.title = edit.now.title.clone();
                        track.artist = edit.now.artist_names();
                        track.album = edit.now.album.as_ref().map(|a| a.name.clone()).unwrap_or_default();
                    }
                }
            }
            _ => {}
        }
    }

    // the library's own copies too, since a sync or an import can bring a song back the way it was
    pub fn wear_library(&self, snapshot: &mut LibrarySnapshot) {
        for list in [&mut snapshot.liked_songs, &mut snapshot.recent_songs, &mut snapshot.forgotten_favorites, &mut snapshot.gacha_pool] {
            self.wear_all(list);
        }
        let single = snapshot.on_repeat.iter_mut().chain(snapshot.recap.top_songs.iter_mut().map(|t| &mut t.song));
        single.for_each(|s| self.wear(s));
    }

    // the library as home shows it, without what isn't wanted there
    pub fn suggestions(&self, mut snapshot: LibrarySnapshot) -> LibrarySnapshot {
        // songs played here on purpose are only left out when they were blocked by name
        let blocked = |s: &SongItem| self.songs.contains_key(&s.id) || self.blocks(&s.artists);
        for list in [&mut snapshot.recent_songs, &mut snapshot.forgotten_favorites, &mut snapshot.gacha_pool] {
            list.retain(|s| !blocked(s));
        }
        snapshot.on_repeat = snapshot.on_repeat.filter(|s| !blocked(s));
        snapshot
    }

    // the names on both lists for settings, each with its place in the settings to take it off by
    pub fn hidden(&self) -> Vec<(&'static str, String, String)> {
        let list = |place, from: &HashMap<String, String>| from.iter().map(|(key, name)| (place, key.clone(), name.clone())).collect::<Vec<_>>();
        let mut all = [list("blockedArtists", &self.artists), list("notRecommended", &self.songs)].concat();
        all.sort_by_key(|(place, _, name)| (*place, name.to_lowercase()));
        all
    }
}

impl Shell {
    fn mark(&mut self, place: &'static str, key: &str, value: Option<serde_json::Value>) {
        let mut all: HashMap<String, serde_json::Value> = pref_value(&self.settings, &[place]);
        match value {
            Some(value) => all.insert(key.to_string(), value),
            None => all.remove(key),
        };
        set_pref(&mut self.settings, &[place], json!(all));
        self.marks = Marks::read(&self.settings);
        self.backend.update_settings(self.settings.clone());
    }

    pub(super) fn unhide(&mut self, place: &'static str, key: &str) {
        self.mark(place, key, None);
        self.backend.home();
    }

    // takes a song or its artist out of home, radio and what's still to come in the queue
    pub(super) fn hide_song(&mut self, song: &SongItem, artist: bool) {
        let name = if artist {
            let Some(artist) = song.artists.first() else { return };
            self.mark("blockedArtists", &artist_key(artist), Some(json!(artist.name)));
            artist.name.clone()
        } else {
            self.mark("notRecommended", &song.id, Some(json!(song.title)));
            song.title.clone()
        };
        self.home.forget(|item| self.marks.unwanted_item(item));
        self.backend.library();
        self.toast(format!("You won't be suggested {name} anymore. Undo it in Settings, App behaviour."));
    }

    // saves a song as it should be from now on, everywhere it's already on screen too
    fn correct(&mut self, song: SongItem, undo: bool) {
        let was = self.marks.edits.get(&song.id).map(|e| e.was.clone());
        let song = match (undo, was) {
            (true, Some(was)) => {
                self.mark("songEdits", &song.id, None);
                was
            }
            (true, None) => return,
            (false, was) => {
                let was = was.unwrap_or_else(|| self.song_form.song.clone().unwrap_or_else(|| song.clone()));
                self.mark("songEdits", &song.id, Some(json!(Edit { now: song.clone(), was })));
                song
            }
        };
        let queued = self.queue.iter_mut().chain(self.unshuffled.iter_mut().flatten());
        for held in queued.chain(self.current.as_mut()).filter(|s| s.id == song.id) {
            *held = SongItem { source: held.source.clone(), ..song.clone() };
        }
        if let Some(Ok(page)) = self.route.as_mut().and_then(|r| r.loaded.as_mut()) {
            page.songs.iter_mut().filter(|s| s.id == song.id).for_each(|s| *s = song.clone());
        }
        self.backend.correct_song(song);
        self.push_player_mirror(true);
    }
}

#[derive(Default)]
pub(crate) struct SongForm {
    song: Option<SongItem>,
    open: bool,
    title: String,
    artists: String,
    album: String,
    picture: Option<PathBuf>,
}

impl SongForm {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn picked(&mut self, path: PathBuf) {
        self.picture = Some(path);
    }
}

pub(super) fn open_edit(shell: &mut Shell, song: &SongItem) {
    shell.song_form = SongForm {
        open: true,
        title: song.title.clone(),
        artists: song.artist_names(),
        album: song.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
        picture: None,
        song: Some(song.clone()),
    };
}

// the names as typed, an artist who was already there keeps their page
fn artists(typed: &str, had: &[ArtistRef]) -> Vec<ArtistRef> {
    typed
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| had.iter().find(|a| a.name == name).cloned().unwrap_or(ArtistRef { name: name.into(), id: None }))
        .collect()
}

fn submit(shell: &mut Shell) {
    let form = &shell.song_form;
    let Some(before) = form.song.clone() else { return };
    let album = form.album.trim();
    let mut song = SongItem {
        title: form.title.trim().into(),
        artists: artists(&form.artists, &before.artists),
        album: (!album.is_empty()).then(|| AlbumRef { name: album.into(), id: before.album.as_ref().map(|a| a.id.clone()).unwrap_or_default() }),
        ..before
    };
    if let Some(picture) = &form.picture {
        // kept beside the library, so moving the original doesn't take the cover away
        let safe: String = song.id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let kind = picture.extension().map_or("jpg".into(), |e| e.to_string_lossy().to_lowercase());
        let folder = mochy_core::profiles::active_data_dir().join("song_covers");
        let kept = folder.join(format!("{safe}-{}.{kind}", chrono::Utc::now().timestamp()));
        if std::fs::create_dir_all(&folder).and_then(|_| std::fs::copy(picture, &kept)).is_err() {
            shell.toast("Couldn't save that picture.".into());
            return;
        }
        song.thumbnail = kept.to_string_lossy().into_owned();
    }
    shell.correct(song, false);
    shell.song_form.open = false;
    shell.toast("Saved your changes.".into());
}

const WIDTH: f32 = 400.0;
const PAD: f32 = 18.0;
const COVER: f32 = 132.0;
const FIELD_H: f32 = 44.0;
const HEIGHT: f32 = PAD * 2.0 + 36.0 + 14.0 + COVER + (22.0 + FIELD_H + 12.0) * 3.0 + 8.0 + 46.0;

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let showing = shell.song_form.open;
    let open = ui.flag(id("song-form"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    let Some(song) = shell.song_form.song.clone() else { return };
    if ui.clicked(id("sf-scrim")) || ui.clicked(id("sf-close")) {
        shell.song_form.open = false;
        ui.blur();
    }
    if ui.clicked(id("sf-cover")) {
        shell.backend.pick_picture();
    }
    let edited = shell.marks.edits.contains_key(&song.id);
    if edited && ui.clicked(id("sf-undo")) {
        shell.correct(song.clone(), true);
        shell.song_form.open = false;
        shell.toast("Put the song back the way it was.".into());
    }
    let look = |placeholder| TextFieldOpts { placeholder, max_len: 200, height: FIELD_H, radius: 16.0, ..TextFieldOpts::default() };
    let (title, _, a) = text_field(ui, id("sf-title"), &mut shell.song_form.title, look("Title"));
    let (by, _, b) = text_field(ui, id("sf-artists"), &mut shell.song_form.artists, look("Artists, with a comma between them"));
    let (album, _, c) = text_field(ui, id("sf-album"), &mut shell.song_form.album, look("No album"));
    let ready = !shell.song_form.title.trim().is_empty();
    if ready && (a || b || c || ui.clicked(id("sf-save"))) {
        submit(shell);
        ui.blur();
    }

    scrim(ui, scene, text_system, id("sf-scrim"), open, w, h);
    let url = shell.song_form.picture.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| shell.backend.downloads.song_cover(&song));
    let art = shell.images.get(&shell.backend, &url, COVER, COVER, scene.scale());
    let round = |ui: &mut Ui, me: Id, glyph: &'static str| {
        let lit = hover(ui, me);
        row().id(me).size(32.0, 32.0).radius(16.0).center().bg(Color::WHITE.with_alpha(0.08 + 0.08 * lit)).child(icon(glyph, 13.0, TEXT))
    };
    let label = |words: &'static str| text(words, bold(12.5, TEXT_SECONDARY)).h(16.0).margin(0.0, 0.0, 6.0, 4.0);
    let cover_lit = hover(ui, id("sf-cover"));
    let corner = cover_corner(16.0);
    let cover = match art {
        Some(picture) => image(picture).size(COVER, COVER).radius(corner),
        None => div().size(COVER, COVER).radius(corner).bg(TILE),
    };
    let cover = row().id(id("sf-cover")).size(COVER, COVER).no_shrink().opacity(1.0 - 0.15 * cover_lit).child(cover);
    let mut beside = col().grow(1.0).min_w(0.0).gap(10.0).child(text("Click the cover to use your own picture.", font(12.5, TEXT_SECONDARY)));
    if edited {
        let lit = hover(ui, id("sf-undo"));
        beside = beside.child(row().id(id("sf-undo")).self_start().h(34.0).px(14.0).radius(17.0).center().bg(Color::WHITE.with_alpha(0.08 + 0.08 * lit)).child(text("Undo my changes", bold(12.5, TEXT))));
    }
    let lit = hover(ui, id("sf-save"));
    let press = bounce(ui, id("sf-save"), 1.0, 0.97);
    let save = row()
        .id(id("sf-save"))
        .w_full()
        .h(46.0)
        .radius(23.0)
        .center()
        .bg(if ready { Color::WHITE.with_alpha(0.9 + 0.1 * lit) } else { TILE })
        .scale(press)
        .child(text("Save", bold(14.0, if ready { Color::BLACK } else { TEXT_TERTIARY })));
    let body = col()
        .w_full()
        .child(row().h(36.0).align_center().justify_between().child(text("Edit song", bold(17.0, TEXT))).child(round(ui, id("sf-close"), "close")))
        .child(row().margin(14.0, 0.0, 16.0, 0.0).gap(16.0).align_center().child(cover).child(beside))
        .child(label("Title"))
        .child(title)
        .child(label("Artists").margin(12.0, 0.0, 6.0, 4.0))
        .child(by)
        .child(label("Album").margin(12.0, 0.0, 6.0, 4.0))
        .child(album)
        .child(div().h(16.0))
        .child(save);
    let width = WIDTH.min(w - 24.0);
    let height = HEIGHT + 10.0;
    let rect = Rect::new((w - width) * 0.5, ((h - height) * 0.5).max(16.0), width, height);
    ui.render(scene, text_system, panel(id("sf-panel"), open, 0.0, width, height, PAD, blur_enabled(&shell.settings)).child(body), rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, artist: &str) -> SongItem {
        serde_json::from_value(json!({ "id": id, "title": id, "artists": [{ "name": artist, "id": null }], "thumbnail": "" })).unwrap()
    }

    #[test]
    fn edits_and_blocks_reach_what_youtube_sends() {
        let mut settings = AppSettings::default();
        set_pref(&mut settings, &["songEdits"], json!({ "a": Edit { now: SongItem { title: "Mine".into(), ..song("a", "Me") }, was: song("a", "Ann") } }));
        set_pref(&mut settings, &["blockedArtists"], json!({ "ben": "Ben" }));
        set_pref(&mut settings, &["notRecommended"], json!({ "c": "C" }));
        let marks = Marks::read(&settings);
        let next = |ids: &[(&str, &str)]| mochy_core::youtube::models::NextResult { items: ids.iter().map(|(i, a)| song(i, a)).collect(), current_index: Some(0), continuation: None, lyrics_browse_id: None, related_browse_id: None };
        let mut reply = Reply::Next { song_id: "b".into(), result: Ok(next(&[("b", "Ben"), ("a", "Ann"), ("b2", "Ben"), ("c", "Cat"), ("d", "Dee")])) };
        marks.polish(&mut reply);
        let Reply::Next { result: Ok(found), .. } = reply else { panic!() };
        // the song a radio starts from is kept even by someone blocked
        assert_eq!(found.items.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["b", "Mine", "d"]);
        assert_eq!(found.items[1].artist_names(), "Me");
        assert_eq!(marks.hidden().len(), 2);
        let mut saved = Reply::Session(Some(mochy_core::library::PlayerSession { queue: vec![song("a", "Ann")], index: 0, position: 0.0, title: None }));
        marks.polish(&mut saved);
        assert!(matches!(saved, Reply::Session(Some(s)) if s.queue[0].title == "Mine"));
    }

    #[test]
    fn ai_music_is_known_by_its_own_words() {
        for title in ["Hello (AI Cover)", "Made with Suno", "Night drive [ai]", "lofi #aimusic"] {
            assert!(says_ai(title), "{title}");
        }
        for title in ["Ai Se Eu Te Pego", "AI", "Paid in Full", "Audio", "Said I Made It"] {
            assert!(!says_ai(title), "{title}");
        }
    }

    #[test]
    fn known_artists_keep_their_page() {
        let had = [ArtistRef { name: "Ann".into(), id: Some("UC1".into()) }];
        let now = artists("Ann, , Bo ", &had);
        assert_eq!(now.iter().map(|a| (a.name.as_str(), a.id.as_deref())).collect::<Vec<_>>(), [("Ann", Some("UC1")), ("Bo", None)]);
    }
}
