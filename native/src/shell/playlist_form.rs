// the phone's create and edit playlist sheet (CreatePlaylistDialog.kt, PlaylistForm.kt), a carousel of covers, then the title and what it's about

use super::sheet::{centred, fit, panel, scrim, PAD, WIDTH};
use super::Shell;
use crate::backend::{CoverPick, PlaylistEdit};
use crate::gfx::{Scene, TextSystem};
use crate::pages::artwork::{self, Art, CoverChoice, CoverStyle, Shape};
use crate::pages::library::parse_cover_choice;
use crate::theme::{font, title, ACCENT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, text, Curve, Ui};
use crate::widgets::{go, hover, icon_button, named, text_field, TextFieldOpts};
use mochy_core::youtube::models::SongItem;
use std::path::PathBuf;

const CARD: f32 = 176.0;
const CARD_GAP: f32 = 14.0;

// the phone's name for a playlist that hasn't got one yet, drawn on the style covers
const UNTITLED: &str = "My playlist";

#[derive(Default)]
pub(crate) struct PlaylistForm {
    open: bool,
    // the playlist being changed, or none while a new one is made
    editing: bool,
    // the playlist's id, picked up front for a new one so its drawn cover looks the same once it's saved
    id: String,
    // the songs a new playlist is made for
    songs: Vec<SongItem>,
    // the cover the drawn styles take their colours from, the top song's
    artwork: Option<String>,
    name: String,
    description: String,
    // which card rests in the middle, your own picture first and then the drawn styles
    card: usize,
    picture: Option<PathBuf>,
    // the picture an edited playlist already has, shown on the first card until another is picked
    existing_picture: Option<String>,
    // an edit keeps the cover it has until a card is picked, so saving never swaps it by accident
    touched: bool,
}

impl PlaylistForm {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    // the picture the file picker came back with, which the first card now shows
    pub fn picked(&mut self, path: PathBuf) {
        if self.open {
            self.picture = Some(path);
            self.card = 0;
            self.touched = true;
        }
    }
}

// a new playlist, made with these songs already in it, opening on the first drawn style like the phone
pub(super) fn open_new(shell: &mut Shell, songs: Vec<SongItem>) {
    shell.sheet.close();
    let artwork = songs.first().map(|s| s.thumbnail.clone()).filter(|t| !t.is_empty());
    shell.playlist_form = PlaylistForm { open: true, id: mochy_core::library::new_playlist_id(), songs, artwork, card: 1, touched: true, ..PlaylistForm::default() };
}

// one of yours, with its name, description and cover as they are now
pub(super) fn open_edit(shell: &mut Shell, playlist_id: &str) {
    let Some(summary) = shell.library.snapshot().and_then(|s| s.playlists.iter().find(|p| p.id == playlist_id)).cloned() else { return };
    shell.sheet.close();
    let (card, existing_picture) = match parse_cover_choice(summary.cover.as_deref()) {
        Some(CoverChoice::Generated(style)) => (CoverStyle::ALL.iter().position(|s| *s == style).map_or(1, |i| i + 1), None),
        Some(CoverChoice::Picked(path)) => (0, Some(path)),
        None => (1, None),
    };
    shell.playlist_form = PlaylistForm {
        open: true,
        editing: true,
        id: summary.id,
        artwork: summary.covers.first().cloned(),
        name: summary.name,
        description: summary.description.unwrap_or_default(),
        card,
        existing_picture,
        ..PlaylistForm::default()
    };
}

// makes or saves the playlist and puts the sheet away
fn submit(shell: &mut Shell) {
    let form = std::mem::take(&mut shell.playlist_form);
    let name = form.name.trim().to_string();
    if name.is_empty() {
        shell.playlist_form = form;
        return;
    }
    let description = Some(form.description.trim().to_string()).filter(|d| !d.is_empty());
    // the picture card with nothing picked leaves the cover to the songs, like the phone
    let cover = match (form.touched, form.card) {
        (false, _) => None,
        (true, 0) => form.picture.map(CoverPick::Picture),
        (true, card) => CoverStyle::ALL.get(card - 1).map(|s| CoverPick::Style(s.key().to_string())),
    };
    let edit = if form.editing {
        PlaylistEdit::Edit { id: form.id, name, description, cover }
    } else {
        if !form.songs.is_empty() {
            let act = super::toast::ToastAct::Playlist(form.id.clone(), name.clone());
            shell.toast_with(format!("{} {name}.", crate::i18n::tr_str("Saved as")), "Open", act);
        }
        PlaylistEdit::Create { id: form.id, name, description, cover, songs: form.songs }
    };
    shell.backend.playlist(edit);
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, scale: f32) {
    let showing = shell.playlist_form.open;
    let open = ui.flag(id("playlist-form"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("pf-scrim")) || ui.clicked(id("pf-close")) {
        shell.playlist_form.open = false;
    }
    let cards = CoverStyle::ALL.len() + 1;
    if let Some(i) = (0..cards).find(|i| ui.clicked(id_at("pf-card", *i))) {
        let form = &shell.playlist_form;
        let has_picture = form.picture.is_some() || form.existing_picture.is_some();
        // the picture card asks for a picture when it has none, or when it's already the one picked
        if i == 0 && (form.card == 0 || !has_picture) {
            shell.backend.pick_picture();
        }
        shell.playlist_form.card = i;
        shell.playlist_form.touched = true;
    }

    let (name_field, _, name_done) = text_field(ui, id("pf-name"), &mut shell.playlist_form.name, TextFieldOpts { placeholder: "Name your playlist", max_len: 60, ..TextFieldOpts::default() });
    let (about_field, _, about_done) = text_field(ui, id("pf-about"), &mut shell.playlist_form.description, TextFieldOpts { placeholder: "What is it about?", max_len: 200, ..TextFieldOpts::default() });
    let ready = !shell.playlist_form.name.trim().is_empty();
    if ready && (name_done || about_done || ui.clicked(id("pf-save"))) {
        submit(shell);
    }

    // everything the cards borrow, copied out so the form can be read while the cards are built
    let form = &shell.playlist_form;
    let named_title = if form.name.trim().is_empty() { UNTITLED.to_string() } else { form.name.trim().to_string() };
    let (seed, artwork_url, card, editing) = (form.id.clone(), form.artwork.clone(), form.card, form.editing);
    let picture = form.picture.as_ref().map(|p| p.to_string_lossy().into_owned()).or_else(|| form.existing_picture.clone());

    scrim(ui, scene, text_system, id("pf-scrim"), open, w, h);
    let tall = fit(ui, id("pf-body"), open, 560.0) + PAD * 2.0;
    let rect = centred(shell, ui, w, h, WIDTH, tall);
    let strip_w = rect.w - PAD * 2.0;
    let slide = ui.anim(id("pf-slide"), strip_w * 0.5 - CARD * 0.5 - card as f32 * (CARD + CARD_GAP), 0.32, Curve::Ios);
    let mut covers = shell.covers(scale);
    let mut strip = row().gap(CARD_GAP).offset(slide, 0.0);
    for i in 0..cards {
        let me = id_at("pf-card", i);
        let lit = hover(ui, me);
        let focus = ui.anim(id_at("pf-card-focus", i), if i == card { 1.0 } else { 0.0 }, 0.28, Curve::Ios);
        let face = match (i, picture.as_deref()) {
            (0, Some(path)) => artwork::artwork(&mut covers, Art::Custom(path), Shape::Rounded(18.0), CARD, CARD),
            (0, None) => col()
                .size(CARD, CARD)
                .radius(18.0)
                .center()
                .gap(10.0)
                .stroke(1.0, LINE)
                .child(icon("plus", 26.0, ACCENT))
                .child(text("Your own picture", font(15.0, TEXT_SECONDARY))),
            (i, _) => artwork::artwork(&mut covers, Art::Generated { style: CoverStyle::ALL[i - 1], title: &named_title, seed: &seed, artwork: artwork_url.as_deref() }, Shape::Rounded(18.0), CARD, CARD),
        };
        strip = strip.child(div().id(me).size(CARD, CARD).no_shrink().scale(0.86 + 0.14 * focus + 0.02 * lit).opacity(0.5 + 0.5 * focus).child(face));
    }
    drop(covers);

    let body = col()
        .id(id("pf-body"))
        .w_full()
        .no_shrink()
        .child(row().h(44.0).justify_between().margin(-8.0, -10.0, 0.0, 0.0).child(text(if editing { "Edit playlist" } else { "New playlist" }, title(19.0, TEXT))).child(icon_button(ui, id("pf-close"), "close", (20.0, 20.0), 44.0, 1.0)))
        .child(div().h(CARD + 8.0).margin(10.0, 0.0, 0.0, 0.0).no_shrink().child(strip))
        .child(named("Name", name_field))
        .child(named("What it's about", about_field))
        .child(go(ui, id("pf-save"), if editing { "Save" } else { "Create playlist" }, ready).w_full().margin(26.0, 0.0, 0.0, 0.0).opacity(if ready { 1.0 } else { 0.5 }));
    let inner = col().scroll_y(id("pf-scroll")).no_scrollbar().w_full().grow(1.0).min_h(0.0).child(body);
    ui.render(scene, text_system, panel(shell, id("pf-panel"), open, rect, PAD).child(inner), rect);
}
