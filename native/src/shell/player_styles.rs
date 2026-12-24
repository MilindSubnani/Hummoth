// the full player's other looks: a turntable, an ipod, a poster, the song as a timeline, two for the bedside, and the words or the video on their own

use super::cover_fade;
use super::player::{clock, seek_line, time_row, transport_row};
use super::settings_prefs::{animations_enabled, element_blur_enabled, high_bloom_enabled, pref_f32, pref_str, romanize_enabled, set_pref, square_player};
use super::{lyrics, LyricsState, Shell};
use crate::gfx::{Align, Color, Fill, ImageId, Rect, Scene, TextStyle, TextSystem};
use crate::theme::{bold, font, SURFACE, TEXT};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{col, div, icon, id, id_at, row, text, text_raw, El, Painter, Ui};
use chrono::Timelike;
use mochy_core::library::AppSettings;
use serde_json::json;
use std::f32::consts::{PI, TAU};

const INK: Color = Color::WHITE;
const SOFT: Color = Color::rgba(1.0, 1.0, 1.0, 0.62);
// a record turns once every 1.8 seconds, 33 and a third a minute
const TURN_SECS: f32 = 1.8;
// how far round the ipod's wheel counts as one click
const WHEEL_STEP: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Moth,
    Square,
    Edge,
    Turntable,
    Ipod,
    Poster,
    Timeline,
    Lyrics,
    Video,
    Bedside,
    Tiles,
}

pub(crate) const STYLES: [(Style, &str, &str); 11] = [
    (Style::Moth, "moth", "Moth"),
    (Style::Square, "square", "Square"),
    (Style::Edge, "edge", "Edge to edge"),
    (Style::Turntable, "turntable", "Turntable"),
    (Style::Ipod, "ipod", "iPod"),
    (Style::Poster, "poster", "Poster"),
    (Style::Timeline, "timeline", "Timeline"),
    (Style::Lyrics, "lyrics", "Full lyrics"),
    (Style::Video, "video", "Full video"),
    (Style::Bedside, "bedside", "Bedside clock"),
    (Style::Tiles, "tiles", "Bedside tiles"),
];

impl Style {
    // the looks where the cover sits beside the lyrics and the queue
    pub fn is_split(self) -> bool {
        matches!(self, Style::Moth | Style::Square | Style::Edge)
    }

    // the song's cover isn't washed over the screen behind these
    pub fn is_dark(self) -> bool {
        matches!(self, Style::Bedside | Style::Tiles)
    }
}

pub(crate) fn picked(settings: &AppSettings) -> Style {
    let key = pref_str(settings, &["nowPlaying", "playerStyle"], "");
    match STYLES.iter().find(|s| s.1 == key) {
        Some((style, ..)) if !style.is_split() || *style == Style::Moth => *style,
        // nobody's picked yet, and turning the square player off by itself is picking too
        None if square_player(settings) => Style::Moth,
        // the older switch still decides between these two
        _ if square_player(settings) => Style::Square,
        _ => Style::Edge,
    }
}

pub(crate) fn pick(shell: &mut Shell, style: Style) {
    let Some((_, key, _)) = STYLES.iter().find(|s| s.0 == style) else { return };
    let was = picked(&shell.settings);
    set_pref(&mut shell.settings, &["nowPlaying", "playerStyle"], json!(key));
    if style.is_split() {
        set_pref(&mut shell.settings, &["nowPlaying", "squarePlayer"], json!(style != Style::Edge));
    }
    if style == Style::Video {
        set_pref(&mut shell.settings, &["nowPlaying", "ytVideoBackground"], json!(true));
    }
    // the video is decoded in the shape it's shown in, so moving in or out of its own look starts it again
    if was != style && (style == Style::Video || was == Style::Video) {
        shell.restart_video();
    }
}

#[derive(Default)]
pub(crate) struct StylesUi {
    // the record's angle and how fast it's going round, and the finger's angle and how far it has pushed the song
    spin: f32,
    speed: f32,
    grip: Option<f32>,
    pushed: f32,
    // the ipod's list and the row picked on it, and the finger's place on the wheel
    menu: bool,
    row: usize,
    wheel: Option<f32>,
    turned: f32,
}

struct Song {
    title: String,
    artist: String,
    url: String,
}

fn song(shell: &Shell) -> Song {
    match &shell.current {
        Some(s) => Song { title: s.title.clone(), artist: s.artist_names(), url: shell.backend.downloads.song_cover(s) },
        None => Song { title: crate::i18n::tr_str("Nothing playing").into(), artist: crate::i18n::tr_str("Pick a song").into(), url: String::new() },
    }
}

fn progress(shell: &Shell) -> f32 {
    let (at, all) = (shell.position(), shell.duration());
    if all > 0.0 { (at / all).clamp(0.0, 1.0) as f32 } else { 0.0 }
}

// what every look is drawn with, area being all of the window it may use
pub(super) struct Canvas<'a, 'b> {
    pub ui: &'a mut Ui,
    pub scene: &'a mut Scene,
    pub text: &'b mut TextSystem,
    pub area: Rect,
    // how much of the controls shows, they step back while the song plays and nobody touches anything
    pub awake: f32,
    pub time: f32,
}

impl Canvas<'_, '_> {
    fn put(&mut self, el: El<'_>, rect: Rect) {
        self.ui.render(self.scene, self.text, el, rect);
    }

    fn say(&mut self, words: &str, x: f32, y: f32, style: &TextStyle) -> (f32, f32) {
        self.scene.text(self.text, words, x, y, style)
    }

    fn upright(&self) -> bool {
        self.area.h > self.area.w
    }
}

pub(super) fn draw(shell: &mut Shell, c: &mut Canvas<'_, '_>, style: Style) {
    match style {
        Style::Turntable => turntable(shell, c),
        Style::Ipod => ipod(shell, c),
        Style::Poster => poster(shell, c),
        Style::Timeline => timeline(shell, c, false),
        Style::Lyrics => timeline(shell, c, true),
        Style::Video => video(shell, c),
        Style::Bedside => bedside(shell, c),
        Style::Tiles => tiles(shell, c),
        Style::Moth | Style::Square | Style::Edge => {}
    }
}

// the cover filling a box of any shape, cropped from the middle, with a plain fill until it's in
fn cover(shell: &mut Shell, c: &mut Canvas<'_, '_>, name: &str, rect: Rect, radius: f32, opacity: f32) {
    let url = song(shell).url;
    let (side, scale) = (rect.w.max(rect.h), c.scene.scale());
    let anim = animations_enabled(&shell.settings);
    let still = cover_fade::cover(c.ui, id(name), &url, anim, |u| shell.images.get(&shell.backend, u, side, side, scale));
    if still.gap() > 0.001 {
        c.scene.fill(rect, radius, SURFACE.with_alpha(opacity));
    }
    let shape = rect.w / rect.h.max(1.0);
    let uv = if shape >= 1.0 { [0.0, 0.5 - 0.5 / shape, 1.0, 0.5 + 0.5 / shape] } else { [0.5 - 0.5 * shape, 0.0, 0.5 + 0.5 * shape, 1.0] };
    still.draw_uv(c.scene, rect, uv, radius, opacity);
}

// the title, the artist, the seek bar with its times and the transport, stacked
fn controls<'a>(shell: &mut Shell, ui: &mut Ui, align: Align, awake: f32) -> El<'a> {
    let now = song(shell);
    let at = progress(shell);
    let (position, duration) = (shell.position(), shell.duration());
    col()
        .w_full()
        .child(text(now.title, bold(24.0, TEXT).tracking(-0.03).lines(2).align(align)).w_full())
        .child(text(now.artist, font(16.0, SOFT).lines(1).align(align)).w_full().margin(4.0, 0.0, 16.0, 0.0))
        .child(seek_line(shell, ui, at))
        .child(time_row(position, duration).margin(4.0, 0.0, 14.0, 0.0))
        .child(transport_row(shell, ui).opacity(0.35 + 0.65 * awake))
}

const CONTROLS_H: f32 = 190.0;

fn lyric_line(shell: &Shell) -> Option<String> {
    lyrics::sung_text(shell.shown_lyrics(), shell.lyrics_clock()).map(str::to_string).filter(|l| !l.trim().is_empty())
}

// the lyrics scrolling in a box of their own, big or small
fn words(shell: &mut Shell, c: &mut Canvas<'_, '_>, area: Rect, size: f32, follow_at: f32) {
    let size = size * (shell.settings.lyrics_size as f32).clamp(0.8, 1.35);
    let look = lyrics::LyricsLook {
        view: id("fp-lyrics"),
        size,
        gap: size * 0.7,
        pad: (area.h * follow_at, size * 0.9, area.h * 0.6, 4.0),
        follow_at,
        blur_step: size * 0.05,
        blur_enabled: shell.settings.lyrics_blur && element_blur_enabled(&shell.settings),
        high_bloom: high_bloom_enabled(&shell.settings),
        romanize: romanize_enabled(&shell.settings),
        animations: animations_enabled(&shell.settings),
        bloom_shader: shell.lyrics_bloom.clone(),
        edge_fade: true,
    };
    if let Some(t) = lyrics::clicked_time(c.ui, &look, shell.shown_lyrics()) {
        shell.seek_to_lyric(t);
    }
    let now = shell.lyrics_clock();
    let sung = lyrics::sung_line(shell.shown_lyrics(), now);
    lyrics::follow(c.ui, &look, shell.shown_lyrics(), sung);
    let view = lyrics::view(c.ui, shell.shown_lyrics(), sung, &look, now);
    c.put(col().w_full().h_full().child(view), area);
}

// one line of the song at a time, as big as its box allows, or the title until there are words
fn big_line(shell: &mut Shell, c: &mut Canvas<'_, '_>, area: Rect, largest: f32) {
    let line = lyric_line(shell);
    let resting = line.is_none();
    let line = line.unwrap_or_else(|| song(shell).title);
    let mut style = bold(largest, if resting { INK.with_alpha(0.6) } else { INK }).tracking(-0.045).wrap(area.w);
    style.line_height = 1.02;
    while style.size > 18.0 && c.text.measure(&line, &style).1 > area.h {
        style.size *= 0.92;
    }
    // each new line rises into place
    let key = id(&line);
    let time = c.time;
    let shown: &mut (u64, f32) = c.ui.memory(id("st-line-at"));
    if shown.0 != key {
        *shown = (key, time);
    }
    let t = if animations_enabled(&shell.settings) { ((time - shown.1) / 0.4).clamp(0.0, 1.0) } else { 1.0 };
    if t < 1.0 {
        c.ui.keep_moving();
    }
    let eased = 1.0 - (1.0 - t).powi(3);
    c.scene.push_opacity(eased);
    c.scene.push_transform(1.0, (0.0, 0.0), (0.0, 22.0 * (1.0 - eased)));
    c.say(&line, area.x, area.y, &style);
    c.scene.pop_transform();
    c.scene.pop_opacity();
}

fn disc(scene: &mut Scene, center: (f32, f32), radius: f32, color: Color) {
    scene.fill(Rect::new(center.0 - radius, center.1 - radius, radius * 2.0, radius * 2.0), radius, color);
}

// a straight stroke with round ends, laid down as overlapping dots
fn stick(scene: &mut Scene, from: (f32, f32), to: (f32, f32), radius: f32, color: Color) {
    let length = (to.0 - from.0).hypot(to.1 - from.1);
    let steps = (length / (radius * 0.45).max(0.5)).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        scene.soft(Rect::new(at.0 - radius, at.1 - radius, radius * 2.0, radius * 2.0), radius, 0.5, color);
    }
}

fn angle_from(center: (f32, f32), at: (f32, f32)) -> f32 {
    (at.1 - center.1).atan2(at.0 - center.0)
}

// the short way round from one angle to another
fn turn(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

// turntable

fn turntable(shell: &mut Shell, c: &mut Canvas<'_, '_>) {
    let a = c.area;
    let (deck, side) = if c.upright() {
        let d = (a.w - 40.0).min(a.h - CONTROLS_H - 60.0);
        (Rect::new(a.x + (a.w - d) * 0.5, a.y + 16.0, d, d), Rect::new(a.x + 26.0, a.bottom() - CONTROLS_H, a.w - 52.0, CONTROLS_H))
    } else {
        let d = (a.h * 0.74).min(a.w * 0.48);
        let left = a.x + a.w * 0.07;
        let from = left + d + a.w * 0.06;
        (Rect::new(left, a.y + (a.h - d) * 0.5, d, d), Rect::new(from, a.y + (a.h - CONTROLS_H) * 0.5 - 40.0, (a.right() - from - a.w * 0.07).min(520.0), CONTROLS_H))
    };
    let d = deck.w;
    c.scene.soft(deck.translate(0.0, 22.0), 26.0, 60.0, Color::BLACK.with_alpha(0.5));
    c.scene.fill(deck, 26.0, Fill::Linear { from: (deck.x, deck.y), to: (deck.right(), deck.bottom()), start: Color::hex(0x34343a), end: Color::hex(0x17171a) });
    c.scene.stroke(deck, 26.0, 1.0, INK.with_alpha(0.09));

    let center = (deck.x + d * 0.45, deck.y + d * 0.5);
    let r = d * 0.41;
    let record = id("st-record");
    // a finger on the record holds it, and turning it moves the song: one time round is 1.8 seconds
    let ui = &mut *c.ui;
    if ui.dragging(record) {
        if let Some(at) = ui.input.pointer {
            let angle = angle_from(center, at);
            if let Some(last) = shell.styles.grip.replace(angle) {
                let by = turn(last, angle);
                shell.styles.spin += by;
                shell.styles.pushed += by / TAU * TURN_SECS;
            }
        }
        shell.styles.speed = 0.0;
    } else {
        if shell.styles.grip.take().is_some() && shell.styles.pushed.abs() > 0.08 {
            let to = (shell.position() + f64::from(shell.styles.pushed)).clamp(0.0, shell.duration().max(0.0));
            shell.seek(to);
        }
        shell.styles.pushed = 0.0;
        // the platter takes a moment to get going and to stop
        let (dt, anim) = (ui.dt().min(0.1), animations_enabled(&shell.settings));
        let want = if shell.playing() && anim { 1.0 } else { 0.0 };
        shell.styles.speed += (want - shell.styles.speed) * (1.0 - (-dt * 3.0).exp());
        if shell.styles.speed > 0.003 {
            shell.styles.spin = (shell.styles.spin + dt * TAU / TURN_SECS * shell.styles.speed).rem_euclid(TAU);
            ui.keep_moving();
        }
    }
    disc(c.scene, center, r * 1.03, Color::hex(0x0a0a0b));
    disc(c.scene, center, r, Color::hex(0x141415));
    for i in 0..15 {
        let ring = r * (0.42 + i as f32 * 0.038);
        c.scene.stroke(Rect::new(center.0 - ring, center.1 - ring, ring * 2.0, ring * 2.0), ring, 1.0, INK.with_alpha(if i % 5 == 0 { 0.075 } else { 0.03 }));
    }
    // the light stays where it is while the record turns under it
    c.scene.push_clip(Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0), r);
    for way in [-2.3f32, 0.84] {
        let at = (center.0 + way.cos() * r * 0.72, center.1 + way.sin() * r * 0.72);
        c.scene.soft(Rect::new(at.0 - r * 0.2, at.1 - r * 0.2, r * 0.4, r * 0.4), r * 0.2, r * 0.42, INK.with_alpha(0.13));
    }
    c.scene.pop_clip();
    let label = r * 0.385;
    let box_ = Rect::new(center.0 - label, center.1 - label, label * 2.0, label * 2.0);
    let url = song(shell).url;
    let picture = shell.images.get(&shell.backend, &url, label * 2.0, label * 2.0, c.scene.scale());
    c.scene.push_clip(box_, label);
    match picture {
        Some(image) => c.scene.image_rotated(image, box_, shell.styles.spin, 1.0),
        None => c.scene.fill(box_, label, Color::hex(0x45454c)),
    }
    c.scene.pop_clip();
    // a mark on the vinyl shows it turning even with a plain cover
    let mark = (center.0 + shell.styles.spin.cos() * r * 0.93, center.1 + shell.styles.spin.sin() * r * 0.93);
    disc(c.scene, mark, (r * 0.012).max(1.5), INK.with_alpha(0.2));
    disc(c.scene, center, r * 0.026, Color::hex(0xd8d8dc));
    c.put(div().id(record).w_full().h_full(), Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0));

    // the arm rests beside the record, and tracks from the rim to the label as the song goes on
    let pivot = (deck.x + d * 0.905, deck.y + d * 0.13);
    let on = c.ui.flag(id("st-arm"), shell.current.is_some() && shell.playing(), if animations_enabled(&shell.settings) { 0.6 } else { 0.0 });
    let reach = d * 0.62;
    let aim = |radius: f32| {
        // where a circle round the pivot meets the groove at this radius, on the near side of the record
        let gap = (center.0 - pivot.0).hypot(center.1 - pivot.1);
        let bend = ((reach * reach + gap * gap - radius * radius) / (2.0 * reach * gap)).clamp(-1.0, 1.0).acos();
        angle_from(pivot, center) - bend
    };
    let playing_at = aim(r * (0.95 - 0.5 * progress(shell)));
    let angle = 1.62 + turn(1.62, playing_at) * on;
    let tip = (pivot.0 + angle.cos() * reach, pivot.1 + angle.sin() * reach);
    let back = (pivot.0 - angle.cos() * d * 0.075, pivot.1 - angle.sin() * d * 0.075);
    c.scene.push_transform(1.0, (0.0, 0.0), (3.0, 7.0));
    stick(c.scene, pivot, tip, d * 0.009, Color::BLACK.with_alpha(0.12));
    c.scene.pop_transform();
    disc(c.scene, pivot, d * 0.062, Color::hex(0x29292e));
    stick(c.scene, back, tip, d * 0.0085, Color::hex(0xc9c9cf));
    stick(c.scene, back, (pivot.0 - angle.cos() * d * 0.045, pivot.1 - angle.sin() * d * 0.045), d * 0.024, Color::hex(0x8d8d95));
    stick(c.scene, (tip.0 - angle.cos() * d * 0.05, tip.1 - angle.sin() * d * 0.05), tip, d * 0.018, Color::hex(0xececf0));
    disc(c.scene, pivot, d * 0.028, Color::hex(0x9a9aa2));

    let (align, awake) = (if c.upright() { Align::Center } else { Align::Left }, c.awake);
    let el = controls(shell, c.ui, align, awake);
    c.put(el, side);
    if !c.upright() {
        if let Some(line) = lyric_line(shell) {
            c.put(text_raw(line, bold(19.0, INK.with_alpha(0.75)).lines(3)), Rect::new(side.x, side.bottom() + 34.0, side.w, 90.0));
        }
    }
}

// ipod

fn ipod_menu(shell: &Shell) -> Vec<(String, String)> {
    let word = |on: bool| crate::i18n::tr_str(if on { "On" } else { "Off" }).to_string();
    let repeat = crate::i18n::tr_str(["Off", "One song", "All"][usize::from(shell.repeat.min(2))]).to_string();
    let mut rows = vec![
        (crate::i18n::tr_str("Now Playing").to_string(), String::new()),
        (crate::i18n::tr_str("Shuffle").to_string(), word(shell.shuffle)),
        (crate::i18n::tr_str("Repeat").to_string(), repeat),
    ];
    rows.extend(shell.queue.iter().map(|s| (s.title.clone(), s.artist_names())));
    rows
}

// the middle button in the list
fn ipod_choose(shell: &mut Shell) {
    match shell.styles.row {
        0 => shell.styles.menu = false,
        1 => {
            shell.set_shuffle(!shell.shuffle);
            shell.push_player_mirror(true);
        }
        2 => shell.toggle_repeat(),
        row => {
            shell.play_index(row - 3);
            shell.styles.menu = false;
        }
    }
}

fn ipod(shell: &mut Shell, c: &mut Canvas<'_, '_>) {
    let a = c.area;
    let h = (a.h - 28.0).min((a.w - 40.0) * 1.66);
    let w = h / 1.66;
    let body = Rect::new(a.x + (a.w - w) * 0.5, a.y + (a.h - h) * 0.5, w, h);
    let rounding = w * 0.075;
    c.scene.soft(body.translate(0.0, 24.0), rounding, 60.0, Color::BLACK.with_alpha(0.5));
    c.scene.fill(body, rounding, Fill::Linear { from: (body.x, body.y), to: (body.right(), body.bottom()), start: Color::hex(0xf4f4f6), end: Color::hex(0xc4c5ca) });
    c.scene.stroke(body, rounding, 1.5, INK.with_alpha(0.7));

    let screen = Rect::new(body.x + w * 0.07, body.y + w * 0.075, w * 0.86, w * 0.645);
    let center = (body.x + w * 0.5, body.y + h - w * 0.45);
    let (outer, inner) = (w * 0.345, w * 0.125);

    // clicks and circles on the wheel
    let wheel = id("st-wheel");
    let count = ipod_menu(shell).len();
    let ui = &mut *c.ui;
    if let Some(at) = ui.input.pointer {
        let far = (at.0 - center.0).hypot(at.1 - center.1);
        let angle = angle_from(center, at);
        if ui.dragging(wheel) && far > inner && far < outer * 1.6 {
            if let Some(last) = shell.styles.wheel.replace(angle) {
                shell.styles.turned += turn(last, angle);
            }
            while shell.styles.turned.abs() >= WHEEL_STEP {
                let on = shell.styles.turned > 0.0;
                shell.styles.turned -= WHEEL_STEP.copysign(shell.styles.turned);
                if shell.styles.menu {
                    shell.styles.row = if on { (shell.styles.row + 1).min(count - 1) } else { shell.styles.row.saturating_sub(1) };
                } else {
                    shell.player.set_volume((shell.player.volume() + if on { 0.03 } else { -0.03 }).clamp(0.0, 1.0));
                    shell.styles.pushed = c.time;
                }
                // past the first step it's a turn, so letting go isn't also a press
                shell.styles.grip = Some(0.0);
            }
        }
        if ui.clicked(wheel) && shell.styles.grip.is_none() {
            let quarter = ((angle + PI * 0.75).rem_euclid(TAU) / (PI * 0.5)) as usize;
            match quarter {
                _ if far <= inner && shell.styles.menu => ipod_choose(shell),
                _ if far <= inner => shell.toggle_play(),
                0 => shell.styles.menu = !shell.styles.menu,
                1 => shell.next(),
                2 => shell.toggle_play(),
                _ => shell.previous(),
            }
        }
    }
    if !ui.dragging(wheel) {
        if shell.styles.wheel.take().is_some() && !shell.styles.menu {
            shell.save_volume();
        }
        shell.styles.turned = 0.0;
        shell.styles.grip = None;
    }

    disc(c.scene, center, outer, Color::hex(0xfbfbfc));
    c.scene.stroke(Rect::new(center.0 - outer, center.1 - outer, outer * 2.0, outer * 2.0), outer, 1.0, Color::BLACK.with_alpha(0.1));
    let pressed = c.ui.pressed(wheel) && c.ui.input.pointer.is_some_and(|p| (p.0 - center.0).hypot(p.1 - center.1) <= inner);
    disc(c.scene, center, inner, if pressed { Color::hex(0xb9bac0) } else { Color::hex(0xd6d7db) });
    let mark = Color::hex(0x8f9097);
    let label = bold(w * 0.045, mark).align(Align::Center).tracking(0.02);
    let (ring, half) = ((outer + inner) * 0.5, w * 0.1);
    c.put(row().w_full().h_full().center().child(text("MENU", label)), Rect::new(center.0 - half, center.1 - ring - half * 0.5, half * 2.0, half));
    let (g, playing) = ((w * 0.075, w * 0.05), shell.playing());
    let next = skip_glyph(c.ui, id("st-ipod-next"), false, false, g, mark);
    let back = skip_glyph(c.ui, id("st-ipod-back"), true, false, g, mark);
    let play = play_glyph(c.ui, id("st-ipod-play"), playing, (w * 0.042, w * 0.048), mark);
    c.put(row().w_full().h_full().center().child(next), Rect::new(center.0 + ring - half * 0.5, center.1 - half * 0.5, half, half));
    c.put(row().w_full().h_full().center().child(back), Rect::new(center.0 - ring - half * 0.5, center.1 - half * 0.5, half, half));
    c.put(row().w_full().h_full().center().child(play), Rect::new(center.0 - half * 0.5, center.1 + ring - half * 0.5, half, half));
    c.put(div().id(wheel).w_full().h_full().radius(outer), Rect::new(center.0 - outer, center.1 - outer, outer * 2.0, outer * 2.0));

    c.scene.fill(Rect::new(screen.x - 5.0, screen.y - 5.0, screen.w + 10.0, screen.h + 10.0), 12.0, Color::hex(0x101012));
    c.scene.push_clip(screen, 6.0);
    c.scene.fill(screen, 0.0, Color::hex(0xfdfdfd));
    ipod_screen(shell, c, screen);
    c.scene.pop_clip();
}

fn ipod_screen(shell: &mut Shell, c: &mut Canvas<'_, '_>, s: Rect) {
    let unit = s.w / 100.0;
    let (ink, faint) = (Color::hex(0x111113), Color::hex(0x7a7a80));
    let bar = unit * 8.5;
    c.scene.fill(Rect::new(s.x, s.y, s.w, bar), 0.0, Fill::Linear { from: (0.0, s.y), to: (0.0, s.y + bar), start: Color::hex(0xf0f0f2), end: Color::hex(0xc8c9ce) });
    let title = if shell.styles.menu { "Hummoth" } else { crate::i18n::tr_str("Now Playing") };
    let head = row().w_full().h_full().align_center().justify_between().px(unit * 3.0).child(text(title.to_string(), bold(unit * 4.6, ink))).child(icon(if shell.playing() { "play" } else { "pause" }, unit * 3.6, Color::hex(0x3478c8)));
    c.put(head, Rect::new(s.x, s.y, s.w, bar));
    let page = Rect::new(s.x, s.y + bar, s.w, s.h - bar);

    if shell.styles.menu {
        let rows = ipod_menu(shell);
        shell.styles.row = shell.styles.row.min(rows.len() - 1);
        let height = unit * 9.4;
        let fits = (page.h / height) as usize;
        let first = shell.styles.row.saturating_sub(fits / 2).min(rows.len().saturating_sub(fits));
        for (i, (name, side)) in rows.iter().enumerate().skip(first).take(fits + 1) {
            let line = Rect::new(page.x, page.y + (i - first) as f32 * height, page.w, height);
            let on = i == shell.styles.row;
            if on {
                c.scene.fill(line, 0.0, Fill::Linear { from: (0.0, line.y), to: (0.0, line.bottom()), start: Color::hex(0x5fa9ee), end: Color::hex(0x2a6fc6) });
            }
            let el = row()
                .w_full()
                .h_full()
                .align_center()
                .gap(unit * 2.0)
                .px(unit * 3.0)
                .child(text_raw(name.clone(), bold(unit * 4.7, if on { INK } else { ink }).lines(1)).grow(1.0).min_w(0.0))
                .child(text_raw(side.clone(), font(unit * 3.9, if on { INK.with_alpha(0.85) } else { faint }).lines(1)).max_w(page.w * 0.4));
            c.put(el, line);
        }
        return;
    }
    let now = song(shell);
    let art = unit * 36.0;
    cover(shell, c, "st-ipod-cover", Rect::new(page.x + unit * 5.0, page.y + unit * 6.0, art, art), 2.0, 1.0);
    let x = page.x + art + unit * 9.0;
    let count = format!("{} / {}", shell.index + 1, shell.queue.len().max(1));
    let words = col()
        .w_full()
        .gap(unit * 1.4)
        .child(text_raw(now.title, bold(unit * 5.2, ink).lines(3)))
        .child(text_raw(now.artist, font(unit * 4.4, faint).lines(2)))
        .child(text_raw(count, font(unit * 3.8, faint)).margin(unit * 1.5, 0.0, 0.0, 0.0));
    c.put(words, Rect::new(x, page.y + unit * 6.0, page.right() - x - unit * 4.0, art));
    // the bar is the song's, or the volume's for a moment after the wheel turned
    let turning = c.time - shell.styles.pushed < 1.4 && shell.styles.pushed > 0.0;
    let along = if turning { shell.player.volume() } else { progress(shell) };
    let line = Rect::new(page.x + unit * 5.0, page.bottom() - unit * 11.5, page.w - unit * 10.0, unit * 3.4);
    c.scene.fill(line, line.h * 0.5, Color::hex(0xdcdde2));
    c.scene.fill(Rect::new(line.x, line.y, (line.w * along).max(line.h), line.h), line.h * 0.5, Fill::Linear { from: (0.0, line.y), to: (0.0, line.bottom()), start: Color::hex(0x6fb4f2), end: Color::hex(0x2a6fc6) });
    let (left, right) = if turning {
        (crate::i18n::tr_str("Volume").to_string(), format!("{}%", (along * 100.0).round() as i32))
    } else {
        (clock(shell.position()), format!("-{}", clock((shell.duration() - shell.position()).max(0.0))))
    };
    if turning {
        c.ui.keep_moving();
    }
    let ends = row().w_full().justify_between().child(text_raw(left, font(unit * 3.8, faint))).child(text_raw(right, font(unit * 3.8, faint)));
    c.put(ends, Rect::new(line.x, line.bottom() + unit * 1.2, line.w, unit * 6.0));
}

// poster

fn poster(shell: &mut Shell, c: &mut Canvas<'_, '_>) {
    let a = c.area;
    // a great circle of the cover swung in from the corner, with the words beside it or under it
    let (center, r, line, side) = if c.upright() {
        let unit = a.w.min((a.h - CONTROLS_H - 130.0) / 1.2);
        let top = a.y + unit * 1.2;
        ((a.x + unit * 0.13, a.y + unit * 0.02), unit * 1.14, Rect::new(a.x + 28.0, top, a.w - 56.0, (a.bottom() - CONTROLS_H - top - 12.0).max(60.0)), Rect::new(a.x + 28.0, a.bottom() - CONTROLS_H, a.w - 56.0, CONTROLS_H))
    } else {
        let from = a.x + (a.h * 1.06).max(a.w * 0.5);
        let width = (a.right() - from - a.w * 0.05).max(240.0);
        ((a.x + a.h * 0.04, a.y + a.h * 0.3), a.h * 0.953, Rect::new(from, a.y + a.h * 0.13, width, a.h - CONTROLS_H - a.h * 0.13 - 96.0), Rect::new(from, a.bottom() - CONTROLS_H - 74.0, width.min(a.right() - from - 100.0).min(480.0), CONTROLS_H))
    };
    let circle = Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0);
    let seen = Rect::new(a.x.min(0.0), 0.0, center.0 + r - a.x.min(0.0), center.1 + r);
    c.scene.soft(circle, r, 70.0, Color::BLACK.with_alpha(0.35));
    // only the part of the circle on the screen gets the picture, so the cover's middle is what shows
    c.scene.push_clip(circle, r);
    let square = seen.w.max(seen.h);
    cover(shell, c, "st-poster-cover", Rect::new(seen.x + (seen.w - square) * 0.5, seen.y + (seen.h - square) * 0.5, square, square), 0.0, 1.0);
    if let Some(live) = shell.canvas_image {
        c.scene.image(live, Rect::new(seen.x + (seen.w - square) * 0.5, seen.y + (seen.h - square) * 0.5, square, square), 0.0, 1.0);
    }
    c.scene.pop_clip();
    c.scene.stroke(circle, r, 1.0, INK.with_alpha(0.14));

    let largest = if c.upright() { (a.w * 0.12).clamp(30.0, 56.0) } else { (a.h * 0.105).clamp(34.0, 92.0) };
    big_line(shell, c, line, largest);
    let awake = c.awake;
    let el = controls(shell, c.ui, Align::Left, awake);
    c.put(el, side);
}

// timeline and full lyrics

// the song as time: played on one side of the line, left to play on the other, and the two times riding along it
fn timeline(shell: &mut Shell, c: &mut Canvas<'_, '_>, lyrics: bool) {
    let a = c.area;
    let upright = c.upright();
    let along = c.ui.scrub_fraction(id("fp-seek")).unwrap_or(progress(shell));
    let size = (a.w.min(a.h) * if upright { 0.2 } else { 0.15 }).clamp(48.0, 120.0);
    let style = bold(size, INK).tracking(-0.06);
    let (played, total) = (clock(f64::from(along) * shell.duration()), clock(shell.duration()));
    let wide = c.text.measure(&total, &style).0.max(c.text.measure(&played, &style).0);
    let tall = size * 1.2;

    // the line runs across the window, or down a phone, leaving room for the times at either end
    let head = if lyrics { a.h * if upright { 0.42 } else { 0.6 } } else { 96.0 };
    let track = if upright {
        Rect::new(a.x, a.y + head + tall, a.w, (a.h - head - tall * 2.0 - 84.0).max(20.0))
    } else {
        Rect::new(a.x + wide + 40.0, a.y, (a.w - wide * 2.0 - 80.0).max(40.0), a.h)
    };
    let shade = INK.with_alpha(0.13);
    if upright {
        let y = track.y + track.h * along;
        c.scene.fill(Rect::new(a.x, 0.0, a.w, y), 0.0, shade);
        c.scene.fill(Rect::new(a.x, y - 1.0, a.w, 2.0), 0.0, INK.with_alpha(0.8));
        c.say(&played, a.x + 24.0, y - tall, &style);
        c.say(&total, a.x + 24.0, y + 2.0, &TextStyle { color: INK.with_alpha(0.55), ..style.clone() });
        // up and down isn't the way the shared seek bar scrubs, so this one is read here
        let bar = id("st-time");
        c.put(div().id(bar).w_full().h_full(), track);
        if c.ui.released_from(bar) {
            if let Some((_, y)) = c.ui.input.pointer {
                shell.seek(f64::from(((y - track.y) / track.h).clamp(0.0, 1.0)) * shell.duration());
            }
        }
    } else {
        let x = track.x + track.w * along;
        c.scene.fill(Rect::new(0.0, 0.0, x, a.bottom()), 0.0, shade);
        c.scene.fill(Rect::new(x - 1.0, 0.0, 2.0, a.bottom()), 0.0, INK.with_alpha(0.8));
        let y = a.bottom() - tall - 16.0;
        let w = c.text.measure(&played, &style).0;
        c.say(&played, x - w - 14.0, y, &style);
        c.say(&total, x + 14.0, y, &TextStyle { color: INK.with_alpha(0.55), ..style.clone() });
        c.put(div().id(id("fp-seek")).w_full().h_full(), Rect::new(track.x, a.bottom() - a.h * 0.34, track.w, a.h * 0.34));
    }

    let left = a.x + if upright { 24.0 } else { 40.0 };
    let top = a.y + if upright { 14.0 } else { 86.0 };
    if lyrics {
        let area = Rect::new(left, a.y + if upright { 4.0 } else { 70.0 }, a.w - if upright { 40.0 } else { 120.0 }, head - if upright { 10.0 } else { 40.0 });
        match shell.shown_lyrics() {
            LyricsState::Found(_) => words(shell, c, area, if upright { 38.0 } else { (a.w * 0.052).clamp(40.0, 84.0) }, 0.2),
            _ => big_line(shell, c, area, if upright { 44.0 } else { 78.0 }),
        }
    } else {
        cover(shell, c, "st-time-cover", Rect::new(left, top, 62.0, 62.0), 16.0, 1.0);
        let now = song(shell);
        let names = col().w_full().h_full().justify_center().gap(2.0).child(text_raw(now.title, bold(19.0, INK).lines(1))).child(text_raw(now.artist, font(15.0, SOFT).lines(1)));
        c.put(names, Rect::new(left + 76.0, top, (a.w * if upright { 0.62 } else { 0.4 }).max(160.0), 62.0));
        if !upright {
            if let Some(line) = lyric_line(shell) {
                c.put(text_raw(line, bold(26.0, INK.with_alpha(0.8)).lines(3)), Rect::new(left, top + 100.0, a.w * 0.5, 120.0));
            }
        }
    }
    let awake = c.awake;
    let buttons = transport_row(shell, c.ui).opacity(0.4 + 0.6 * awake);
    let at = if upright { Rect::new(a.x + 30.0, a.bottom() - 64.0, a.w - 60.0, 60.0) } else { Rect::new(a.x + (a.w - 340.0) * 0.5, a.y + 24.0, 340.0, 60.0) };
    c.put(buttons, at);
}

// full video

fn video(shell: &mut Shell, c: &mut Canvas<'_, '_>) {
    let a = c.area;
    let full = if c.upright() { a } else { Rect::new(0.0, 0.0, a.right(), a.bottom()) };
    match shell.yt_video_image {
        // the whole picture, as large as fits, with its own edge colours in the bars beside it
        Some(film) => {
            let shape = crate::video::WIDE.0 as f32 / crate::video::WIDE.1 as f32;
            let w = full.w.min(full.h * shape);
            let h = w / shape;
            c.scene.image(film, Rect::new(full.x + (full.w - w) * 0.5, full.y + (full.h - h) * if c.upright() { 0.3 } else { 0.5 }, w, h), 0.0, 1.0);
        }
        // an animated cover, or the still one, until there's a video or when the song has none
        None => {
            let side = (full.w.min(full.h) * 0.62).min(560.0);
            let at = Rect::new(full.x + (full.w - side) * 0.5, full.y + (full.h - side) * 0.36, side, side);
            c.scene.soft(at.translate(0.0, 20.0), 20.0, 60.0, Color::BLACK.with_alpha(0.45));
            cover(shell, c, "st-video-cover", at, 20.0, 1.0);
            if let Some(live) = shell.canvas_image {
                c.scene.image(live, at, 20.0, 1.0);
            }
        }
    }
    let foot = Rect::new(full.x, c.scene.height() - 330.0, full.w, 330.0);
    let shown = c.awake;
    c.scene.fill(foot, 0.0, Fill::Linear { from: (0.0, foot.y), to: (0.0, foot.bottom()), start: Color::TRANSPARENT, end: Color::BLACK.with_alpha(0.75 * shown) });
    let width = (a.w - 56.0).min(620.0);
    if let Some(line) = lyric_line(shell) {
        let y = a.bottom() - 90.0 - (CONTROLS_H - 40.0) * shown;
        let words = row().w_full().h_full().justify_center().align_end().child(row().px(16.0).py(8.0).radius(12.0).bg(Color::BLACK.with_alpha(0.45)).child(text_raw(line, bold(22.0, INK).lines(2).align(Align::Center))));
        c.put(words, Rect::new(a.x + a.w * 0.1, y - 70.0, a.w * 0.8, 80.0));
    }
    let el = controls(shell, c.ui, Align::Center, 1.0).opacity(shown);
    c.put(el, Rect::new(a.x + (a.w - width) * 0.5, a.bottom() - CONTROLS_H - 18.0, width, CONTROLS_H));
}

// bedside

struct Now {
    hour: String,
    minute: String,
    date: String,
    // the two hands' angles, from straight up
    hands: (f32, f32),
}

fn now(settings: &AppSettings) -> Now {
    let t = chrono::Local::now();
    let twelve = super::settings_prefs::pref_bool(settings, &["nowPlaying", "bedside12h"], true);
    let hour = if twelve { t.hour12().1 } else { t.hour() };
    let minute = t.minute() as f32;
    Now {
        hour: if twelve { hour.to_string() } else { format!("{hour:02}") },
        minute: format!("{:02}", t.minute()),
        date: t.format("%A, %-d %B").to_string(),
        hands: ((t.hour12().1 as f32 + minute / 60.0) / 12.0 * TAU, minute / 60.0 * TAU),
    }
}

fn dial(scene: &mut Scene, center: (f32, f32), r: f32, now: &Now, ink: Color) {
    let at = |angle: f32, far: f32| (center.0 + angle.sin() * r * far, center.1 - angle.cos() * r * far);
    for i in 0..60 {
        let angle = i as f32 / 60.0 * TAU;
        let big = i % 5 == 0;
        stick(scene, at(angle, if big { 0.88 } else { 0.93 }), at(angle, 0.98), if big { r * 0.012 } else { r * 0.007 }.max(0.8), ink.with_alpha(ink.a * if big { 0.9 } else { 0.35 }));
    }
    stick(scene, center, at(now.hands.0, 0.5), (r * 0.026).max(2.0), ink);
    stick(scene, center, at(now.hands.1, 0.78), (r * 0.018).max(1.5), ink);
    disc(scene, center, r * 0.045, Color::hex(0xff9f5a).with_alpha(ink.a));
}

// the time in one of three faces: straight across, hours over minutes, or a dial
fn clock_face(c: &mut Canvas<'_, '_>, area: Rect, face: usize, now: &Now, ink: Color) {
    let mid = (area.x + area.w * 0.5, area.y + area.h * 0.5);
    let fit = |c: &mut Canvas<'_, '_>, words: &str, w: f32, h: f32| {
        let mut style = bold(200.0, ink).tracking(-0.07);
        style.line_height = 1.0;
        let (a, b) = c.text.measure(words, &style);
        style.size *= (w / a.max(1.0)).min(h / b.max(1.0) * 1.15);
        style
    };
    match face {
        1 => {
            let half = area.h * 0.5;
            let style = fit(c, "00", area.w * 0.8, half);
            for (i, words) in [&now.hour, &now.minute].into_iter().enumerate() {
                let w = c.text.measure(words, &style).0;
                let shade = TextStyle { color: if i == 1 { ink.with_alpha(ink.a * 0.62) } else { ink }, ..style.clone() };
                c.say(words, mid.0 - w * 0.5, area.y + half * i as f32 + (half - style.size) * 0.5, &shade);
            }
        }
        2 => dial(c.scene, mid, area.w.min(area.h) * 0.47, now, ink),
        _ => {
            let words = format!("{}:{}", now.hour, now.minute);
            let style = fit(c, if now.hour.len() > 1 { "00:00" } else { "0:00" }, area.w, area.h);
            let w = c.text.measure(&words, &style).0;
            c.say(&words, mid.0 - w * 0.5, mid.1 - style.size * 0.5, &style);
        }
    }
}

// black behind everything, so a dark room stays dark
fn bedside(shell: &mut Shell, c: &mut Canvas<'_, '_>) {
    let a = c.area;
    let face_id = id("st-face");
    let mut face = pref_f32(&shell.settings, &["nowPlaying", "bedsideFace"], 0.0) as usize % 3;
    if c.ui.clicked(face_id) {
        face = (face + 1) % 3;
        set_pref(&mut shell.settings, &["nowPlaying", "bedsideFace"], json!(face));
        shell.backend.update_settings(shell.settings.clone());
    }
    // left alone it settles into a dimmer night look
    let ink = Color::hex(0xffe9d6).with_alpha(0.5 + 0.5 * c.awake);
    let now = now(&shell.settings);
    let foot = 150.0;
    let box_ = Rect::new(a.x + a.w * 0.08, a.y + if c.upright() { 60.0 } else { 80.0 }, a.w * 0.84, (a.h - foot - 130.0).max(120.0));
    let date = bold(18.0, ink.with_alpha(ink.a * 0.7)).align(Align::Center);
    c.put(text_raw(now.date.clone(), date).w_full(), Rect::new(box_.x, box_.y - 34.0, box_.w, 28.0));
    clock_face(c, box_, face, &now, ink);
    c.put(div().id(face_id).w_full().h_full(), box_);

    let playing = song(shell);
    let awake = c.awake;
    let width = (a.w - 48.0).min(520.0);
    let at = Rect::new(a.x + (a.w - width) * 0.5, a.bottom() - foot - 12.0, width, foot);
    let line = progress(shell);
    let el = col()
        .w_full()
        .child(text_raw(playing.title, bold(17.0, ink).lines(1).align(Align::Center)).w_full())
        .child(text_raw(playing.artist, font(14.5, ink.with_alpha(ink.a * 0.62)).lines(1).align(Align::Center)).w_full().margin(3.0, 0.0, 10.0, 0.0))
        .child(seek_line(shell, c.ui, line).opacity(0.35 + 0.65 * awake))
        .child(transport_row(shell, c.ui).margin(10.0, 0.0, 0.0, 0.0).opacity(awake * awake));
    c.put(el, at);
    // the minute turns over on its own
    shell.wake_by = Some(shell.wake_by.unwrap_or(f32::MAX).min(c.time + 60.0 - chrono::Local::now().second() as f32 + 0.05));
}

fn tiles(shell: &mut Shell, c: &mut Canvas<'_, '_>) {
    let a = c.area;
    let gap = 14.0;
    let inner = if c.upright() { Rect::new(a.x + gap, a.y, a.w - gap * 2.0, a.h) } else { Rect::new(a.x + gap, a.y + gap, a.w - gap * 2.0, a.h - gap * 2.0) };
    let (music, info) = if c.upright() {
        let h = (inner.h - gap) * 0.56;
        (Rect::new(inner.x, inner.y, inner.w, h), Rect::new(inner.x, inner.y + h + gap, inner.w, inner.h - h - gap))
    } else {
        let w = (inner.w - gap) * 0.55;
        (Rect::new(inner.x, inner.y, w, inner.h), Rect::new(inner.x + w + gap, inner.y, inner.w - w - gap, inner.h))
    };
    let awake = c.awake;
    let lit = 0.55 + 0.45 * awake;
    cover(shell, c, "st-tile-cover", music, 34.0, lit);
    let foot = Rect::new(music.x, music.y + music.h * 0.35, music.w, music.h * 0.65);
    c.scene.fill_corners(foot, [0.0, 0.0, 34.0, 34.0], Fill::Linear { from: (0.0, foot.y), to: (0.0, foot.bottom()), start: Color::TRANSPARENT, end: Color::BLACK.with_alpha(0.88) });
    let el = controls(shell, c.ui, Align::Left, awake).opacity(lit);
    c.put(el, Rect::new(music.x + 26.0, music.bottom() - CONTROLS_H - 16.0, music.w - 52.0, CONTROLS_H));

    c.scene.fill(info, 34.0, Color::hex(0x131315));
    let page_id = id("st-tile-page");
    let mut page = pref_f32(&shell.settings, &["nowPlaying", "bedsideTile"], 0.0) as usize % 4;
    let inside = Rect::new(info.x + 26.0, info.y + 26.0, info.w - 52.0, info.h - 52.0 - 30.0);
    let ink = INK.with_alpha(lit);
    let now = now(&shell.settings);
    match page {
        0 => {
            c.say(&format!("{}:{}", now.hour, now.minute), inside.x, inside.y - 6.0, &bold(30.0, ink));
            words(shell, c, Rect::new(inside.x, inside.y + 44.0, inside.w, inside.h - 44.0), 27.0, 0.24);
        }
        1 | 2 => {
            c.say(&now.date, inside.x, inside.y - 4.0, &bold(17.0, ink.with_alpha(0.65 * lit)));
            clock_face(c, Rect::new(inside.x, inside.y + 30.0, inside.w, inside.h - 34.0), page, &now, ink);
        }
        _ => {
            c.say(&format!("{}:{}", now.hour, now.minute), inside.x, inside.y - 6.0, &bold(54.0, ink));
            bars(shell, c, Rect::new(inside.x, inside.y + inside.h * 0.35, inside.w, inside.h * 0.65), ink);
        }
    }
    let dots = row().w_full().h_full().center().gap(7.0).children((0..4).map(|i| {
        let me = id_at("st-tile-dot", i);
        let on = i == page;
        row().id(me).size(18.0, 24.0).center().child(div().size(if on { 9.0 } else { 7.0 }, if on { 9.0 } else { 7.0 }).radius(5.0).bg(INK.with_alpha(if on { 0.9 } else { 0.28 } * lit)))
    }));
    c.put(dots, Rect::new(info.x, info.bottom() - 38.0, info.w, 30.0));
    let was = page;
    for i in 0..4 {
        if c.ui.clicked(id_at("st-tile-dot", i)) {
            page = i;
        }
    }
    // the words answer taps themselves, every other page turns to the next one
    if page > 0 {
        c.put(div().id(page_id).w_full().h_full(), inside);
        if c.ui.clicked(page_id) {
            page = (page + 1) % 4;
        }
    }
    if page != was {
        set_pref(&mut shell.settings, &["nowPlaying", "bedsideTile"], json!(page));
        shell.backend.update_settings(shell.settings.clone());
    }
    shell.wake_by = Some(shell.wake_by.unwrap_or(f32::MAX).min(c.time + 60.0 - chrono::Local::now().second() as f32 + 0.05));
}

// bars moving with the music, low notes on the left
fn bars(shell: &mut Shell, c: &mut Canvas<'_, '_>, area: Rect, ink: Color) {
    let [low, middle, high, _] = shell.player.theme_audio();
    let count = 17;
    let gap = area.w * 0.018;
    let w = (area.w - gap * (count - 1) as f32) / count as f32;
    let moving = shell.playing() && animations_enabled(&shell.settings);
    if moving {
        c.ui.keep_moving();
    }
    for i in 0..count {
        let f = i as f32 / (count - 1) as f32;
        let level = if f < 0.5 { low + (middle - low) * f * 2.0 } else { middle + (high - middle) * (f * 2.0 - 1.0) };
        // neighbours sway a little apart, since three measured bands alone would move in one block
        let sway = 0.72 + 0.28 * (c.time * (2.1 + (i * 7 % 5) as f32 * 0.6) + i as f32 * 1.7).sin();
        let h = (area.h * if moving { level * sway } else { 0.0 }).clamp(w, area.h);
        c.scene.fill(Rect::new(area.x + i as f32 * (w + gap), area.bottom() - h, w, h), w * 0.5, ink.with_alpha(ink.a * (0.95 - 0.5 * f)));
    }
}

// each look as a small picture for the settings, drawn with the playing song's cover
pub(super) fn preview(p: &mut Painter<'_>, r: Rect, style: Style, cover: Option<ImageId>) {
    let wash = Color::hex(0x1c1c1f);
    p.scene.push_clip(r, 12.0);
    p.scene.fill(r, 0.0, if style.is_dark() { Color::BLACK } else { wash });
    let mid = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let art = |p: &mut Painter<'_>, at: Rect, radius: f32| match cover {
        Some(image) => p.scene.image(image, at, radius, 1.0),
        None => p.scene.fill(at, radius, Color::hex(0x55555c)),
    };
    let square = |x: f32, y: f32, half: f32| Rect::new(x - half, y - half, half * 2.0, half * 2.0);
    let bar = |p: &mut Painter<'_>, x: f32, y: f32, w: f32, h: f32, alpha: f32| p.scene.fill(Rect::new(x, y, w, h), h * 0.5, INK.with_alpha(alpha));
    match style {
        Style::Moth => {
            let look = super::moth::colours(p.scene);
            let r0 = r.h * 0.2;
            for i in 0..5 {
                let ring = r0 + 5.0 + i as f32 * 5.0;
                let half = (r.h * 0.42 / ring).min(0.95).asin().min(0.9);
                let color = if i % 3 == 1 { look.second } else { look.figure }.with_alpha(1.0 - i as f32 * 0.13);
                p.scene.arc((mid.0 + 2.0, mid.1), ring, 0.0, half, 2.6, color);
                p.scene.arc((mid.0 - 2.0, mid.1), ring, PI, half, 2.6, color);
            }
            art(p, square(mid.0, mid.1, r0), r0);
        }
        Style::Turntable => {
            let c = (r.x + r.w * 0.34, mid.1);
            disc(p.scene, c, r.h * 0.4, Color::hex(0x050506));
            p.scene.stroke(square(c.0, c.1, r.h * 0.3), r.h * 0.3, 1.0, INK.with_alpha(0.12));
            art(p, square(c.0, c.1, r.h * 0.16), r.h * 0.16);
            stick(p.scene, (c.0 + r.h * 0.5, r.y + r.h * 0.14), (c.0 + r.h * 0.26, r.y + r.h * 0.68), 1.4, Color::hex(0xd0d0d6));
            bar(p, r.x + r.w * 0.68, mid.1 - 9.0, r.w * 0.24, 6.0, 0.9);
            bar(p, r.x + r.w * 0.68, mid.1 + 4.0, r.w * 0.16, 4.0, 0.4);
        }
        Style::Ipod => {
            let body = Rect::new(mid.0 - r.h * 0.27, r.y + 5.0, r.h * 0.54, r.h - 10.0);
            p.scene.fill(body, 6.0, Color::hex(0xe6e6ea));
            let screen = Rect::new(body.x + 4.0, body.y + 4.0, body.w - 8.0, body.h * 0.4);
            p.scene.fill(screen, 2.0, INK);
            art(p, Rect::new(screen.x + 3.0, screen.y + 4.0, screen.h - 10.0, screen.h - 10.0), 1.0);
            let c = (mid.0, body.bottom() - body.w * 0.46);
            disc(p.scene, c, body.w * 0.36, INK);
            disc(p.scene, c, body.w * 0.13, Color::hex(0xd0d1d6));
        }
        Style::Poster => {
            let half = r.h * 0.85;
            p.scene.push_clip(square(r.x + 4.0, r.y + r.h * 0.3, half), half);
            art(p, Rect::new(r.x, r.y - r.h * 0.05, r.h * 1.1, r.h * 1.1), 0.0);
            p.scene.pop_clip();
            for (i, w) in [0.34, 0.4, 0.26].into_iter().enumerate() {
                bar(p, r.x + r.w * 0.55, r.y + r.h * 0.24 + i as f32 * 16.0, r.w * w, 10.0, 0.95);
            }
        }
        Style::Timeline | Style::Lyrics => {
            let x = r.x + r.w * 0.42;
            p.scene.fill(Rect::new(r.x, r.y, x - r.x, r.h), 0.0, INK.with_alpha(0.16));
            p.scene.fill(Rect::new(x, r.y, 1.5, r.h), 0.0, INK);
            if style == Style::Timeline {
                art(p, Rect::new(r.x + 10.0, r.y + 10.0, 20.0, 20.0), 5.0);
            } else {
                bar(p, r.x + 10.0, r.y + 12.0, r.w * 0.7, 9.0, 0.95);
                bar(p, r.x + 10.0, r.y + 27.0, r.w * 0.5, 9.0, 0.45);
            }
            bar(p, x - r.w * 0.24 - 6.0, r.bottom() - 24.0, r.w * 0.24, 13.0, 0.95);
            bar(p, x + 7.0, r.bottom() - 24.0, r.w * 0.24, 13.0, 0.45);
        }
        Style::Video => {
            let w = r.w.min(r.h * 16.0 / 9.0);
            let at = Rect::new(mid.0 - w * 0.5, r.y, w, r.h);
            art(p, Rect::new(at.x, at.y - (w - r.h) * 0.5, w, w), 0.0);
            p.scene.fill(r, 0.0, Color::BLACK.with_alpha(0.3));
            disc(p.scene, mid, 13.0, INK.with_alpha(0.92));
            for i in 0..7 {
                let t = i as f32;
                p.scene.fill(Rect::new(mid.0 - 4.0 + t * 1.3, mid.1 - 6.0 + t * 0.85, 1.6, 12.0 - t * 1.7), 0.0, Color::BLACK);
            }
        }
        Style::Bedside => {
            let hands = Now { hour: String::new(), minute: String::new(), date: String::new(), hands: (-1.0, 1.05) };
            dial(p.scene, mid, r.h * 0.42, &hands, Color::hex(0xffe9d6));
        }
        Style::Tiles => {
            let w = (r.w - 21.0) * 0.55;
            let tile = Rect::new(r.x + 7.0, r.y + 7.0, w, r.h - 14.0);
            p.scene.push_clip(tile, 9.0);
            art(p, Rect::new(tile.x, tile.y - (w - tile.h) * 0.5, w, w), 0.0);
            p.scene.pop_clip();
            let other = Rect::new(tile.right() + 7.0, tile.y, r.right() - tile.right() - 14.0, tile.h);
            p.scene.fill(other, 9.0, Color::hex(0x202024));
            for i in 0..3 {
                bar(p, other.x + 9.0, other.y + 14.0 + i as f32 * 12.0, other.w * [0.7, 0.55, 0.62][i], 5.0, [0.9, 0.45, 0.25][i]);
            }
        }
        Style::Square | Style::Edge => {}
    }
    p.scene.pop_clip();
}
