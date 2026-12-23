// what the two small windows show: the playing song with its buttons, and the line being sung

use super::player::{clock, round_button};
use super::settings_prefs::{animations_enabled, set_pref};
use super::{cover_fade, lyrics, LyricsState, Shell, WindowRequest};
use crate::gfx::{Align, Color, Fill, Rect, Scene, TextStyle, TextSystem};
use crate::theme::{bold, cover_corner, font, SURFACE, TEXT};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{col, div, icon, id, row, text, text_raw, El, Id, Ui};
use crate::widgets::hover;
use serde_json::json;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Player,
    Lyrics,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Player => "Hummoth mini player",
            Kind::Lyrics => "Hummoth lyrics",
        }
    }

    // the size it opens at, and the smallest it goes
    pub fn sizes(self) -> ((f32, f32), (f32, f32)) {
        match self {
            Kind::Player => ((360.0, 116.0), (260.0, 92.0)),
            Kind::Lyrics => ((820.0, 132.0), (320.0, 84.0)),
        }
    }
}

// which small windows are wanted
#[derive(Default)]
pub struct Mini {
    player: bool,
    lyrics: bool,
}

impl Mini {
    pub fn wants(&self, kind: Kind) -> bool {
        match kind {
            Kind::Player => self.player,
            Kind::Lyrics => self.lyrics,
        }
    }

    pub fn set(&mut self, kind: Kind, on: bool) {
        match kind {
            Kind::Player => self.player = on,
            Kind::Lyrics => self.lyrics = on,
        }
    }

    pub fn toggle(&mut self, kind: Kind) {
        self.set(kind, !self.wants(kind));
    }
}

// draws one of them and says how long it can rest before the next frame
#[allow(clippy::too_many_arguments)]
pub fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, kind: Kind, see_through: bool, w: f32, h: f32, time: f32) -> Duration {
    clicks(shell, ui, kind);
    match kind {
        Kind::Player => player(shell, ui, scene, text_system, w, h),
        Kind::Lyrics => words(shell, ui, scene, text_system, see_through, w, h, time),
    }
    if ui.input.pointer.is_some() {
        Duration::from_millis(33)
    } else if shell.playing() && matches!(shell.shown_lyrics(), LyricsState::Found(_)) {
        Duration::from_millis(if kind == Kind::Lyrics { 60 } else { 200 })
    } else {
        Duration::from_millis(500)
    }
}

fn clicks(shell: &mut Shell, ui: &mut Ui, kind: Kind) {
    if ui.clicked(id("mini-play")) {
        shell.toggle_play();
    }
    if ui.clicked(id("mini-next")) {
        shell.next();
    }
    if ui.clicked(id("mini-prev")) {
        shell.previous();
    }
    if ui.clicked(id("mini-like")) {
        shell.toggle_like();
    }
    if ui.clicked(id("mini-close")) {
        shell.mini.set(kind, false);
    }
    if ui.clicked(id("mini-open")) {
        shell.window_request = Some(WindowRequest::Show);
    }
    for (name, by) in [("mini-smaller", -0.1), ("mini-bigger", 0.1)] {
        if ui.clicked(id(name)) {
            let size = (super::settings_prefs::pref_f32(&shell.settings, &["mini", "lyricsSize"], 1.0) + by).clamp(0.6, 1.8);
            set_pref(&mut shell.settings, &["mini", "lyricsSize"], json!(size));
            shell.backend.update_settings(shell.settings.clone());
        }
    }
    if ui.released_from(id("mini-seek")) {
        if let Some(at) = ui.scrub_fraction(id("mini-seek")) {
            shell.seek(f64::from(at) * shell.duration());
        }
    }
}

fn dot<'a>(ui: &mut Ui, me: Id, glyph: &'static str, size: f32) -> El<'a> {
    let lit = hover(ui, me);
    row().id(me).size(size, size).radius(size * 0.5).center().no_shrink().bg(Color::BLACK.with_alpha(0.35 + 0.3 * lit)).child(icon(glyph, size * 0.42, Color::WHITE.with_alpha(0.75 + 0.25 * lit)))
}

fn transport<'a>(shell: &Shell, ui: &mut Ui, size: f32) -> El<'a> {
    let (prev, play, next) = (id("mini-prev"), id("mini-play"), id("mini-next"));
    let (back, on) = (ui.clicked(prev), ui.clicked(next));
    let k = size / 40.0;
    let back = skip_glyph(ui, prev, true, back, (20.0 * k, 14.0 * k), Color::WHITE);
    let on = skip_glyph(ui, next, false, on, (20.0 * k, 14.0 * k), Color::WHITE);
    let glyph = play_glyph(ui, play, shell.playing(), (17.0 * k, 20.0 * k), Color::WHITE);
    row().gap(4.0 * k).align_center().no_shrink().child(round_button(ui, prev, back, size * 0.85)).child(round_button(ui, play, glyph, size)).child(round_button(ui, next, on, size * 0.85))
}

// a strip with the cover on its left, or, pulled taller, the cover filling it with everything over its foot
fn player(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let tall = h > w * 0.62;
    let (title, artist, url) = match &shell.current {
        Some(s) => (s.title.clone(), s.artist_names(), shell.backend.downloads.song_cover(s)),
        None => (crate::i18n::tr_str("Nothing playing").to_string(), crate::i18n::tr_str("Pick a song").to_string(), String::new()),
    };
    scene.background = Color::hex(0x151517);
    let (scale, anim) = (scene.scale(), animations_enabled(&shell.settings));
    let art = if tall { w.max(h) } else { h - 24.0 };
    let cover = cover_fade::cover(ui, id("mini-cover"), &url, anim, |u| shell.images.get(&shell.backend, u, art, art, scale));
    let place = if tall { Rect::new((w - art) * 0.5, (h - art) * 0.5, art, art) } else { Rect::new(12.0, 12.0, art, art) };
    let corner = if tall { 0.0 } else { cover_corner(10.0) };
    if cover.gap() > 0.001 {
        scene.fill(place, corner, SURFACE);
    }
    cover.draw(scene, place, corner, 1.0);
    if tall {
        scene.fill(Rect::new(0.0, h * 0.35, w, h * 0.65), 0.0, Fill::Linear { from: (0.0, h * 0.35), to: (0.0, h), start: Color::TRANSPARENT, end: Color::BLACK.with_alpha(0.86) });
    }

    let over = ui.flag(id("mini-over"), ui.input.pointer.is_some(), 0.18);
    let (position, duration) = (shell.position(), shell.duration());
    let along = ui.scrub_fraction(id("mini-seek")).unwrap_or(if duration > 0.0 { (position / duration) as f32 } else { 0.0 });
    let seek = div().id(id("mini-seek")).w_full().h(12.0).child(
        div().absolute(None, Some(0.0), Some(4.5), Some(0.0)).h(3.0).radius(1.5).bg(Color::WHITE.with_alpha(0.2)).clip().child(div().absolute(Some(0.0), None, Some(0.0), Some(0.0)).w_pct(along.clamp(0.0, 1.0)).bg(Color::WHITE)),
    );
    let line = lyrics::sung_text(shell.shown_lyrics(), shell.lyrics_clock()).map(str::to_string).filter(|l| !l.trim().is_empty());
    let under = line.unwrap_or(artist);
    let heart = if shell.current_liked() { "heartFilled" } else { "heart" };
    let like = shell.current.is_some().then(|| {
        let me = id("mini-like");
        let lit = hover(ui, me);
        row().id(me).size(28.0, 28.0).center().no_shrink().child(icon(heart, 15.0, Color::WHITE.with_alpha(0.65 + 0.35 * lit)))
    });
    let body = col()
        .w_full()
        .h_full()
        .gap(3.0)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .align_center()
                .child(col().grow(1.0).min_w(0.0).gap(1.0).child(text_raw(title, bold(14.5, TEXT).lines(1))).child(text_raw(under, font(12.5, Color::WHITE.with_alpha(0.62)).lines(1))))
                .child_opt(like),
        )
        .child(div().grow(1.0))
        .child(
            row()
                .w_full()
                .align_center()
                .justify_between()
                .child(transport(shell, ui, 34.0))
                .child(text(format!("{} / {}", clock(position), clock(duration)), font(11.5, Color::WHITE.with_alpha(0.55)))),
        )
        .child(seek);
    let area = if tall { Rect::new(16.0, h - 112.0, w - 32.0, 104.0) } else { Rect::new(h, 12.0, w - h - 14.0, h - 18.0) };
    ui.render(scene, text_system, body, area);
    // the window's own buttons come up over the cover while the pointer is in
    if over > 0.01 {
        let buttons = row().w_full().h_full().gap(6.0).opacity(over).child(dot(ui, id("mini-close"), "close", 24.0)).child(dot(ui, id("mini-open"), "expand", 24.0));
        ui.render(scene, text_system, buttons, Rect::new(16.0, 16.0, 60.0, 24.0));
    }
}

// the line being sung as big as the window lets it be, with the next one under it
#[allow(clippy::too_many_arguments)]
fn words(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, see_through: bool, w: f32, h: f32, time: f32) {
    let over = ui.flag(id("mini-over"), ui.input.pointer.is_some(), 0.2);
    scene.background = if see_through { Color::TRANSPARENT } else { Color::hex(0x101012) };
    if see_through && over > 0.001 {
        scene.fill(Rect::new(0.0, 0.0, w, h), 18.0, Color::hex(0x101012).with_alpha(0.62 * over));
    }
    let now = shell.lyrics_clock();
    let (line, next) = lyrics::sung_and_next(shell.shown_lyrics(), now);
    let line = line.filter(|l| !l.trim().is_empty()).unwrap_or_else(|| match (&shell.current, shell.shown_lyrics()) {
        (None, _) => crate::i18n::tr_str("Nothing playing").to_string(),
        (Some(s), LyricsState::Found(_)) => format!("{} · {}", s.title, s.artist_names()),
        (Some(_), LyricsState::Finding) => crate::i18n::tr_str("Looking for lyrics...").to_string(),
        _ => crate::i18n::tr_str("No lyrics for this one").to_string(),
    });
    let next = next.unwrap_or_default();
    let wanted = h * 0.32 * super::settings_prefs::pref_f32(&shell.settings, &["mini", "lyricsSize"], 1.0);
    let room = w - 40.0;
    let fit = |t: &mut TextSystem, words: &str, size: f32| {
        let mut style = bold(size, Color::WHITE).tracking(-0.03);
        let wide = t.measure(words, &style).0;
        style.size *= (room / wide.max(1.0)).min(1.0);
        style
    };
    let big = fit(text_system, &line, wanted);
    let small = fit(text_system, &next, (wanted * 0.56).min(big.size * 0.8));
    // each line slides up into place as it starts
    let key = id(&line);
    let shown: &mut (u64, f32) = ui.memory(id("mini-line"));
    if shown.0 != key {
        *shown = (key, time);
    }
    let t = if animations_enabled(&shell.settings) { ((time - shown.1) / 0.32).clamp(0.0, 1.0) } else { 1.0 };
    if t < 1.0 {
        ui.keep_moving();
    }
    let ease = 1.0 - (1.0 - t).powi(3);
    let tall = big.size * 1.25 + if next.is_empty() { 0.0 } else { small.size * 1.35 };
    let top = (h - tall) * 0.5;
    let mut say = |scene: &mut Scene, words: &str, y: f32, style: &TextStyle, alpha: f32| {
        let x = (w - text_system.measure(words, style).0) * 0.5;
        // a soft dark edge keeps white words readable over any window
        for (dx, dy, a) in [(0.0, 2.0, 0.55), (1.5, 0.5, 0.35), (-1.5, 0.5, 0.35), (0.0, -1.0, 0.25)] {
            scene.text(text_system, words, x + dx, y + dy, &TextStyle { color: Color::BLACK.with_alpha(a * alpha), ..style.clone() });
        }
        scene.text(text_system, words, x, y, &TextStyle { color: Color::WHITE.with_alpha(alpha), ..style.clone() });
    };
    say(scene, &line, top + 14.0 * (1.0 - ease), &big, ease);
    if !next.is_empty() {
        say(scene, &next, top + big.size * 1.3, &small, 0.6);
    }
    if over > 0.01 {
        let bar = row()
            .w_full()
            .h_full()
            .align_center()
            .justify_between()
            .opacity(over)
            .child(row().gap(6.0).child(dot(ui, id("mini-close"), "close", 24.0)).child(dot(ui, id("mini-open"), "expand", 24.0)))
            .child(transport(shell, ui, 28.0))
            .child(row().gap(6.0).child(sized(ui, id("mini-smaller"), "A-")).child(sized(ui, id("mini-bigger"), "A+")));
        ui.render(scene, text_system, bar, Rect::new(10.0, 5.0, w - 20.0, 30.0));
    }
}

fn sized<'a>(ui: &mut Ui, me: Id, label: &str) -> El<'a> {
    let lit = hover(ui, me);
    row().id(me).size(28.0, 24.0).radius(12.0).center().no_shrink().bg(Color::BLACK.with_alpha(0.35 + 0.3 * lit)).child(text_raw(label.to_string(), bold(11.5, Color::WHITE).align(Align::Center)))
}
