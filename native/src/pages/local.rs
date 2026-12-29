// the local tab: in-place audio indexed from watched folders, individual files, or a whole-OS scan, played straight from disk with zero copying

use super::shelves::{Frame, SONG_ROW};
use super::Covers;
use crate::gfx::Color;
use crate::theme::{bold, font, title, ACCENT, LIFT, PANEL, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Ui};
use crate::widgets::{back_button, bounce, filter_capsule, go_with, heading, hover, icon_button, list_row, page_top, text_field, TextFieldOpts};
use crate::i18n::tr;
use mochy_core::local::LocalTrack;
use mochy_core::youtube::models::{SongItem, YTItem};
use mochy_core::youtube::search::fold_phrase;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const FILTERS: [&str; 4] = ["All songs", "Albums", "Artists", "Folders"];

const TILE_GAP: f32 = 18.0;

#[derive(Clone, Debug)]
pub enum LocalAction {
    None,
    Play(Vec<SongItem>, usize),
    Shuffle(Vec<SongItem>),
    Dj(Vec<SongItem>),
    Menu(YTItem),
    AddFolder,
    ImportFiles,
    ScanOs,
    Rescan,
    RemoveFolder(String),
    RemoveFile(String),
}

#[derive(Default)]
pub struct LocalPage {
    pub tracks: Vec<LocalTrack>,
    pub scanning: bool,
    pub filter: usize,
    pub search: String,
    pub menu_open: bool,
    pub selected_album: Option<String>,
    pub selected_artist: Option<String>,
    content_at: f32,
    content_fresh: bool,
    search_fields: Vec<[String; 5]>,
}

impl LocalPage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn accept(&mut self, tracks: Vec<LocalTrack>, scanning: bool) {
        let changed = self.tracks.len() != tracks.len() || self.scanning != scanning;
        self.search_fields = tracks.iter().map(|t| {
            [&t.title, &t.artist, &t.album, &t.format, &t.path].map(|field| fold_phrase(field))
        }).collect();
        self.tracks = tracks;
        self.scanning = scanning;
        if changed {
            self.content_fresh = true;
        }
        if let Some(album) = &self.selected_album {
            if !self.tracks.iter().any(|t| album_label(t) == album.as_str()) {
                self.selected_album = None;
            }
        }
        if let Some(artist) = &self.selected_artist {
            if !self.tracks.iter().any(|t| artist_label(t) == artist.as_str()) {
                self.selected_artist = None;
            }
        }
    }

    pub fn step_back(&mut self) -> bool {
        if self.menu_open {
            self.menu_open = false;
            true
        } else if self.selected_album.is_some() {
            self.selected_album = None;
            true
        } else if self.selected_artist.is_some() {
            self.selected_artist = None;
            true
        } else {
            false
        }
    }

    pub fn view<'a>(
        &'a mut self,
        ui: &mut Ui,
        covers: &mut Covers<'_>,
        frame: &Frame,
        folders: &[String],
        files: &[String],
        playing_id: Option<&str>,
    ) -> (El<'a>, LocalAction) {
        let mut action = LocalAction::None;

        // handle clicks before borrowing self immutably for the layout tree
        if ui.clicked(id("local-plus")) {
            self.menu_open = !self.menu_open;
        }
        if self.menu_open && ui.clicked(id("local-plus-scrim")) {
            self.menu_open = false;
        }
        if ui.clicked(id("local-act-folder")) || ui.clicked(id("local-empty-folder")) || ui.clicked(id("local-folders-add")) {
            self.menu_open = false;
            action = LocalAction::AddFolder;
        }
        if ui.clicked(id("local-act-files")) || ui.clicked(id("local-empty-files")) || ui.clicked(id("local-folders-files")) {
            self.menu_open = false;
            action = LocalAction::ImportFiles;
        }
        if ui.clicked(id("local-act-scan-os")) || ui.clicked(id("local-empty-scan")) || ui.clicked(id("local-folders-scan")) {
            self.menu_open = false;
            action = LocalAction::ScanOs;
        }
        if ui.clicked(id("local-act-rescan")) || ui.clicked(id("local-folders-rescan")) {
            self.menu_open = false;
            action = LocalAction::Rescan;
        }
        for i in 0..FILTERS.len() {
            if ui.clicked(id_at("local-chip", i)) {
                self.filter = i;
                self.selected_album = None;
                self.selected_artist = None;
                self.content_fresh = true;
            }
        }
        if ui.clicked(id("local-sub-back")) {
            self.selected_album = None;
            self.selected_artist = None;
            self.content_fresh = true;
        }

        if self.content_fresh {
            self.content_at = ui.time();
            self.content_fresh = false;
        }
        let fade = fade_in(ui, self.content_at, 0.22);

        // search filter input (borrows &mut self.search before immutable borrow of self)
        let (filter_box, edited, _) = text_field(
            ui,
            id("local-filter"),
            &mut self.search,
            TextFieldOpts {
                placeholder: &*tr("Filter local songs, artists, albums, or format".into()),
                max_len: 120,
                icon: Some("search"),
                clearable: true,
                ..TextFieldOpts::default()
            },
        );
        if edited {
            self.content_at = ui.time();
        }

        let query = fold_phrase(&self.search);
        let filtered_indices: Vec<usize> = self
            .search_fields
            .iter()
            .enumerate()
            .filter(|(_, fields)| fields.iter().any(|field| field.contains(&query)))
            .map(|(i, _)| i)
            .collect();

        if ui.clicked(id("local-play-all")) && !filtered_indices.is_empty() {
            let songs: Vec<SongItem> = available_songs(&self.tracks, &filtered_indices);
            action = LocalAction::Play(songs, 0);
        }
        if ui.clicked(id("local-shuffle-all")) && !filtered_indices.is_empty() {
            let songs: Vec<SongItem> = available_songs(&self.tracks, &filtered_indices);
            action = LocalAction::Shuffle(songs);
        }
        if ui.clicked(id("local-dj-all")) {
            action = LocalAction::Dj(self.tracks.iter().map(|t| t.song()).collect());
        }

        // detect album/artist drilldown clicks
        let mut open_album: Option<String> = None;
        let mut open_artist: Option<String> = None;

        let tracks = &self.tracks;
        let filter = self.filter;
        let scanning = self.scanning;
        let menu_open = self.menu_open;
        let selected_album = self.selected_album.clone();
        let selected_artist = self.selected_artist.clone();

        // header with prominent '+' button
        let subtitle = if scanning {
            if tracks.is_empty() {
                tr("Scanning for local audio…".into()).to_string()
            } else {
                format!("{} · {}", tr("Scanning…".into()), song_count(tracks.len()))
            }
        } else if tracks.is_empty() {
            tr("Play audio straight from disk without copying files.".into()).to_string()
        } else {
            let mut parts = vec![song_count(tracks.len())];
            if !folders.is_empty() && !crate::system::MOBILE {
                parts.push(count_label(folders.len(), &*tr("folder".into()), &*tr("folders".into())));
            }
            if !files.is_empty() {
                parts.push(count_label(files.len(), &*tr("file".into()), &*tr("files".into())));
            }
            if !crate::system::MOBILE {
                parts.push(tr("Played in place".into()).to_string());
            }
            parts.join(" · ")
        };

        let usable = (frame.width - frame.content_x - frame.gutter).max(240.0);
        let scan_pulse = if scanning {
            ui.keep_moving();
            0.55 + 0.45 * (ui.time() * 3.4).sin().abs()
        } else {
            1.0
        };

        let wide = usable > 560.0;
        let name = row().w_full().child(text("On this device", title(if wide { 38.0 } else { 31.0 }, TEXT)).grow(1.0));
        let plus = icon_button(ui, id("local-plus"), "plus", (24.0, 24.0), 44.0, 1.0);
        let mut page = col()
            .scroll_y(id("local-page"))
            .no_scrollbar()
            .w_full()
            .h_full()
            .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
            .child(page_top(ui, id("tab-back"), vec![plus]))
            .child(name)
            .child(text(subtitle, font(16.0, TEXT_SECONDARY.with_alpha(TEXT_SECONDARY.a * scan_pulse))).margin(6.0, 0.0, 12.0, 0.0))
            // a phone keeps its songs in one folder of its own, so there are none to manage
            .child(filter_capsule(ui, "local-chip", if crate::system::MOBILE { &FILTERS[..3] } else { &FILTERS }, filter));

        if !tracks.is_empty() && filter != 3 && selected_album.is_none() && selected_artist.is_none() {
            let buttons = row().gap(4.0).child(go_with(ui, id("local-play-all"), Some("play"), "Play all", true)).child(icon_button(ui, id("local-shuffle-all"), "shuffle", (23.0, 23.0), 48.0, 1.0)).child(icon_button(ui, id("local-dj-all"), "dj", (23.0, 23.0), 48.0, 1.0));
            page = page.child(filter_box.margin(14.0, 0.0, 16.0, 0.0)).child(buttons);
        }

        // body content
        let body = if filter == 3 {
            folders_view(ui, tracks, folders, files, &mut action)
        } else if tracks.is_empty() {
            empty_state(ui, scanning)
        } else {
            match filter {
                0 => {
                    if filtered_indices.is_empty() {
                        col()
                            .margin(24.0, 0.0, 0.0, 4.0)
                            .child(text(crate::i18n::tr((format!("No local songs match \"{}\".", self.search.trim())).into()).into_owned(), font(16.0, TEXT_SECONDARY)))
                    } else {
                        track_list(ui, covers, tracks, &filtered_indices, playing_id, usable, "local-song", "local-song-more", &mut action)
                    }
                }
                1 => {
                    if let Some(album_name) = selected_album.as_deref() {
                        album_detail(ui, covers, tracks, album_name, playing_id, usable, &mut action)
                    } else {
                        albums_grid(ui, covers, tracks, &filtered_indices, usable, &mut open_album, &mut action)
                    }
                }
                _ => {
                    if let Some(artist_name) = selected_artist.as_deref() {
                        artist_detail(ui, covers, tracks, artist_name, playing_id, usable, &mut action)
                    } else {
                        artists_list(ui, covers, tracks, &filtered_indices, &mut open_artist)
                    }
                }
            }
        };

        page = page.child(body.margin(20.0, 0.0, 0.0, 0.0).opacity(fade).offset(0.0, (1.0 - fade) * 6.0));

        // apply drilldown selections after building the view
        if let Some(a) = open_album {
            self.selected_album = Some(a);
            self.content_fresh = true;
            ui.keep_moving();
        }
        if let Some(a) = open_artist {
            self.selected_artist = Some(a);
            self.content_fresh = true;
            ui.keep_moving();
        }

        // animated '+' popover menu overlay
        let menu_t = ui.flag(id("local-menu-open"), menu_open, 0.18);
        let overlay = (menu_t > 0.005).then(|| plus_menu(ui, menu_t, scanning));

        (div().w_full().h_full().child(page).child_opt(overlay), action)
    }
}

fn fade_in(ui: &mut Ui, since: f32, dur: f32) -> f32 {
    if dur <= 0.0 {
        return 1.0;
    }
    let raw = ((ui.time() - since) / dur).clamp(0.0, 1.0);
    if raw < 1.0 {
        ui.keep_moving();
    }
    let inv = 1.0 - raw;
    1.0 - inv * inv * inv
}

// what more music can come from, over the page
fn plus_menu<'a>(ui: &mut Ui, open: f32, scanning: bool) -> El<'a> {
    let note = |words: &'static str| Some(crate::i18n::tr_str(words).into());
    let quiet = if scanning { 0.5 } else { 1.0 };
    let card = col()
        .id(id("local-plus-card"))
        .w(360.0)
        .pad(20.0, 24.0, 12.0, 24.0)
        .radius(26.0)
        .bg(PANEL)
        .shadow(16.0, 60.0, Color::BLACK.with_alpha(0.5))
        .opacity(open)
        .scale(0.96 + 0.04 * open)
        .child(text("Add music", title(19.0, TEXT)).margin(0.0, 0.0, 8.0, 0.0))
        .child_if(!crate::system::MOBILE, || list_row(ui, id("local-act-folder"), Some("folder"), "Add folder", note("Songs play from where they are, nothing is copied"), None))
        .child(list_row(ui, id("local-act-files"), Some("music"), "Import songs", note("Pick audio files"), None))
        .child_if(!crate::system::MOBILE, || list_row(ui, id("local-act-scan-os"), Some("search"), if scanning { "Scanning computer…" } else { "Look everywhere" }, note("Finds the folders with music in them by itself"), None).opacity(quiet))
        .child(list_row(ui, id("local-act-rescan"), Some("update"), "Look again", note("For new files and changed names"), None).opacity(quiet));
    let cover = || div().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    cover().child(cover().id(id("local-plus-scrim")).bg(Color::BLACK.with_alpha(0.66 * open))).child(cover().center().child(card))
}

fn empty_state<'a>(ui: &mut Ui, scanning: bool) -> El<'a> {
    let desk = !crate::system::MOBILE;
    let words = if desk { "Add a folder, pick audio files, or let Hummoth look everywhere. FLAC, MP3, M4A, ALAC, WAV, OGG and Opus all play straight from where they are." } else { "Pick audio files, or drop them in Hummoth's folder in the Files app. FLAC, MP3, M4A, ALAC, WAV, OGG and Opus all play." };
    let mut buttons = row().w_full().wrap().gap(10.0).margin(22.0, 0.0, 0.0, 0.0);
    if desk {
        buttons = buttons.child(go_with(ui, id("local-empty-folder"), Some("folder"), "Add folder", true));
    }
    buttons = buttons.child(go_with(ui, id("local-empty-files"), Some("music"), "Import songs", !desk));
    if desk {
        buttons = buttons.child(go_with(ui, id("local-empty-scan"), Some("search"), "Look everywhere", false));
    }
    col().w_full().max_w(560.0)
        .child(text(if scanning { "Looking for music…" } else { "Your own music lives here" }, title(23.0, TEXT)))
        .child(text(words, font(16.0, TEXT_SECONDARY).line_height(1.4)).margin(8.0, 0.0, 0.0, 0.0))
        .child(buttons)
}

#[allow(clippy::too_many_arguments)]
fn track_list<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    tracks: &[LocalTrack],
    indices: &[usize],
    playing_id: Option<&str>,
    usable: f32,
    key: &'static str,
    more_key: &'static str,
    action: &mut LocalAction,
) -> El<'a> {
    let show_album = usable >= 720.0;
    let album_w = (usable * 0.22).clamp(120.0, 210.0);
    let mut list = col().w_full();
    let shown = indices.len().min(500);
    for (pos, &idx) in indices.iter().take(shown).enumerate() {
        let track = &tracks[idx];
        let (me, more) = (id_at(key, pos), id_at(more_key, pos));
        if ui.clicked(me) && !track.offline {
            let queue = available_songs(tracks, indices);
            let start = indices[..pos].iter().filter(|&&i| !tracks[i].offline).count();
            *action = LocalAction::Play(queue, start);
        }
        if ui.context_clicked(me) || ui.clicked(more) {
            *action = LocalAction::Menu(YTItem::Song(track.song()));
        }
        let lit = hover(ui, me);
        let active = playing_id == Some(track.id.as_str());
        let art = cover(covers, track.has_art.then_some(track), 52.0, crate::theme::cover_corner(8.0), "music");
        let artist = if track.artist.is_empty() { parent_folder_name(&track.path) } else { track.artist.clone() };
        let quality = if track.offline { tr("File unavailable".into()).into_owned() } else { track.quality() };
        let under = [artist, if show_album { String::new() } else { track.album.clone() }, quality].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        list = list.child(
            row()
                .id(me)
                .w_full()
                .h(SONG_ROW)
                .gap(15.0)
                .no_shrink()
                .opacity(if track.offline { 0.5 } else { 1.0 })
                .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.04 * lit)))
                .child(art)
                .child(col().grow(1.0).min_w(0.0).child(text_raw(track.title.clone(), bold(16.0, if active { ACCENT } else { TEXT }).lines(1))).child(text_raw(under, font(14.5, TEXT_SECONDARY).lines(1))))
                .child_if(show_album, || text_raw(track.album.clone(), font(14.5, TEXT_SECONDARY).lines(1)).w(album_w).no_shrink())
                .child(text(format_duration(track.duration), font(14.0, TEXT_SECONDARY).lines(1)).no_shrink())
                .child(icon_button(ui, more, "more", (20.0, 20.0), 40.0, 0.76).margin(0.0, -10.0, 0.0, -9.0)),
        );
    }
    if indices.len() > shown {
        let words = crate::i18n::tr(format!("These are the first {shown} of {}. Type above to find the rest.", indices.len()).into()).into_owned();
        list = list.child(text(words, font(15.0, TEXT_SECONDARY)).margin(14.0, 0.0, 0.0, 0.0));
    }
    list
}

// a track's own picture, or a glyph when the file has none
fn cover<'a>(covers: &mut Covers<'_>, track: Option<&LocalTrack>, size: f32, corner: f32, glyph: &'static str) -> El<'a> {
    match track.and_then(|t| covers.get(&format!("local-art:{}", t.id), size, size)) {
        Some(img) => image(img).size(size, size).radius(corner).no_shrink(),
        None => row().size(size, size).radius(corner).center().no_shrink().bg(LIFT).child(icon(glyph, (size * 0.36).min(40.0), TEXT_SECONDARY)),
    }
}

fn albums_grid<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    tracks: &[LocalTrack],
    indices: &[usize],
    usable: f32,
    open_album: &mut Option<String>,
    action: &mut LocalAction,
) -> El<'a> {
    let mut grouped: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &idx in indices {
        grouped.entry(album_label(&tracks[idx]).to_string()).or_default().push(idx);
    }
    if grouped.is_empty() {
        return col().child(text("No matching local albums.", font(16.0, TEXT_SECONDARY)));
    }
    let per_row = ((usable + TILE_GAP) / (156.0 + TILE_GAP)).floor().max(2.0);
    let size = ((usable - TILE_GAP * (per_row - 1.0)) / per_row).floor();
    let mut tiles = row().w_full().wrap().align_start().gap(TILE_GAP);
    for (i, (album, mut members)) in grouped.into_iter().enumerate() {
        members.sort_by_key(|&idx| (tracks[idx].track.unwrap_or(u32::MAX), tracks[idx].title.to_ascii_lowercase()));
        let me = id_at("local-album", i);
        if ui.clicked(me) {
            *open_album = Some(album.clone());
        }
        if ui.context_clicked(me) {
            let songs: Vec<SongItem> = available_songs(tracks, &members);
            *action = LocalAction::Play(songs, 0);
        }
        let press = bounce(ui, me, 1.0, 0.97);
        let art = cover(covers, members.iter().map(|&i| &tracks[i]).find(|t| t.has_art), size, crate::theme::cover_corner(8.0), "album");
        let artist = members.first().map(|&idx| artist_label(&tracks[idx])).unwrap_or("Unknown Artist");
        let under = format!("{artist} · {}", song_count(members.len()));
        tiles = tiles.child(col().id(me).w(size).no_shrink().scale(press).child(art).child(super::shelves::words(album, under)));
    }
    tiles
}

fn album_detail<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    tracks: &[LocalTrack],
    album_name: &str,
    playing_id: Option<&str>,
    usable: f32,
    action: &mut LocalAction,
) -> El<'a> {
    let mut members: Vec<usize> = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| album_label(t) == album_name)
        .map(|(i, _)| i)
        .collect();
    members.sort_by_key(|&idx| (tracks[idx].track.unwrap_or(u32::MAX), tracks[idx].title.to_ascii_lowercase()));

    if ui.clicked(id("local-detail-play")) && !members.is_empty() {
        let songs: Vec<SongItem> = available_songs(tracks, &members);
        *action = LocalAction::Play(songs, 0);
    }
    if ui.clicked(id("local-detail-shuffle")) && !members.is_empty() {
        let songs: Vec<SongItem> = available_songs(tracks, &members);
        *action = LocalAction::Shuffle(songs);
    }

    let art = cover(covers, members.iter().map(|&i| &tracks[i]).find(|t| t.has_art), 132.0, crate::theme::cover_corner(8.0), "album");
    let artist = members.first().map(|&i| artist_label(&tracks[i])).unwrap_or("Unknown Artist");
    let words = col().grow(1.0).min_w(0.0)
        .child(text_raw(album_name.to_string(), title(24.0, TEXT).lines(3)))
        .child(text_raw(format!("{artist} · {}", song_count(members.len())), font(15.0, TEXT_SECONDARY)).margin(6.0, 0.0, 0.0, 0.0));

    col()
        .w_full()
        .child(back_button(ui, id("local-sub-back")))
        .child(row().w_full().gap(20.0).margin(6.0, 0.0, 16.0, 0.0).child(art).child(words))
        .child(detail_actions(ui))
        .child(track_list(ui, covers, tracks, &members, playing_id, usable, "local-album-song", "local-album-more", action))
}

fn artists_list<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    tracks: &[LocalTrack],
    indices: &[usize],
    open_artist: &mut Option<String>,
) -> El<'a> {
    let mut grouped: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &idx in indices {
        grouped.entry(artist_label(&tracks[idx]).to_string()).or_default().push(idx);
    }
    if grouped.is_empty() {
        return col().child(text("No matching local artists.", font(16.0, TEXT_SECONDARY)));
    }
    let mut list = col().w_full();
    for (i, (artist, members)) in grouped.into_iter().enumerate() {
        let me = id_at("local-artist", i);
        if ui.clicked(me) {
            *open_artist = Some(artist.clone());
        }
        let lit = hover(ui, me);
        let albums: BTreeSet<&str> = members.iter().map(|&idx| album_label(&tracks[idx])).collect();
        let face = cover(covers, members.iter().map(|&i| &tracks[i]).find(|t| t.has_art), 52.0, 26.0, "artist");
        let under = format!("{} · {}", song_count(members.len()), count_label(albums.len(), "album", "albums"));
        list = list.child(
            row().id(me).w_full().h(SONG_ROW).gap(15.0).no_shrink()
                .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.04 * lit)))
                .child(face)
                .child(col().grow(1.0).min_w(0.0).child(text_raw(artist, bold(16.0, TEXT).lines(1))).child(text(under, font(14.5, TEXT_SECONDARY).lines(1)))),
        );
    }
    list
}

fn artist_detail<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    tracks: &[LocalTrack],
    artist_name: &str,
    playing_id: Option<&str>,
    usable: f32,
    action: &mut LocalAction,
) -> El<'a> {
    let members: Vec<usize> = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| artist_label(t) == artist_name)
        .map(|(i, _)| i)
        .collect();

    if ui.clicked(id("local-detail-play")) && !members.is_empty() {
        let songs: Vec<SongItem> = available_songs(tracks, &members);
        *action = LocalAction::Play(songs, 0);
    }
    if ui.clicked(id("local-detail-shuffle")) && !members.is_empty() {
        let songs: Vec<SongItem> = available_songs(tracks, &members);
        *action = LocalAction::Shuffle(songs);
    }

    col()
        .w_full()
        .child(back_button(ui, id("local-sub-back")))
        .child(text_raw(artist_name.to_string(), title(30.0, TEXT).lines(2)).margin(6.0, 0.0, 0.0, 0.0))
        .child(text(song_count(members.len()), font(15.0, TEXT_SECONDARY)).margin(6.0, 0.0, 16.0, 0.0))
        .child(detail_actions(ui))
        .child(track_list(ui, covers, tracks, &members, playing_id, usable, "local-artist-song", "local-artist-more", action))
}

fn folders_view<'a>(
    ui: &mut Ui,
    tracks: &[LocalTrack],
    folders: &[String],
    files: &[String],
    action: &mut LocalAction,
) -> El<'a> {
    let ways = col().w_full()
        .child(list_row(ui, id("local-folders-add"), Some("folder"), "Add folder", None, None))
        .child(list_row(ui, id("local-folders-files"), Some("music"), "Import songs", None, None))
        .child(list_row(ui, id("local-folders-scan"), Some("search"), "Look everywhere", None, None))
        .child(list_row(ui, id("local-folders-rescan"), Some("update"), "Look again", None, None));
    let mut watched = col().w_full();
    for (i, folder) in folders.iter().enumerate() {
        let away = id_at("local-rm-folder", i);
        if ui.clicked(away) {
            *action = LocalAction::RemoveFolder(folder.clone());
        }
        let count = tracks.iter().filter(|t| Path::new(&t.path).starts_with(Path::new(folder))).count();
        let remove = icon_button(ui, away, "close", (16.0, 16.0), 44.0, 0.76);
        watched = watched.child(list_row(ui, id_at("local-folder", i), Some("folder"), folder_display_name(folder), Some(format!("{folder} · {}", song_count(count)).into()), Some(remove)));
    }
    if folders.is_empty() {
        watched = watched.child(text("No folders yet.", font(16.0, TEXT_SECONDARY)).margin(8.0, 0.0, 0.0, 0.0));
    }
    let mut out = col().w_full().child(ways).child(heading("Watched folders").margin(30.0, 0.0, 4.0, 0.0)).child(watched);
    if !files.is_empty() {
        out = out.child(heading("Imported files").margin(30.0, 0.0, 4.0, 0.0));
        for (i, file) in files.iter().enumerate() {
            let away = id_at("local-rm-file", i);
            if ui.clicked(away) {
                *action = LocalAction::RemoveFile(file.clone());
            }
            let remove = icon_button(ui, away, "close", (16.0, 16.0), 44.0, 0.76);
            out = out.child(list_row(ui, id_at("local-file", i), Some("music"), folder_display_name(file), Some(file.clone().into()), Some(remove)));
        }
    }
    out
}

fn detail_actions<'a>(ui: &mut Ui) -> El<'a> {
    row().gap(4.0).margin(0.0, 0.0, 10.0, 0.0).child(go_with(ui, id("local-detail-play"), Some("play"), "Play", true)).child(icon_button(ui, id("local-detail-shuffle"), "shuffle", (23.0, 23.0), 48.0, 1.0))
}

fn available_songs(tracks: &[LocalTrack], indices: &[usize]) -> Vec<SongItem> {
    indices.iter().map(|&idx| &tracks[idx]).filter(|track| !track.offline).map(LocalTrack::song).collect()
}

fn album_label(t: &LocalTrack) -> &str {
    if t.album.trim().is_empty() { crate::i18n::tr_str("Singles & Unknown Album") } else { t.album.as_str() }
}

fn artist_label(t: &LocalTrack) -> &str {
    if t.artist.trim().is_empty() { crate::i18n::tr_str("Unknown Artist") } else { t.artist.as_str() }
}

fn folder_display_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn parent_folder_name(path: &str) -> String {
    Path::new(path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("Local file")
        .to_string()
}

fn song_count(n: usize) -> String {
    count_label(n, "song", "songs")
}

pub(crate) fn count_label(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 { format!("1 {}", crate::i18n::tr_exact(singular).unwrap_or(singular)) } else { format!("{n} {}", crate::i18n::tr_exact(plural).unwrap_or(plural)) }
}

fn format_duration(secs: i64) -> String {
    if secs <= 0 {
        return "—".to_string();
    }
    let m = secs / 60;
    let s = secs % 60;
    format!("{m}:{s:02}")
}
