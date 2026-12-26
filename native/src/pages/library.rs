// the library: the ways into it, then its playlists, loved songs, best bits, what played lately and what other devices share

use super::artwork::{self, Art, CoverChoice, CoverStyle, Shape};
use super::shelves::{song_row, Frame};
use super::{Covers, Opened};
use crate::backend::{Backend, CollectionId, PlaylistEdit, LOCAL_LIKED_ID};
use crate::gfx::Color;
use crate::shell::bits::Bit;
use crate::theme::{bold, font, title, ACCENT, HOVER, LIFT, LINE, PANEL, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, sub, text, text_raw, Curve, El, Id, Ui};
use crate::widgets::{bounce, filter_capsule, go_with, hover, icon_button, list_row};
use mochy_core::library::{LibrarySnapshot, PlaylistSummary};
use mochy_core::youtube::models::{PlaylistItem, SongItem, YTItem};

const TILE_GAP: f32 = 18.0;

// the cover picker's sheet
const PREVIEW_SIZE: f32 = 134.0;
const PREVIEW_GAP: f32 = 14.0;
const PICKER_PAD: f32 = 24.0;
const PICKER_W: f32 = PICKER_PAD * 2.0 + PREVIEW_SIZE * 2.0 + PREVIEW_GAP;

// turns a stored playlist cover value into a drawn style or a picked file path
pub fn parse_cover_choice(raw: Option<&str>) -> Option<CoverChoice> {
    let value = raw?.trim();
    if value.is_empty() {
        return None;
    }
    match CoverStyle::from_key(value) {
        Some(style) => Some(CoverChoice::Generated(style)),
        None => Some(CoverChoice::Picked(value.to_string())),
    }
}

// what clicking inside the library page asked the shell to do
#[derive(Clone, Debug)]
pub enum LibraryAction {
    None,
    Open(Opened),
    OpenPicker(String),
    ClosePicker,
    SetCover { playlist_id: String, cover: Option<String> },
    PickPicture { playlist_id: String },
    Filter(usize),
    Play(Vec<SongItem>, usize),
    // a right click on a song or a playlist, for its sheet
    Menu(YTItem),
    // the new playlist tile, which opens the playlist sheet
    NewPlaylist,
    // brings one over from another service
    Import,
    // the best bits from this one on, and one of them let go
    PlayBits(usize),
    ForgetBit(usize),
    TogglePin(String),
    Delete(String),
}

// the words along the top
pub const FILTERS: [&str; 5] = ["Playlists", "Loved", "Best bits", "Played lately", "From devices"];

#[derive(Default)]
pub struct LibraryPage {
    snapshot: Option<LibrarySnapshot>,
    // parsed once whenever a snapshot lands so every frame borrows from self with no allocation
    choices: Vec<Option<CoverChoice>>,
    device_choices: Vec<Option<CoverChoice>>,
    picker: Option<String>,
    filter: usize,
    // a delete waiting for its second press
    delete_armed: Option<String>,
}

impl LibraryPage {
    pub fn new() -> Self {
        Self::default()
    }

    // replaces the shown library when a fresh snapshot arrives from the backend
    pub fn accept(&mut self, snapshot: LibrarySnapshot) {
        self.choices = snapshot.playlists.iter().map(|p| parse_cover_choice(p.cover.as_deref())).collect();
        self.device_choices = snapshot.device_playlists.iter().map(|p| parse_cover_choice(p.cover.as_deref())).collect();
        if let Some(open_id) = &self.picker {
            if !snapshot.playlists.iter().any(|p| &p.id == open_id) {
                self.picker = None;
            }
        }
        self.snapshot = Some(snapshot);
    }

    pub fn snapshot(&self) -> Option<&LibrarySnapshot> {
        self.snapshot.as_ref()
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_some()
    }

    pub fn close_picker(&mut self) {
        self.picker = None;
    }

    // applies a library action, sending cover updates to the backend and handing back any playlist to open
    pub fn handle(&mut self, action: LibraryAction, backend: &Backend) -> Option<Opened> {
        match action {
            LibraryAction::None | LibraryAction::PlayBits(_) | LibraryAction::ForgetBit(_) => None,
            LibraryAction::Open(opened) => {
                self.picker = None;
                Some(opened)
            }
            LibraryAction::OpenPicker(id) => {
                self.picker = if self.picker.as_deref() == Some(id.as_str()) { None } else { Some(id) };
                None
            }
            LibraryAction::ClosePicker => {
                self.picker = None;
                None
            }
            LibraryAction::SetCover { playlist_id, cover } => {
                self.picker = None;
                backend.set_playlist_cover(playlist_id, cover);
                None
            }
            LibraryAction::PickPicture { playlist_id } => {
                self.picker = None;
                backend.pick_playlist_cover(playlist_id);
                None
            }
            LibraryAction::Filter(i) => {
                self.filter = i.min(FILTERS.len() - 1);
                None
            }
            LibraryAction::TogglePin(id) => {
                self.picker = None;
                backend.playlist(PlaylistEdit::TogglePin(id));
                None
            }
            LibraryAction::Delete(id) => {
                if self.delete_armed.as_deref() == Some(id.as_str()) {
                    self.picker = None;
                    self.delete_armed = None;
                    backend.playlist(PlaylistEdit::Delete(id));
                } else {
                    self.delete_armed = Some(id);
                }
                None
            }
            // playing and the song menu are the shell's to do
            // the shell answers these itself
            LibraryAction::Play(..) | LibraryAction::Menu(_) | LibraryAction::NewPlaylist | LibraryAction::Import => None,
        }
    }

    pub fn view<'a>(&'a mut self, ui: &mut Ui, covers: &mut Covers<'_>, frame: &Frame, bits: &'a [Bit], playing: Option<&str>) -> (El<'a>, LibraryAction) {
        let mut action = LibraryAction::None;
        for i in 0..FILTERS.len() {
            if ui.clicked(id_at("lib-chip", i)) {
                action = LibraryAction::Filter(i);
            }
        }
        if ui.clicked(id("lib-new-header")) {
            action = LibraryAction::NewPlaylist;
        }
        if ui.clicked(id("lib-import")) {
            action = LibraryAction::Import;
        }
        let this: &'a Self = self;
        let width = frame.width - frame.content_x - frame.gutter;
        let wide = frame.width >= 600.0;
        let head = row().w_full().h(48.0).no_shrink().child(text("Library", title(if wide { 38.0 } else { 31.0 }, TEXT)).grow(1.0)).child(icon_button(ui, id("lib-new-header"), "plus", (24.0, 24.0), 44.0, 1.0).margin(0.0, -10.0, 0.0, 0.0));
        let mut page = col().scroll_y(id("library")).no_scrollbar().w_full().h_full().pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
            .child(head)
            .child(ways(ui, wide))
            .child(filter_capsule(ui, "lib-chip", &FILTERS, this.filter).margin(14.0, 0.0, 20.0, 0.0));
        let empty = |words: &'static str| text(words, font(16.0, TEXT_SECONDARY)).max_w(420.0);
        let per_row = ((width + TILE_GAP) / (156.0 + TILE_GAP)).floor().max(2.0);
        let size = ((width - TILE_GAP * (per_row - 1.0)) / per_row).floor();
        let tiles = || row().w_full().wrap().align_start().gap(TILE_GAP);
        let Some(snap) = &this.snapshot else {
            let block = |w: f32, h: f32, r: f32| div().size(w, h).no_shrink().radius(r).bg(LIFT);
            let waiting = (0..6).map(|i| col().w(size).gap(12.0).opacity(1.0 - i as f32 * 0.14).child(block(size, size, crate::theme::cover_corner(8.0))).child(block(size * 0.7, 12.0, 6.0)));
            return (div().w_full().h_full().child(page.child(tiles().children(waiting))), action);
        };
        match this.filter {
            0 => {
                let mut grid = tiles();
                let order = |pinned: bool| snap.playlists.iter().enumerate().filter(move |(_, p)| p.is_pinned == pinned);
                for (i, p) in order(true).chain(order(false)) {
                    grid = grid.child(this.tile(ui, covers, p, i, size, &mut action));
                }
                // a device's playlists the listener chose to keep among their own, still read-only and labelled with the device
                for (i, p) in snap.device_playlists.iter().enumerate().filter(|(_, p)| p.in_my_playlists) {
                    grid = grid.child(device_tile(ui, covers, p, this.device_choices.get(i).and_then(Option::as_ref), i, size, &mut action));
                }
                page = page.child(grid.child(liked_tile(ui, covers, snap, size, &mut action)));
            }
            1 if snap.liked_songs.is_empty() => page = page.child(empty("Songs you love show up here.")),
            1 => {
                if ui.clicked(id("lib-liked-play")) {
                    action = LibraryAction::Play(snap.liked_songs.clone(), 0);
                }
                let play = row().margin(0.0, 0.0, 10.0, 0.0).child(go_with(ui, id("lib-liked-play"), Some("play"), "Play all", true));
                page = page.child(play).child(song_list(ui, covers, &snap.liked_songs, 500, wide, "lib-liked-row", "lib-liked-more", playing, &mut action));
            }
            2 if bits.is_empty() => page = page.child(empty("While a song plays, open More and choose Keep the best bit. The parts you keep play here one after another.")),
            2 => {
                if ui.clicked(id("lib-bits-play")) {
                    action = LibraryAction::PlayBits(0);
                }
                page = page.child(row().margin(0.0, 0.0, 18.0, 0.0).child(go_with(ui, id("lib-bits-play"), Some("play"), "Play all the best bits", true)));
                let mut grid = tiles();
                for (i, bit) in bits.iter().enumerate() {
                    let (me, away) = (id_at("lib-bit", i), id_at("lib-bit-away", i));
                    if ui.clicked(away) {
                        action = LibraryAction::ForgetBit(i);
                    } else if ui.clicked(me) {
                        action = LibraryAction::PlayBits(i);
                    }
                    let art = artwork::artwork(covers, Art::Picture(&bit.song.thumbnail), Shape::Round, size, size).child(corner_button(ui, me, away, "close", false));
                    grid = grid.child(tile_frame(ui, me, size, art, bit.song.title.clone(), bit.span(), false));
                }
                page = page.child(grid);
            }
            3 if snap.recent_songs.is_empty() => page = page.child(empty("What you play shows up here.")),
            3 => page = page.child(song_list(ui, covers, &snap.recent_songs, 200, wide, "lib-history", "lib-history-more", playing, &mut action)),
            _ if snap.device_playlists.is_empty() => page = page.child(empty("Pair your phone in Settings, under Devices, and its playlists show up here.")),
            _ => {
                let mut grid = tiles();
                for (i, p) in snap.device_playlists.iter().enumerate() {
                    grid = grid.child(device_tile(ui, covers, p, this.device_choices.get(i).and_then(Option::as_ref), i, size, &mut action));
                }
                page = page.child(grid);
            }
        }

        let active = this.active_picker();
        let open = ui.flag(id("cover-picker-open"), active.is_some(), 0.2);
        let armed = this.delete_armed.as_deref();
        let overlay = active.map(|(playlist, choice)| cover_picker(ui, covers, playlist, choice, open.max(0.01), armed == Some(playlist.id.as_str()), &mut action));
        (div().w_full().h_full().child(page).child_opt(overlay), action)
    }

    fn tile<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, playlist: &'a PlaylistSummary, i: usize, size: f32, action: &mut LibraryAction) -> El<'a> {
        let choice = self.choices.get(i).and_then(Option::as_ref);
        let open_here = self.picker.as_deref() == Some(playlist.id.as_str());
        playlist_tile(ui, covers, playlist, choice, i, size, open_here, action)
    }

    fn active_picker(&self) -> Option<(&PlaylistSummary, Option<&CoverChoice>)> {
        let target = self.picker.as_deref()?;
        let snap = self.snapshot.as_ref()?;
        let index = snap.playlists.iter().position(|p| p.id == target)?;
        let choice = self.choices.get(index).and_then(Option::as_ref);
        Some((&snap.playlists[index], choice))
    }
}

// what else brings music in, each a line of its own
fn ways<'a>(ui: &mut Ui, wide: bool) -> El<'a> {
    let all = [("library-downloads", "download", "Downloads"), ("library-local", "folder", "On this device"), ("lib-import", "down", "Import"), ("library-together", "artist", "Listen together")];
    let across = if wide { 4 } else { 2 };
    let mut out = col().w_full().margin(14.0, 0.0, 0.0, 0.0);
    for pair in all.chunks(across) {
        let mut line = row().w_full().gap(if wide { 14.0 } else { 22.0 });
        for (me, glyph, name) in pair {
            let me = id(me);
            let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.97));
            line = line.child(
                row().id(me).w(0.0).grow(1.0).min_w(0.0).h(54.0).gap(if wide { 9.0 } else { 12.0 }).scale(press)
                    .child(icon(glyph, 21.0, ACCENT))
                    .child(text(*name, bold(15.0, TEXT.with_alpha(0.86 + 0.14 * lit)).lines(1)).grow(1.0).min_w(0.0))
                    .child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE)),
            );
        }
        out = out.child(line);
    }
    out
}

// a list of songs, two across where there's room
#[allow(clippy::too_many_arguments)]
fn song_list<'a>(ui: &mut Ui, covers: &mut Covers<'_>, songs: &'a [SongItem], max: usize, wide: bool, key: &'static str, more_key: &'static str, playing: Option<&str>, action: &mut LibraryAction) -> El<'a> {
    let mut list = Vec::new();
    for (i, song) in songs.iter().enumerate().take(max) {
        let (me, more) = (id_at(key, i), id_at(more_key, i));
        if ui.clicked(me) {
            *action = LibraryAction::Play(songs.to_vec(), i);
        }
        if ui.context_clicked(me) || ui.clicked(more) {
            *action = LibraryAction::Menu(YTItem::Song(song.clone()));
        }
        let time = song.duration.filter(|&d| d > 0).map(|d| text(format!("{}:{:02}", d / 60, d % 60), font(14.0, TEXT_SECONDARY)));
        list.push(song_row(ui, covers, me, Some(more), song, None, playing == Some(song.id.as_str()), time));
    }
    columns(list, if wide { 2 } else { 1 })
}

// rows dealt out side by side, reading across
pub fn columns<'a>(all: Vec<El<'a>>, across: usize) -> El<'a> {
    if across < 2 {
        return col().w_full().children(all);
    }
    let mut out = col().w_full();
    let mut all = all.into_iter().peekable();
    while all.peek().is_some() {
        let mut line: Vec<El<'a>> = all.by_ref().take(across).map(|el| div().flex_col().w(0.0).grow(1.0).min_w(0.0).child(el)).collect();
        line.resize_with(across, || div().w(0.0).grow(1.0));
        out = out.child(row().w_full().gap(28.0).children(line));
    }
    out
}

// a cover with its name and a quieter line under it, which every tile here is
fn tile_frame<'a>(ui: &mut Ui, me: Id, size: f32, art: El<'a>, name: String, under: String, pinned: bool) -> El<'a> {
    let press = bounce(ui, me, 1.0, 0.97);
    let under = row().gap(6.0).child_if(pinned, || icon("pin", 14.0, ACCENT)).child(text(under, font(14.5, TEXT_SECONDARY).lines(1)));
    col().id(me).w(size).no_shrink().scale(press).child(art).child(col().w_full().h(58.0).pad(13.0, 0.0, 0.0, 0.0).child(text_raw(name, bold(15.5, TEXT).lines(1))).child(under))
}

// the button in a tile's corner, there under the pointer and always on a phone
fn corner_button<'a>(ui: &mut Ui, tile: Id, me: Id, glyph: &'static str, held: bool) -> El<'a> {
    let over = ui.pointer_in(tile) || held || crate::system::MOBILE;
    let shown = ui.anim(sub(me, 2), if over { 1.0 } else { 0.0 }, HOVER, Curve::Ease);
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.05, 0.9);
    row().id(me).absolute(Some(8.0), Some(8.0), None, None).size(36.0, 36.0).radius(18.0).center().bg(Color::BLACK.with_alpha(0.5 + 0.25 * lit)).opacity(shown).scale(press).child(icon(glyph, 17.0, TEXT))
}

fn liked_tile<'a>(ui: &mut Ui, covers: &mut Covers<'_>, snap: &'a LibrarySnapshot, size: f32, action: &mut LibraryAction) -> El<'a> {
    let me = id("lib-liked");
    if ui.context_clicked(me) {
        *action = LibraryAction::Menu(playlist_item(LOCAL_LIKED_ID, "Liked songs"));
    }
    if ui.clicked(me) {
        let cover = snap.liked_songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty());
        *action = LibraryAction::Open(Opened { id: CollectionId::Playlist(LOCAL_LIKED_ID.to_string()), title: "Liked songs".into(), cover });
    }
    let art = artwork::artwork(covers, artwork::liked_art(&snap.liked_songs), Shape::Rounded(crate::theme::cover_corner(8.0)), size, size);
    tile_frame(ui, me, size, art, crate::i18n::tr_str("Liked songs").into(), song_count(snap.liked_songs.len()), false)
}

// a playlist of yours as an item, which is all its sheet needs to know
pub(crate) fn playlist_item(id: &str, name: &str) -> YTItem {
    YTItem::Playlist(PlaylistItem { id: id.to_string(), title: name.to_string(), author: None, song_count_text: None, thumbnail: None })
}

fn opened(playlist: &PlaylistSummary, choice: Option<&CoverChoice>) -> LibraryAction {
    let cover = match choice {
        Some(CoverChoice::Picked(path)) => Some(path.clone()),
        _ => playlist.covers.first().cloned(),
    };
    LibraryAction::Open(Opened { id: CollectionId::Playlist(playlist.id.clone()), title: playlist.name.clone(), cover })
}

#[allow(clippy::too_many_arguments)]
fn playlist_tile<'a>(ui: &mut Ui, covers: &mut Covers<'_>, playlist: &'a PlaylistSummary, choice: Option<&'a CoverChoice>, index: usize, size: f32, picker_here: bool, action: &mut LibraryAction) -> El<'a> {
    let (me, more) = (id_at("lib-playlist", index), id_at("lib-more", index));
    if ui.context_clicked(me) {
        *action = LibraryAction::Menu(playlist_item(&playlist.id, &playlist.name));
    }
    if ui.clicked(more) {
        *action = LibraryAction::OpenPicker(playlist.id.clone());
    } else if ui.clicked(me) {
        *action = opened(playlist, choice);
    }
    let art = artwork::artwork(covers, artwork::summary_art(playlist, choice), Shape::Rounded(crate::theme::cover_corner(8.0)), size, size).child(corner_button(ui, me, more, "more", picker_here));
    tile_frame(ui, me, size, art, playlist.name.clone(), song_count(playlist.song_ids.len()), playlist.is_pinned)
}

fn device_tile<'a>(ui: &mut Ui, covers: &mut Covers<'_>, playlist: &'a PlaylistSummary, choice: Option<&'a CoverChoice>, index: usize, size: f32, action: &mut LibraryAction) -> El<'a> {
    let me = id_at("lib-device-playlist", index);
    if ui.context_clicked(me) {
        *action = LibraryAction::Menu(playlist_item(&playlist.id, &playlist.name));
    }
    if ui.clicked(me) {
        *action = opened(playlist, choice);
    }
    let count = song_count(playlist.song_ids.len());
    let under = playlist.device_name.as_deref().map_or(count.clone(), |device| format!("{device} · {count}"));
    let art = artwork::artwork(covers, artwork::summary_art(playlist, choice), Shape::Rounded(crate::theme::cover_corner(8.0)), size, size);
    tile_frame(ui, me, size, art, playlist.name.clone(), under, false)
}

#[allow(clippy::too_many_arguments)]
fn cover_picker<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    playlist: &'a PlaylistSummary,
    choice: Option<&'a CoverChoice>,
    open: f32,
    delete_armed: bool,
    action: &mut LibraryAction,
) -> El<'a> {
    let pin = id("cover-picker-pin");
    let delete = id("cover-picker-delete");
    if ui.clicked(pin) {
        *action = LibraryAction::TogglePin(playlist.id.clone());
    }
    if ui.clicked(delete) {
        *action = LibraryAction::Delete(playlist.id.clone());
    }
    let scrim = id("cover-picker-scrim");
    let close = id("cover-picker-close");
    let pick_picture = id("cover-picker-file");
    let clear_cover = id("cover-picker-clear");

    if ui.clicked(scrim) || ui.clicked(close) {
        *action = LibraryAction::ClosePicker;
    }
    if ui.clicked(pick_picture) {
        *action = LibraryAction::PickPicture { playlist_id: playlist.id.clone() };
    }
    if ui.clicked(clear_cover) {
        *action = LibraryAction::SetCover { playlist_id: playlist.id.clone(), cover: None };
    }

    let head = row().w_full().h(48.0).no_shrink()
        .child(col().grow(1.0).min_w(0.0).child(text("Playlist cover", title(19.0, TEXT).lines(1))).child(text_raw(playlist.name.as_str(), font(14.5, TEXT_SECONDARY).lines(1))))
        .child(icon_button(ui, close, "close", (18.0, 18.0), 44.0, 1.0).margin(0.0, -12.0, 0.0, 0.0));

    let top_art = playlist.covers.first().map(String::as_str);
    let mut grid = row().wrap().gap(PREVIEW_GAP);
    for (s_idx, style) in CoverStyle::ALL.into_iter().enumerate() {
        let preview_id = id_at("cover-style", s_idx);
        let selected = matches!(choice, Some(CoverChoice::Generated(s)) if *s == style);
        let press = bounce(ui, preview_id, 1.02, 0.96);
        if ui.clicked(preview_id) {
            *action = LibraryAction::SetCover {
                playlist_id: playlist.id.clone(),
                cover: Some(style.key().to_string()),
            };
        }
        let art = Art::Generated { style, title: &playlist.name, seed: &playlist.id, artwork: top_art };
        let preview = artwork::artwork(covers, art, Shape::Rounded(12.0), PREVIEW_SIZE, PREVIEW_SIZE)
            .stroke(if selected { 2.0 } else { 0.0 }, ACCENT);
        grid = grid.child(
            col()
                .id(preview_id)
                .w(PREVIEW_SIZE)
                .gap(5.0)
                .scale(press)
                .child(preview)
                .child(text(style_label(style), bold(14.0, if selected { TEXT } else { TEXT_SECONDARY }).lines(1))),
        );
    }

    let using_picked = matches!(choice, Some(CoverChoice::Picked(_)));
    let using_songs = choice.is_none();
    let tick = |on: bool| on.then(|| icon("check", 18.0, ACCENT));
    let does = col().w_full()
        .child(list_row(ui, pick_picture, Some("album"), "Choose a picture", None, tick(using_picked)))
        .child(list_row(ui, clear_cover, Some("music"), "Use the songs' covers", None, tick(using_songs)))
        .child(list_row(ui, pin, Some("pin"), if playlist.is_pinned { "Unpin" } else { "Pin to the top" }, None, None))
        .child(list_row(ui, delete, Some("trash"), if delete_armed { "Press again to delete" } else { "Delete playlist" }, None, None));

    let panel = col()
        .id(id("cover-picker-panel"))
        .scroll_y(id("cover-picker-scroll"))
        .no_scrollbar()
        .w(PICKER_W)
        .max_h(ui.rect(id("library")).map_or(600.0, |r| r.h * 0.9))
        .p(PICKER_PAD)
        .gap(16.0)
        .radius(26.0)
        .bg(PANEL)
        .shadow(16.0, 60.0, Color::BLACK.with_alpha(0.5))
        .opacity(open)
        .scale(0.96 + 0.04 * open)
        .child(head)
        .child(grid)
        .child(does);
    let cover = || div().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    cover().child(cover().id(scrim).bg(Color::BLACK.with_alpha(0.66 * open))).child(cover().center().child(panel))
}

fn style_label(style: CoverStyle) -> &'static str {
    match style {
        CoverStyle::GradientTop => "Gradient",
        CoverStyle::GradientBottom => "Title below",
        CoverStyle::Bloom => "Bloom",
        CoverStyle::Backdrop => "Backdrop",
    }
}

fn song_count(count: usize) -> String {
    let label: String = match count {
        0 => "No songs yet".into(),
        1 => "1 song".into(),
        n => format!("{n} songs"),
    };
    crate::i18n::tr((label).into()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_cover_parses_styles_and_paths() {
        assert_eq!(parse_cover_choice(None), None);
        assert_eq!(parse_cover_choice(Some("   ")), None);
        assert_eq!(parse_cover_choice(Some("gt")), Some(CoverChoice::Generated(CoverStyle::GradientTop)));
        assert_eq!(parse_cover_choice(Some("bd")), Some(CoverChoice::Generated(CoverStyle::Backdrop)));
        assert_eq!(parse_cover_choice(Some("/covers/img.1.jpg")), Some(CoverChoice::Picked("/covers/img.1.jpg".into())));
    }
}
