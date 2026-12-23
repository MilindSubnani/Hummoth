// the sheet that brings a playlist over: paste a link or choose a file, look it over, watch it fill, then sort out what wasn't found

use super::settings::toggle_row;
use super::settings_prefs::{blur_enabled, pref_bool, set_pref};
use super::sheet::{panel, scrim, TILE};
use super::Shell;
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::importing::{can_import, songs, CAN_SIGN_IN, ImportAsk, ImportNews};
use crate::pages::Covers;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, El, Ui};
use crate::widgets::{bounce, hover, text_field, TextFieldOpts};
use mochy_core::importer::{ImportedPlaylist, ImportedTrack};
use mochy_core::library::imports::{Import, LIKED};
use mochy_core::youtube::models::{PlaylistItem, SongItem};
use std::collections::HashSet;

const WIDTH: f32 = 460.0;
const HEIGHT: f32 = 560.0;
// the steps without a list
const SHORT: f32 = if CAN_SIGN_IN { 450.0 } else { 390.0 };
const PAD: f32 = 20.0;
const BUTTON_H: f32 = 44.0;
const COVER: f32 = 56.0;

#[derive(Default)]
enum Stage {
    #[default]
    Start,
    Looking,
    // what's in the account, and which of it is picked
    Account(Vec<PlaylistItem>, HashSet<usize>),
    Preview(Vec<ImportedPlaylist>),
    // one import's progress and the songs it couldn't find
    Import(String),
    // choosing a match for one of those, with none while the search runs
    Pick { import: String, track: ImportedTrack, found: Option<Result<Vec<SongItem>, String>> },
}

#[derive(Default)]
pub(crate) struct ImportSheet {
    open: bool,
    link: String,
    trouble: Option<String>,
    stage: Stage,
    imports: Vec<Import>,
    working: Option<String>,
}

impl ImportSheet {
    pub fn is_open(&self) -> bool {
        self.open
    }

    // one step back, and out from the first
    pub fn back(&mut self) {
        self.trouble = None;
        self.stage = match std::mem::take(&mut self.stage) {
            Stage::Pick { import, .. } => Stage::Import(import),
            Stage::Start => {
                self.open = false;
                Stage::Start
            }
            _ => Stage::Start,
        };
    }

    pub fn accept(&mut self, news: ImportNews) -> Option<String> {
        match news {
            ImportNews::Account(all) if matches!(self.stage, Stage::Looking) => {
                let picked = (0..all.len()).collect();
                self.stage = Stage::Account(all, picked);
            }
            ImportNews::Found(found) if matches!(self.stage, Stage::Looking) => self.stage = Stage::Preview(found),
            ImportNews::Trouble(trouble) if matches!(self.stage, Stage::Looking) => {
                self.trouble = Some(trouble);
                self.stage = Stage::Start;
            }
            ImportNews::NoFile if matches!(self.stage, Stage::Looking) => self.stage = Stage::Start,
            // an answer to something that was backed out of
            ImportNews::Account(_) | ImportNews::Found(_) | ImportNews::Trouble(_) | ImportNews::NoFile => {}
            ImportNews::List { imports, working } => {
                self.imports = imports;
                self.working = working;
            }
            ImportNews::Candidates { track, songs } => {
                if let Stage::Pick { track: wanted, found, .. } = &mut self.stage {
                    if *wanted == track {
                        *found = Some(songs);
                    }
                }
            }
            ImportNews::Ended(note) => return Some(note),
        }
        None
    }

    fn known(&self, playlist: &ImportedPlaylist) -> bool {
        !playlist.liked && self.imports.iter().any(|i| i.source == playlist.source)
    }
}

pub(super) fn open(shell: &mut Shell) {
    shell.sheet.close();
    shell.backend.import(ImportAsk::List);
    let sheet = &mut shell.import_sheet;
    sheet.open = true;
    sheet.trouble = None;
    // a sheet opened during an import goes straight to it
    sheet.stage = sheet.working.clone().map_or(Stage::Start, Stage::Import);
}

// pictures of every step for the snapshot mode, with stand-in songs
pub(super) fn open_sample(shell: &mut Shell, stage: &str) {
    let track = |title: &str, artist: &str| ImportedTrack { title: title.into(), artist: artist.into(), ..Default::default() };
    let playlist = ImportedPlaylist { name: "Late night drive".into(), source: "spotify:playlist:x".into(), tracks: (0..100).map(|i| track(&format!("Song {i}"), "Band")).collect(), capped: true, ..Default::default() };
    let missing = vec![track("Moonlit Harbour", "The Paper Lanterns"), track("Untitled Demo", "")];
    let import = Import { id: "x".into(), name: playlist.name.clone(), source: playlist.source.clone(), left: playlist.tracks[..38].to_vec(), missing: missing.clone(), done: playlist.tracks[38..].iter().map(ImportedTrack::key).collect() };
    let sheet = &mut shell.import_sheet;
    sheet.open = true;
    sheet.imports = vec![import];
    sheet.stage = match stage {
        "preview" => Stage::Preview(vec![playlist]),
        "account" => {
            let mine = |name: &str, count: &str| PlaylistItem { id: name.into(), title: name.into(), author: None, song_count_text: Some(count.into()), thumbnail: None };
            Stage::Account(vec![mine("Liked Music", ""), mine("Morning coffee", "42 songs"), mine("Running", "120 songs")], HashSet::from([0, 2]))
        }
        "running" => {
            sheet.working = Some("x".into());
            Stage::Import("x".into())
        }
        "missing" => {
            sheet.imports[0].left.clear();
            Stage::Import("x".into())
        }
        "pick" => Stage::Pick { import: "x".into(), track: missing[0].clone(), found: Some(Ok(sample_songs())) },
        _ => Stage::Start,
    };
}

fn sample_songs() -> Vec<SongItem> {
    let song = |title: &str, artist: &str, seconds| SongItem {
        id: title.into(),
        title: title.into(),
        artists: vec![mochy_core::youtube::models::ArtistRef { name: artist.into(), id: None }],
        album: None,
        duration: Some(seconds),
        thumbnail: String::new(),
        explicit: false,
        music_video_type: None,
        source: None,
    };
    vec![song("Moonlit Harbor", "Paper Lanterns", 214), song("Moonlit Harbour (Live)", "The Paper Lanterns", 305), song("Harbour Lights", "North Pier", 187)]
}

fn button<'a>(ui: &mut Ui, key: &'static str, label: &'static str, strong: bool, ready: bool) -> El<'a> {
    let me = id(key);
    let lit = if ready { hover(ui, me) } else { 0.0 };
    let press = bounce(ui, me, 1.0, 0.97);
    let (bg, fg) = match (ready, strong) {
        (false, _) => (TILE, Color::WHITE.with_alpha(0.4)),
        (true, true) => (Color::WHITE.with_alpha(0.9 + 0.1 * lit), Color::BLACK),
        (true, false) => (Color::WHITE.with_alpha(0.1 + 0.06 * lit), TEXT),
    };
    row().id(me).h(BUTTON_H).grow(1.0).px(16.0).radius(BUTTON_H / 2.0).center().bg(bg).scale(press).child(text(label, bold(14.0, fg)))
}

fn pill<'a>(ui: &mut Ui, me: crate::ui::Id, label: &'static str) -> El<'a> {
    let lit = hover(ui, me);
    row().id(me).h(32.0).px(14.0).radius(16.0).center().no_shrink().bg(Color::WHITE.with_alpha(0.1 + 0.08 * lit)).child(text(label, bold(12.5, TEXT)))
}

// a picture, or a music note until it lands
fn cover<'a>(covers: &mut Covers<'_>, url: Option<&str>, size: f32, radius: f32) -> El<'a> {
    let tile = div().size(size, size).no_shrink().radius(radius).bg(TILE).clip();
    match url.filter(|u| !u.is_empty()).and_then(|u| covers.get(u, size, size)) {
        Some(picture) => tile.child(image(picture).size(size, size)),
        None => tile.center().child(icon("music", size * 0.4, TEXT_SECONDARY)),
    }
}

fn note<'a>(words: impl crate::ui::IntoText<'a>) -> El<'a> {
    text(words, font(12.5, TEXT_SECONDARY))
}

fn two_lines<'a>(title: String, below: String) -> El<'a> {
    let below = (!below.is_empty()).then(|| text(below, font(12.0, TEXT_SECONDARY).lines(1)));
    col().grow(1.0).min_w(0.0).gap(2.0).child(text(title, bold(13.5, TEXT).lines(1))).child_opt(below)
}

fn cut_short(playlist: &ImportedPlaylist) -> Option<String> {
    if playlist.capped {
        return Some(format!("Spotify only shows the first {} songs of a playlist. If yours is longer, use a CSV file for all of it.", playlist.tracks.len()));
    }
    playlist.declared.map(|all| format!("Apple Music only showed {} of {all} songs. Use a CSV file for all of them.", playlist.tracks.len()))
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, scale: f32) {
    let showing = shell.import_sheet.open;
    let open = ui.flag(id("import-sheet"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("im-scrim")) || ui.clicked(id("im-close")) {
        shell.import_sheet.open = false;
    }
    if ui.clicked(id("im-back")) {
        shell.import_sheet.back();
    }
    scrim(ui, scene, text_system, id("im-scrim"), open, w, h);
    let sheet = &shell.import_sheet;
    let unfinished = |i: &Import| !i.left.is_empty() || !i.missing.is_empty();
    let short = match &sheet.stage {
        Stage::Start => !sheet.imports.iter().any(unfinished),
        Stage::Looking => true,
        Stage::Account(..) => false,
        Stage::Preview(found) => found.len() < 3,
        Stage::Import(of) => !sheet.imports.iter().any(|i| i.id == *of && !i.missing.is_empty()),
        Stage::Pick { .. } => false,
    };
    let tall = ui.flag(id("im-tall"), !short, 0.28);
    let (width, height) = (WIDTH.min(w - 24.0), (SHORT + (HEIGHT - SHORT) * tall).min(h - 48.0));
    let stage = std::mem::take(&mut shell.import_sheet.stage);
    let (title, body, next) = match stage {
        Stage::Start => start(shell, ui),
        Stage::Looking => ("Import a playlist", col().grow(1.0).center().child(note("Looking for the songs...")), Stage::Looking),
        Stage::Account(all, picked) => account(shell, ui, all, picked, scale),
        Stage::Preview(found) => preview(shell, ui, found, scale),
        Stage::Import(import) => progress(shell, ui, import),
        Stage::Pick { import, track, found } => pick(shell, ui, import, track, found, scale),
    };
    let first = matches!(next, Stage::Start);
    // a click that backed out or closed the sheet above already set the stage it wants
    shell.import_sheet.stage = next;

    let round = |ui: &mut Ui, key: &'static str, shape: &'static str| {
        let lit = hover(ui, id(key));
        row().id(id(key)).size(32.0, 32.0).radius(16.0).center().no_shrink().bg(Color::WHITE.with_alpha(0.08 + 0.08 * lit)).child(icon(shape, 13.0, TEXT))
    };
    let mut head = row().w_full().gap(10.0).align_center();
    if !first {
        head = head.child(round(ui, "im-back", "arrowLeft"));
    }
    let head = head.child(text(title, bold(17.0, TEXT).lines(1)).grow(1.0).min_w(0.0)).child(round(ui, "im-close", "close"));
    let rect = Rect::new((w - width) * 0.5, (h - height) * 0.5, width, height);
    let whole = col().w_full().h_full().gap(16.0).child(head).child(body);
    ui.render(scene, text_system, panel(id("im-panel"), open, 0.0, width, height, PAD, blur_enabled(&shell.settings)).child(whole), rect);
}

type Step<'a> = (&'static str, El<'a>, Stage);

fn start<'a>(shell: &mut Shell, ui: &mut Ui) -> Step<'a> {
    let mut next = Stage::Start;
    let opts = TextFieldOpts { placeholder: "Paste a link to a playlist", max_len: 400, height: 46.0, radius: 16.0, icon: Some("link"), clearable: true, ..TextFieldOpts::default() };
    let (field, changed, entered) = text_field(ui, id("im-link"), &mut shell.import_sheet.link, opts);
    if changed {
        shell.import_sheet.trouble = None;
    }
    let ready = !shell.import_sheet.link.trim().is_empty();
    if ready && (entered || ui.clicked(id("im-find"))) {
        if can_import(&shell.import_sheet.link) {
            shell.import_sheet.trouble = None;
            shell.backend.import(ImportAsk::Link(shell.import_sheet.link.clone()));
            next = Stage::Looking;
        } else {
            shell.import_sheet.trouble = Some("That isn't a link to a playlist, album or song this can read.".into());
        }
    }
    if CAN_SIGN_IN && ui.clicked(id("im-account")) {
        shell.import_sheet.trouble = None;
        shell.backend.import(ImportAsk::Account);
        next = Stage::Looking;
    }
    if ui.clicked(id("im-file")) {
        shell.import_sheet.trouble = None;
        shell.backend.import(ImportAsk::File);
        next = Stage::Looking;
    }
    let mut body = col().grow(1.0).min_h(0.0).w_full().gap(12.0).child(field.no_shrink());
    if let Some(trouble) = &shell.import_sheet.trouble {
        body = body.child(text(crate::i18n::tr(trouble.clone().into()), font(12.5, Color::hex(0xff9d8a))));
    }
    body = body
        .child(row().w_full().child(button(ui, "im-find", "Find the songs", true, ready)))
        .child(note("Works with Spotify, Apple Music, YouTube Music, Deezer, SoundCloud and Tidal. The playlist has to be public. You don't need to sign in."))
        .child(div().h(6.0))
        .child_if(CAN_SIGN_IN, || row().w_full().child(button(ui, "im-account", "Your YouTube Music account", false, true)))
        .child(row().w_full().child(button(ui, "im-file", "Choose a CSV file", false, true)))
        .child(note("For liked songs, private playlists and ones with more than 100 songs. Make the file with Exportify or TuneMyMusic."));

    let open: Vec<(usize, Import)> = shell.import_sheet.imports.iter().filter(|i| !i.left.is_empty() || !i.missing.is_empty()).rev().cloned().enumerate().collect();
    if !open.is_empty() {
        let mut rows = col().scroll_y(id("im-open")).grow(1.0).min_h(0.0).w_full().gap(8.0);
        for (at, import) in open {
            let me = id_at("im-open-row", at);
            if ui.clicked(me) {
                next = Stage::Import(import.id.clone());
            }
            let state = if import.left.is_empty() { format!("{} not found", import.missing.len()) } else { format!("{} of {} done", import.total() - import.left.len(), import.total()) };
            let lit = hover(ui, me);
            rows = rows.child(
                row().id(me).w_full().no_shrink().p(12.0).gap(10.0).radius(14.0).align_center().bg(TILE.lerp(Color::WHITE.with_alpha(0.14), lit)).child(two_lines(import.name, state)).child(icon("chevron", 12.0, TEXT_SECONDARY)),
            );
        }
        body = body.child(text("Not finished", bold(12.5, TEXT_SECONDARY)).margin(8.0, 0.0, 0.0, 4.0)).child(rows);
    }
    ("Import a playlist", body, next)
}

// everything in someone's youtube music account, with a tick on what comes over
fn account<'a>(shell: &mut Shell, ui: &mut Ui, all: Vec<PlaylistItem>, mut picked: HashSet<usize>, scale: f32) -> Step<'a> {
    if ui.clicked(id("im-signout")) {
        shell.backend.import(ImportAsk::SignOut);
        shell.toast("Signed out of YouTube Music.".into());
        return ("Import a playlist", col(), Stage::Start);
    }
    if ui.clicked(id("im-bring")) && !picked.is_empty() {
        let wanted = all.iter().enumerate().filter(|(i, _)| picked.contains(i)).map(|(_, p)| p.clone()).collect();
        shell.backend.import(ImportAsk::Bring(wanted));
        return ("Import a playlist", col(), Stage::Looking);
    }
    let likes = pref_bool(&shell.settings, &["youtube", "sendLikes"], false);
    let (send, flipped) = toggle_row(ui, id("im-likes"), Some("heart"), "Send my likes to YouTube Music too", likes);
    if flipped {
        set_pref(&mut shell.settings, &["youtube", "sendLikes"], serde_json::json!(!likes));
        shell.backend.update_settings(shell.settings.clone());
    }
    let mut rows = col().scroll_y(id("im-account-list")).grow(1.0).min_h(0.0).w_full().gap(4.0);
    let mut covers = shell.covers(scale);
    for (at, playlist) in all.iter().enumerate() {
        let me = id_at("im-mine", at);
        if ui.clicked(me) && !picked.remove(&at) {
            picked.insert(at);
        }
        let lit = hover(ui, me);
        let on = picked.contains(&at);
        let art = cover(&mut covers, playlist.thumbnail.as_deref(), 44.0, 8.0);
        let tick = row().size(22.0, 22.0).radius(11.0).center().no_shrink().bg(Color::WHITE.with_alpha(if on { 1.0 } else { 0.12 })).child_if(on, || icon("check", 11.0, Color::BLACK));
        rows = rows.child(row().id(me).w_full().no_shrink().p(8.0).gap(12.0).radius(12.0).align_center().bg(Color::WHITE.with_alpha(0.08 * lit)).child(art).child(two_lines(playlist.title.clone(), playlist.song_count_text.clone().unwrap_or_default())).child(tick));
    }
    drop(covers);
    let ready = !picked.is_empty();
    let buttons = row().w_full().gap(10.0).child(button(ui, "im-signout", "Sign out", false, true)).child(button(ui, "im-bring", "Bring them over", true, ready));
    ("Your YouTube Music", col().grow(1.0).min_h(0.0).w_full().gap(12.0).child(rows).child(send).child(buttons), Stage::Account(all, picked))
}

fn preview<'a>(shell: &mut Shell, ui: &mut Ui, found: Vec<ImportedPlaylist>, scale: f32) -> Step<'a> {
    let known = found.iter().any(|p| shell.import_sheet.known(p));
    let update = ui.clicked(id("im-update"));
    if update || ui.clicked(id("im-start")) {
        shell.import_sheet.link.clear();
        shell.backend.import(ImportAsk::Start { playlists: found, update });
        shell.import_sheet.open = false;
        shell.toast("Importing. You can keep listening, and find it under Import.".into());
        return ("Import a playlist", col(), Stage::Start);
    }
    let mut rows = col().scroll_y(id("im-found")).grow(1.0).min_h(0.0).w_full().gap(10.0);
    let mut covers = shell.covers(scale);
    for playlist in &found {
        let art = cover(&mut covers, playlist.cover.as_deref(), COVER, 10.0);
        rows = rows.child(row().w_full().no_shrink().gap(12.0).align_center().child(art).child(two_lines(playlist.name.clone(), songs(playlist.tracks.len()))));
        if let Some(cut) = cut_short(playlist) {
            rows = rows.child(note(cut));
        }
    }
    drop(covers);
    let buttons = if known {
        row().w_full().gap(10.0).child(button(ui, "im-start", "Make a copy", false, true)).child(button(ui, "im-update", "Update it", true, true))
    } else {
        row().w_full().child(button(ui, "im-start", "Import", true, true))
    };
    let body = col().grow(1.0).min_h(0.0).w_full().gap(12.0).child(rows);
    let body = if known { body.child(note("You imported this before. An update adds the new songs and keeps everything you have.")) } else { body };
    ("Is this the one?", body.child(buttons), Stage::Preview(found))
}

fn progress<'a>(shell: &mut Shell, ui: &mut Ui, id_of: String) -> Step<'a> {
    let Some(import) = shell.import_sheet.imports.iter().find(|i| i.id == id_of).cloned() else { return ("Import a playlist", col(), Stage::Start) };
    let mut next = Stage::Import(id_of.clone());
    let working = shell.import_sheet.working.as_ref() == Some(&id_of);
    if ui.clicked(id("im-stop")) {
        shell.backend.import(ImportAsk::Stop);
    }
    if ui.clicked(id("im-resume")) {
        shell.backend.import(ImportAsk::Resume(id_of.clone()));
    }
    let (total, handled) = (import.total().max(1), import.total() - import.left.len());
    let bar = div().w_full().h(6.0).radius(3.0).no_shrink().clip().bg(Color::WHITE.with_alpha(0.14)).child(div().w_pct(handled as f32 / total as f32).h(6.0).radius(3.0).bg(Color::WHITE));
    let place = if import.id == LIKED { "your liked songs" } else { "the playlist" };
    let mut body = col().grow(1.0).min_h(0.0).w_full().gap(12.0).child(text(import.name.clone(), bold(15.0, TEXT).lines(1))).child(bar).child(note(format!("{handled} of {} checked, {} added to {place}", import.total(), import.added())));
    if !import.left.is_empty() {
        body = body.child(row().w_full().child(if working { button(ui, "im-stop", "Stop", false, true) } else { button(ui, "im-resume", "Continue", true, true) }));
    }
    if !import.missing.is_empty() {
        let mut rows = col().scroll_y(id("im-missing")).grow(1.0).min_h(0.0).w_full().gap(8.0);
        for (at, track) in import.missing.iter().enumerate() {
            let (find, skip) = (id_at("im-pick", at), id_at("im-skip", at));
            if ui.clicked(find) {
                shell.backend.import(ImportAsk::Candidates(track.clone()));
                next = Stage::Pick { import: id_of.clone(), track: track.clone(), found: None };
            }
            if ui.clicked(skip) {
                shell.backend.import(ImportAsk::Settle { id: id_of.clone(), track: track.clone(), song: None });
            }
            rows = rows.child(row().w_full().no_shrink().p(10.0).gap(8.0).radius(14.0).align_center().bg(TILE).child(two_lines(track.title.clone(), track.artist.clone())).child(pill(ui, skip, "Skip")).child(pill(ui, find, "Find")));
        }
        body = body.child(text("Not found", bold(12.5, TEXT_SECONDARY)).margin(6.0, 0.0, 0.0, 4.0)).child(rows);
    } else if import.left.is_empty() {
        body = body.child(note("Every song is in."));
    }
    ("Import", body, next)
}

fn pick<'a>(shell: &mut Shell, ui: &mut Ui, import: String, track: ImportedTrack, found: Option<Result<Vec<SongItem>, String>>, scale: f32) -> Step<'a> {
    let wanted = two_lines(track.title.clone(), track.artist.clone()).grow(0.0);
    let mut body = col().grow(1.0).min_h(0.0).w_full().gap(12.0).child(wanted);
    match &found {
        None => body = body.child(note("Searching...")),
        Some(Err(trouble)) => body = body.child(note(crate::i18n::tr(trouble.clone().into()))),
        Some(Ok(list)) if list.is_empty() => body = body.child(note("YouTube Music doesn't have anything close to this song.")),
        Some(Ok(list)) => {
            let picked = (0..list.len()).find(|i| ui.clicked(id_at("im-choice", *i)));
            if let Some(song) = picked.and_then(|i| list.get(i)).cloned() {
                shell.backend.import(ImportAsk::Settle { id: import.clone(), track, song: Some(song) });
                return ("Import", col(), Stage::Import(import));
            }
            let mut rows = col().scroll_y(id("im-choices")).grow(1.0).min_h(0.0).w_full().gap(4.0);
            let mut covers = shell.covers(scale);
            for (at, song) in list.iter().enumerate() {
                let me = id_at("im-choice", at);
                let lit = hover(ui, me);
                let art = cover(&mut covers, Some(&song.thumbnail), 44.0, 8.0);
                let length = song.duration.map(|s| format!(" · {}:{:02}", s / 60, s % 60)).unwrap_or_default();
                rows = rows.child(row().id(me).w_full().no_shrink().p(8.0).gap(12.0).radius(12.0).align_center().bg(Color::WHITE.with_alpha(0.08 * lit)).child(art).child(two_lines(song.title.clone(), format!("{}{length}", song.artist_names()))));
            }
            body = body.child(rows);
        }
    }
    ("Pick a match", body, Stage::Pick { import, track, found })
}
