// the sheet that brings a playlist over: paste a link or choose a file, look it over, watch it fill, then sort out what wasn't found

use super::settings::{action_pill, toggle_row};
use super::settings_prefs::{pref_bool, set_pref};
use super::sheet::{centred, fit, panel, scrim, PAD, WIDTH};
use super::Shell;
use crate::gfx::{Color, Scene, TextSystem};
use crate::importing::{can_import, songs, CAN_SIGN_IN, ImportAsk, ImportNews};
use crate::pages::Covers;
use crate::theme::{bold, font, ACCENT, ACCENT_INK, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Ui};
use crate::widgets::{bounce, go, heading, icon_button, line, list_row, text_field, TextFieldOpts};
use mochy_core::importer::{ImportedPlaylist, ImportedTrack};
use mochy_core::library::imports::{Import, LIKED};
use mochy_core::youtube::models::{PlaylistItem, SongItem};
use std::collections::HashSet;

// a list on a sheet scrolls once it's this tall
const LIST: f32 = 320.0;
const COVER: f32 = 52.0;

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

    pub fn close(&mut self) {
        self.open = false;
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
    go(ui, id(key), label, strong && ready).grow(1.0).opacity(if ready { 1.0 } else { 0.5 })
}

// a picture, or a music note until it lands
fn cover<'a>(covers: &mut Covers<'_>, url: Option<&str>, size: f32, radius: f32) -> El<'a> {
    let tile = div().size(size, size).no_shrink().radius(radius).bg(LINE).clip();
    match url.filter(|u| !u.is_empty()).and_then(|u| covers.get(u, size, size)) {
        Some(picture) => tile.child(image(picture).size(size, size)),
        None => tile.center().child(icon("music", size * 0.4, TEXT_SECONDARY)),
    }
}

fn note<'a>(words: impl crate::ui::IntoText<'a>) -> El<'a> {
    text(words, font(15.0, TEXT_SECONDARY)).no_shrink()
}

fn two_lines<'a>(title: String, below: String) -> El<'a> {
    let below = (!below.is_empty()).then(|| text(below, font(14.5, TEXT_SECONDARY).lines(1)));
    col().grow(1.0).min_w(0.0).gap(1.0).child(text(title, bold(16.0, TEXT).lines(1))).child_opt(below)
}

// a list that scrolls inside the sheet once there's a lot of it
fn list<'a>(ui: &Ui, me: crate::ui::Id, rows: Vec<El<'a>>) -> El<'a> {
    let inside = crate::ui::sub(me, 7);
    let tall = ui.rect(inside).map_or(LIST, |r| r.h).min(LIST);
    col().scroll_y(me).w_full().h(tall).no_shrink().child(col().id(inside).w_full().no_shrink().children(rows))
}

fn song_line<'a>(ui: &mut Ui, me: crate::ui::Id, art: El<'a>, words: El<'a>, right: Option<El<'a>>) -> El<'a> {
    let press = bounce(ui, me, 1.0, 0.985);
    col().id(me).w_full().no_shrink().child(row().w_full().h(66.0).gap(14.0).scale(press).child(art).child(words).child_opt(right)).child(line())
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
    let stage = std::mem::take(&mut shell.import_sheet.stage);
    let (title, body, next) = match stage {
        Stage::Start => start(shell, ui),
        Stage::Looking => ("Import a playlist", row().w_full().h(180.0).center().child(note("Looking for the songs...")), Stage::Looking),
        Stage::Account(all, picked) => account(shell, ui, all, picked, scale),
        Stage::Preview(found) => preview(shell, ui, found, scale),
        Stage::Import(import) => progress(shell, ui, import),
        Stage::Pick { import, track, found } => pick(shell, ui, import, track, found, scale),
    };
    let first = matches!(next, Stage::Start);
    // a click that backed out or closed the sheet above already set the stage it wants
    shell.import_sheet.stage = next;

    let mut head = row().h(44.0).gap(6.0).no_shrink().margin(-8.0, -10.0, 0.0, if first { 0.0 } else { -10.0 });
    if !first {
        head = head.child(icon_button(ui, id("im-back"), "arrowLeft", (22.0, 22.0), 44.0, 1.0));
    }
    let head = head.child(text(title, crate::theme::title(19.0, TEXT).lines(1)).grow(1.0).min_w(0.0)).child(icon_button(ui, id("im-close"), "close", (20.0, 20.0), 44.0, 1.0));
    let whole = col().id(id("im-body")).w_full().no_shrink().gap(12.0).child(head).child(body);
    let tall = fit(ui, id("im-body"), open, 480.0) + PAD * 2.0;
    let rect = centred(shell, ui, w, h, WIDTH, tall);
    let inner = col().scroll_y(id("im-scroll")).no_scrollbar().w_full().grow(1.0).min_h(0.0).child(whole);
    ui.render(scene, text_system, panel(shell, id("im-panel"), open, rect, PAD).child(inner), rect);
}

type Step<'a> = (&'static str, El<'a>, Stage);

fn start<'a>(shell: &mut Shell, ui: &mut Ui) -> Step<'a> {
    let mut next = Stage::Start;
    let opts = TextFieldOpts { placeholder: "Paste a link to a playlist", max_len: 400, icon: Some("link"), clearable: true, ..TextFieldOpts::default() };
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
    let mut body = col().w_full().no_shrink().gap(12.0).child(field.no_shrink());
    if let Some(trouble) = &shell.import_sheet.trouble {
        body = body.child(text(crate::i18n::tr(trouble.clone().into()), font(15.0, Color::hex(0xff8a80))));
    }
    body = body
        .child(row().w_full().child(button(ui, "im-find", "Find the songs", true, ready)))
        .child(note("From Spotify, Apple Music, Deezer, Tidal, SoundCloud or YouTube. The playlist has to be public. No sign-in needed."))
        .child(heading("Other ways").margin(14.0, 0.0, -6.0, 0.0))
        .child(col().w_full().no_shrink()
            .child(list_row(ui, id("im-file"), Some("folder"), "Choose a CSV file", Some(crate::i18n::tr_str("For liked songs, private playlists and ones with more than 100 songs. Make the file with Exportify or TuneMyMusic.").into()), None))
            .child_if(CAN_SIGN_IN, || list_row(ui, id("im-account"), Some("profile"), "Your YouTube Music account", Some(crate::i18n::tr_str("Sign in on Google's own page").into()), None)));

    let open: Vec<(usize, Import)> = shell.import_sheet.imports.iter().filter(|i| !i.left.is_empty() || !i.missing.is_empty()).rev().cloned().enumerate().collect();
    if !open.is_empty() {
        let mut rows = Vec::new();
        for (at, import) in open {
            let me = id_at("im-open-row", at);
            if ui.clicked(me) {
                next = Stage::Import(import.id.clone());
            }
            let state = if import.left.is_empty() { format!("{} not found", import.missing.len()) } else { format!("{} of {} done", import.total() - import.left.len(), import.total()) };
            rows.push(list_row(ui, me, Some("clock"), import.name, Some(crate::i18n::tr(state.into())), Some(icon("chevron", 16.0, TEXT_SECONDARY))));
        }
        body = body.child(heading("Not finished").margin(14.0, 0.0, -6.0, 0.0)).child(col().w_full().no_shrink().children(rows));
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
    let mut rows = Vec::new();
    let mut covers = shell.covers(scale);
    for (at, playlist) in all.iter().enumerate() {
        let me = id_at("im-mine", at);
        if ui.clicked(me) && !picked.remove(&at) {
            picked.insert(at);
        }
        let on = ui.flag(crate::ui::sub(me, 3), picked.contains(&at), 0.2);
        let art = cover(&mut covers, playlist.thumbnail.as_deref(), COVER, 8.0);
        let tick = row().size(26.0, 26.0).radius(13.0).center().no_shrink().stroke(1.5, ACCENT.with_alpha(0.5 + 0.5 * on)).bg(ACCENT.with_alpha(on)).child_if(on > 0.5, || icon("check", 15.0, ACCENT_INK));
        rows.push(song_line(ui, me, art, two_lines(playlist.title.clone(), playlist.song_count_text.clone().unwrap_or_default()), Some(tick)));
    }
    drop(covers);
    let ready = !picked.is_empty();
    let buttons = row().w_full().gap(10.0).child(button(ui, "im-signout", "Sign out", false, true)).child(button(ui, "im-bring", "Bring them over", true, ready));
    ("Your YouTube Music", col().w_full().no_shrink().gap(12.0).child(list(ui, id("im-account-list"), rows)).child(send).child(buttons), Stage::Account(all, picked))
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
    let mut rows = Vec::new();
    let mut covers = shell.covers(scale);
    for playlist in &found {
        let art = cover(&mut covers, playlist.cover.as_deref(), COVER, 8.0);
        rows.push(row().w_full().h(66.0).no_shrink().gap(14.0).child(art).child(two_lines(playlist.name.clone(), songs(playlist.tracks.len()))));
        if let Some(cut) = cut_short(playlist) {
            rows.push(note(cut));
        }
    }
    drop(covers);
    let buttons = if known {
        row().w_full().gap(10.0).child(button(ui, "im-start", "Make a copy", false, true)).child(button(ui, "im-update", "Update it", true, true))
    } else {
        row().w_full().child(button(ui, "im-start", "Import", true, true))
    };
    let body = col().w_full().no_shrink().gap(12.0).child(list(ui, id("im-found"), rows));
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
    let part = ui.anim(id("im-part"), handled as f32 / total as f32, 0.4, crate::ui::Curve::Ios);
    let bar = div().w_full().h(2.0).no_shrink().bg(LINE).child(div().w_pct(part).h(2.0).bg(ACCENT));
    let place = if import.id == LIKED { "your liked songs" } else { "the playlist" };
    let count = row().align_end().gap(10.0).no_shrink().child(text_raw(import.added().to_string(), crate::theme::title(44.0, TEXT))).child(text(crate::i18n::tr(format!("of {} songs found", import.total()).into()).into_owned(), font(16.0, TEXT_SECONDARY)).margin(0.0, 0.0, 7.0, 0.0));
    let mut body = col().w_full().no_shrink().gap(12.0).child(text_raw(import.name.clone(), bold(17.0, TEXT).lines(1))).child(count).child(bar).child(note(format!("{handled} of {} checked, {} added to {place}", import.total(), import.added())));
    if !import.left.is_empty() {
        body = body.child(row().w_full().child(if working { button(ui, "im-stop", "Stop", false, true) } else { button(ui, "im-resume", "Continue", true, true) }));
    }
    if !import.missing.is_empty() {
        let mut rows = Vec::new();
        for (at, track) in import.missing.iter().enumerate() {
            let (find, skip) = (id_at("im-pick", at), id_at("im-skip", at));
            if ui.clicked(find) {
                shell.backend.import(ImportAsk::Candidates(track.clone()));
                next = Stage::Pick { import: id_of.clone(), track: track.clone(), found: None };
            }
            if ui.clicked(skip) {
                shell.backend.import(ImportAsk::Settle { id: id_of.clone(), track: track.clone(), song: None });
            }
            rows.push(col().w_full().no_shrink().child(row().w_full().h(68.0).gap(8.0).child(two_lines(track.title.clone(), track.artist.clone())).child(action_pill(ui, skip, "Skip", false, false)).child(action_pill(ui, find, "Find", false, true))).child(line()));
        }
        body = body.child(heading("Not found").margin(14.0, 0.0, -6.0, 0.0)).child(list(ui, id("im-missing"), rows));
    } else if import.left.is_empty() {
        body = body.child(note("Every song is in."));
    }
    ("Import", body, next)
}

fn pick<'a>(shell: &mut Shell, ui: &mut Ui, import: String, track: ImportedTrack, found: Option<Result<Vec<SongItem>, String>>, scale: f32) -> Step<'a> {
    let wanted = two_lines(track.title.clone(), track.artist.clone()).grow(0.0);
    let mut body = col().w_full().no_shrink().gap(12.0).child(wanted);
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
            let mut rows = Vec::new();
            let mut covers = shell.covers(scale);
            for (at, song) in list.iter().enumerate() {
                let me = id_at("im-choice", at);
                let art = cover(&mut covers, Some(&song.thumbnail), COVER, 8.0);
                let length = song.duration.map(|s| format!(" · {}:{:02}", s / 60, s % 60)).unwrap_or_default();
                rows.push(song_line(ui, me, art, two_lines(song.title.clone(), format!("{}{length}", song.artist_names())), None));
            }
            drop(covers);
            body = body.child(self::list(ui, id("im-choices"), rows));
        }
    }
    ("Pick a match", body, Stage::Pick { import, track, found })
}
