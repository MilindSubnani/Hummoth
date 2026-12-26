// the lyrics source picker in the song menu's style, with per-song timing offset, automatic up top, and every source's sync quality

use super::sheet::{centred, panel, plain_row, scrim, PAD, ROW_H, WIDTH};
use super::{LyricsState, Shell};
use crate::backend::LyricsPick;
use crate::gfx::{Scene, TextSystem};
use crate::theme::{bold, font, title, ACCENT, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, icon, id, id_at, row, text, El, Id, Ui};
use crate::widgets::{bounce, hover, word_button};
use mochy_core::lyrics::models::LyricsProvider;

// opens over the player and asks every source what it has for this song, once per song
pub(super) fn open(shell: &mut Shell, anchor: Id) {
    let Some(song) = shell.current.clone() else {
        shell.toast("Play a song to pick where its lyrics come from.".into());
        return;
    };
    shell.lyrics_menu = Some(anchor);
    if shell.lyrics_found.as_ref().is_none_or(|(id, _)| *id != song.id) {
        shell.lyrics_found = Some((song.id.clone(), Vec::new()));
        shell.lyrics_scanning = true;
        shell.backend.lyrics_scan(song);
    }
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    for me in ["fp-lyrics-src", "pane-lyrics-src"] {
        if ui.clicked(id(me)) {
            if shell.lyrics_menu.is_some() {
                shell.lyrics_menu = None;
            } else {
                open(shell, id(me));
            }
        }
    }
    if shell.lyrics_menu.is_none() {
        return;
    }
    if ui.clicked(id("lm-scrim")) {
        shell.lyrics_menu = None;
        return;
    }
    let Some(song) = shell.current.clone() else { return };
    if ui.clicked(id("lm-translate")) {
        let anchor = shell.lyrics_menu.take().unwrap_or(id("fp-lyrics-src"));
        super::sheet::open_translation(shell, anchor);
        return;
    }
    if ui.clicked(id("lm-off-m500")) {
        shell.adjust_lyrics_offset(Some(-500));
        return;
    }
    if ui.clicked(id("lm-off-m100")) {
        shell.adjust_lyrics_offset(Some(-100));
        return;
    }
    if ui.clicked(id("lm-off-reset")) {
        shell.adjust_lyrics_offset(None);
        return;
    }
    if ui.clicked(id("lm-off-p100")) {
        shell.adjust_lyrics_offset(Some(100));
        return;
    }
    if ui.clicked(id("lm-off-p500")) {
        shell.adjust_lyrics_offset(Some(500));
        return;
    }
    if ui.clicked(id("lm-auto")) {
        shell.lyrics_menu = None;
        shell.translated_lyrics = None;
        shell.lyrics = LyricsState::Finding;
        shell.lyrics_source = None;
        shell.backend.lyrics(song, LyricsPick::Auto);
        return;
    }
    if ui.clicked(id("lm-order")) {
        shell.lyrics_menu = None;
        shell.open_settings(Some("advanced"), None);
        return;
    }
    let order = shell.settings.ordered_enabled_providers();
    if let Some(p) = order.iter().enumerate().find(|(i, _)| ui.clicked(id_at("lm-src", *i))).map(|(_, p)| *p) {
        shell.lyrics_menu = None;
        shell.translated_lyrics = None;
        shell.lyrics = LyricsState::Finding;
        shell.lyrics_source = Some(p);
        shell.backend.lyrics(song, LyricsPick::Provider(p));
    }
}

fn format_offset(ms: i32) -> String {
    if ms == 0 {
        "0.0s".into()
    } else {
        format!("{:+.1}s", ms as f32 / 1000.0)
    }
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let open = ui.flag(id("lyrics-menu"), shell.lyrics_menu.is_some(), if shell.lyrics_menu.is_some() { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    scrim(ui, scene, text_system, id("lm-scrim"), open, w, h);

    let order = shell.settings.ordered_enabled_providers();
    let found: Vec<(LyricsProvider, i32)> = shell.lyrics_found.as_ref().filter(|(sid, _)| shell.current.as_ref().is_some_and(|c| c.id == *sid)).map(|(_, f)| f.clone()).unwrap_or_default();
    let scanning = shell.lyrics_scanning;
    let using = match &shell.lyrics {
        LyricsState::Found(l) => l.provider_name.clone(),
        LyricsState::Finding => crate::i18n::tr_str("Looking...").into(),
        _ => crate::i18n::tr_str("None found").into(),
    };
    let mine = shell.song_lyrics_offset_ms();
    let shift = if shell.settings.lyrics_offset_ms != 0 && mine != 0 { format!("{} ({})", format_offset(mine), format_offset(shell.lyrics_offset_ms())) } else { format_offset(mine) };

    let list_h = (order.len() as f32 * ROW_H).min((h * 0.4).max(150.0));
    let ph = PAD * 2.0 + 52.0 + 44.0 * 2.0 + ROW_H * 3.0 + list_h + 24.0;
    let rect = centred(shell, ui, w, h, WIDTH, ph);

    let header = row().h(52.0).gap(12.0).no_shrink().child(text("Lyrics", title(19.0, TEXT)).grow(1.0)).child(text(using, font(14.5, TEXT_SECONDARY).lines(1)));
    let timing = row().h(44.0).no_shrink().justify_between().child(text("Timing", bold(15.5, TEXT))).child(word_button(ui, id("lm-off-reset"), shift, mine != 0));
    let mut steps = row().h(44.0).gap(8.0).no_shrink();
    for (me, label) in [("lm-off-m500", "-0.5s"), ("lm-off-m100", "-0.1s"), ("lm-off-p100", "+0.1s"), ("lm-off-p500", "+0.5s")] {
        steps = steps.child(super::settings::action_pill(ui, id(me), label, false, false).px(0.0).grow(1.0));
    }
    let tick = |on: bool| on.then(|| icon("check", 18.0, ACCENT));
    let auto = plain_row(ui, id("lm-auto"), "sparkles", "Automatic".into(), tick(shell.lyrics_source.is_none()), true);
    let mut list = col().scroll_y(id("lm-list")).no_scrollbar().h(list_h).no_shrink();
    for (i, p) in order.iter().enumerate() {
        let sync = found.iter().find(|(fp, _)| fp == p).map(|(_, s)| *s);
        let badge = match sync {
            Some(3) => "Word by word",
            Some(2) => "Line by line",
            Some(_) => "Plain",
            None if scanning => "...",
            None => "None",
        };
        let right = row().gap(10.0).child(text(badge, font(14.0, if sync.is_some() { TEXT_SECONDARY } else { TEXT_TERTIARY }))).child_opt(tick(shell.lyrics_source == Some(*p)));
        list = list.child(plain_row(ui, id_at("lm-src", i), "lyrics", p.display_name().into(), Some(right), true));
    }
    let translate = plain_row(ui, id("lm-translate"), "swap", "Translate lyrics".into(), None, true);
    let ranking = plain_row(ui, id("lm-order"), "list", "Source order".into(), None, false);

    let body = col().scroll_y(id("lm-scroll")).no_scrollbar().w_full().grow(1.0).min_h(0.0).child(header).child(timing).child(steps).child(auto).child(list).child(translate).child(ranking);
    let sheet = panel(shell, id("lm-panel"), open, rect, PAD).child(body);
    ui.render(scene, text_system, sheet, rect);
}

// the lyrics source's name shown over the words, to press for another one
pub(super) fn chip<'a>(ui: &mut Ui, me: Id, label: String) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.95);
    row()
        .id(me)
        .h(32.0)
        .gap(6.0)
        .scale(press)
        .child(text(label, bold(14.0, TEXT_SECONDARY.lerp(TEXT, lit)).lines(1)).max_w(150.0))
        .child(icon("chevron", 12.0, TEXT_SECONDARY))
}
