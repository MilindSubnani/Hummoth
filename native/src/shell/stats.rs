// the stats page, and the recap told as a story a chapter at a time

use super::settings_prefs::animations_enabled;
use super::share::Share;
use super::Shell;
use crate::gfx::{Align, Color, Fill, Rect, Scene, TextStyle, TextSystem};
use crate::i18n::{tr, tr_str};
use crate::pages::local::count_label;
use crate::pages::Covers;
use crate::theme::{bold, cover_corner, font, ACCENT, ACCENT_INK, BORDER_SUBTLE, SURFACE, SURFACE_HOVER, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{bounce, hover};
use mochy_core::library::stats::{Span, Stats, Top};
use mochy_core::youtube::models::SongItem;
use std::sync::Arc;

const SPANS: [(Span, &str); 4] = [(Span::Week, "Week"), (Span::Month, "Month"), (Span::Year, "Year"), (Span::All, "All time")];
// too few plays make a sad story
const STORY_PLAYS: usize = 5;
const CHAPTER_SECS: f32 = 6.0;

pub(crate) struct StatsUi {
    pub span: Span,
    pub back: u32,
    pub found: Option<Arc<Stats>>,
    // the story's chapter and how far through it is, none while it's closed
    pub story: Option<(usize, f32)>,
}

impl Default for StatsUi {
    fn default() -> Self {
        Self { span: Span::Month, back: 0, found: None, story: None }
    }
}

impl StatsUi {
    pub fn ask(&mut self, backend: &crate::backend::Backend) {
        backend.stats(self.span, self.back);
    }
}

fn time_heard(minutes: f64) -> String {
    let m = minutes.round() as i64;
    if m >= 60 { format!("{}h {}m", m / 60, m % 60) } else { format!("{m}m") }
}

// 12345 as 12,345
fn grouped(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn hour_name(hour: usize) -> String {
    format!("{} {}", if hour % 12 == 0 { 12 } else { hour % 12 }, if hour < 12 { "AM" } else { "PM" })
}

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

fn highest(values: &[f64]) -> usize {
    values.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i)
}

fn card<'a>(title: &'static str) -> El<'a> {
    col().grow(1.0).min_w(300.0).p(18.0).gap(12.0).radius(18.0).bg(SURFACE).stroke(1.0, BORDER_SUBTLE).child(text(title, bold(14.0, TEXT_SECONDARY)))
}

// bars with the tallest one lit, their names under them where there's room
fn bars<'a>(values: Vec<(String, f64)>, height: f32, width: f32) -> El<'a> {
    let most = values.iter().map(|v| v.1).fold(0.0, f64::max).max(1.0);
    let count = values.len();
    let every = (count * 34).div_ceil(width.max(100.0) as usize).max(1);
    row().w_full().h(height).gap(if count > 14 { 2.0 } else { 6.0 }).align_end().children(values.into_iter().enumerate().map(|(i, (name, value))| {
        let share = (value / most) as f32;
        let tall = ((height - 18.0) * share).max(3.0);
        let color = if share >= 1.0 { ACCENT } else { Color::WHITE.with_alpha(0.16 + 0.3 * share) };
        col()
            .grow(1.0)
            .min_w(0.0)
            .w(0.0)
            .h_full()
            .justify_end()
            .align_center()
            .gap(4.0)
            .child(div().w_full().max_w(44.0).h(tall).radius(4.0).bg(color))
            .child(text_raw(if i % every == 0 { name } else { String::new() }, font(10.0, TEXT_TERTIARY).lines(1).align(Align::Center)).size(40.0, 12.0).no_shrink())
    }))
}

fn song_row<'a>(ui: &mut Ui, covers: &mut Covers<'_>, me: Id, at: usize, name: &str, under: &str, cover: &str, side: String, round: bool) -> El<'a> {
    let lit = hover(ui, me);
    let corner = if round { 22.0 } else { cover_corner(8.0) };
    let art = match covers.get(cover, 44.0, 44.0) {
        Some(picture) => image(picture).size(44.0, 44.0).radius(corner).no_shrink(),
        None => div().size(44.0, 44.0).radius(corner).bg(SURFACE_HOVER).no_shrink(),
    };
    row()
        .id(me)
        .w_full()
        .px(6.0)
        .py(5.0)
        .gap(12.0)
        .radius(10.0)
        .align_center()
        .bg(SURFACE_HOVER.with_alpha(lit))
        .child(text(format!("{at}"), bold(13.0, TEXT_TERTIARY)).w(20.0).no_shrink())
        .child(art)
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text_raw(name.to_string(), bold(14.0, TEXT).lines(1))).child(text_raw(under.to_string(), font(12.0, TEXT_SECONDARY).lines(1))))
        .child(text_raw(side, font(12.0, TEXT_SECONDARY)).no_shrink())
}

fn plays(n: usize) -> String {
    count_label(n, "play", "plays")
}

fn fact<'a>(value: String, label: impl crate::ui::IntoText<'a>) -> El<'a> {
    col().gap(3.0).min_w(120.0).grow(1.0).child(text_raw(value, bold(24.0, TEXT).tracking(-0.03).lines(1))).child(text(label, font(12.0, TEXT_SECONDARY)))
}

fn button<'a>(ui: &mut Ui, me: Id, glyph: Option<&'static str>, label: impl crate::ui::IntoText<'a>, strong: bool) -> El<'a> {
    let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.96));
    let ink = if strong { ACCENT_INK } else { TEXT };
    row()
        .id(me)
        .h(38.0)
        .px(16.0)
        .gap(8.0)
        .radius(19.0)
        .align_center()
        .no_shrink()
        .scale(press)
        .bg(if strong { ACCENT } else { SURFACE.lerp(SURFACE_HOVER, lit) })
        .stroke(1.0, BORDER_SUBTLE)
        .child_opt(glyph.map(|g| icon(g, 13.0, ink)))
        .child(text(label, bold(13.0, ink)))
}

pub(super) fn page<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, pad: (f32, f32, f32, f32), width: f32) -> El<'a> {
    for (i, (span, _)) in SPANS.iter().enumerate() {
        if ui.clicked(id_at("stats-span", i)) && shell.stats.span != *span {
            (shell.stats.span, shell.stats.back) = (*span, 0);
            shell.stats.ask(&shell.backend);
        }
    }
    let earlier = shell.stats.found.as_ref().is_some_and(|s| s.has_earlier) && shell.stats.span != Span::All;
    if ui.clicked(id("stats-earlier")) && earlier {
        shell.stats.back += 1;
        shell.stats.ask(&shell.backend);
    }
    if ui.clicked(id("stats-later")) && shell.stats.back > 0 {
        shell.stats.back -= 1;
        shell.stats.ask(&shell.backend);
    }
    let Some(s) = shell.stats.found.clone() else {
        return col().w_full().h_full().pad(pad.0, pad.1, pad.2, pad.3).child(text("Stats", bold(26.0, TEXT)));
    };
    if ui.clicked(id("stats-story")) && s.plays >= STORY_PLAYS {
        shell.stats.story = Some((0, 0.0));
    }

    let mut spans = row().gap(6.0).wrap();
    for (i, (span, name)) in SPANS.iter().enumerate() {
        let me = id_at("stats-span", i);
        let on = shell.stats.span == *span;
        let lit = hover(ui, me);
        spans = spans.child(row().id(me).h(34.0).px(15.0).radius(17.0).align_center().bg(if on { ACCENT } else { SURFACE.lerp(SURFACE_HOVER, lit) }).child(text(*name, bold(13.0, if on { ACCENT_INK } else { TEXT }))));
    }
    let arrow = |ui: &mut Ui, me: Id, glyph: &'static str, on: bool| {
        let lit = hover(ui, me);
        row().id(me).size(34.0, 34.0).radius(17.0).center().bg(SURFACE_HOVER.with_alpha(lit)).opacity(if on { 1.0 } else { 0.3 }).child(icon(glyph, 14.0, TEXT))
    };
    let mut head = row().w_full().wrap().gap(12.0).align_center().justify_between().child(spans);
    if shell.stats.span != Span::All {
        let (a, b) = (arrow(ui, id("stats-earlier"), "arrowLeft", earlier), arrow(ui, id("stats-later"), "arrowRight", shell.stats.back > 0));
        head = head.child(row().gap(8.0).align_center().child(a).child(text_raw(s.label.clone(), bold(15.0, TEXT))).child(b));
    }
    let page = col().scroll_y(id("stats-page")).w_full().h_full().pad(pad.0, pad.1, pad.2, pad.3).gap(16.0).child(text("Stats", bold(26.0, TEXT))).child(head);
    if s.plays == 0 {
        return page.child(col().w_full().p(28.0).radius(18.0).bg(SURFACE).gap(6.0).child(text("Nothing here yet", bold(18.0, TEXT))).child(text("Play some music and your stats show up here.", font(13.5, TEXT_SECONDARY))));
    }

    let change = match s.before {
        Some(before) if before >= 1.0 => {
            let by = ((s.minutes / before - 1.0) * 100.0).round() as i64;
            let than = ["the week before", "the month before", "the year before"][SPANS.iter().position(|x| x.0 == shell.stats.span).unwrap_or(0).min(2)];
            tr(format!("{}% {} than {than}", by.abs(), if by < 0 { "less" } else { "more" }).into()).into_owned()
        }
        _ => String::new(),
    };
    let total = card("Time listened")
        .child(
            row().w_full().wrap().gap(14.0).align_end().justify_between()
                .child(col().gap(2.0).child(text_raw(time_heard(s.minutes), bold(46.0, TEXT).tracking(-0.05))).child(text_raw(change, font(13.0, TEXT_SECONDARY))))
                .child_if(s.plays >= STORY_PLAYS, || button(ui, id("stats-story"), Some("play"), "Play your recap", true)),
        )
        .child(bars(s.bars.clone(), 120.0, width - 36.0));
    let facts = card("In numbers").child(
        row().w_full().wrap().gap(18.0)
            .child(fact(grouped(s.plays as i64), "plays"))
            .child(fact(grouped(s.songs as i64), "different songs"))
            .child(fact(grouped(s.artists as i64), "artists"))
            .child(fact(grouped(s.new_songs as i64), "new songs found"))
            .child(fact(count_label(s.streak, "day", "days"), "longest streak"))
            .child_opt(s.busiest.as_ref().map(|(day, minutes)| fact(day.clone(), format!("{} · {}", tr_str("busiest day"), time_heard(*minutes))))),
    );

    let songs: Vec<SongItem> = s.top_songs.iter().map(|t| t.0.clone()).collect();
    let mut started = None;
    let mut covers = Covers::new(&mut shell.images, &shell.backend, scale);
    let mut song_list = col().w_full().gap(2.0);
    for (i, (song, n, _)) in s.top_songs.iter().take(10).enumerate() {
        let me = id_at("stats-song", i);
        if ui.clicked(me) {
            started = Some(i);
        }
        song_list = song_list.child(song_row(ui, &mut covers, me, i + 1, &song.title, &song.artist_names(), &song.thumbnail, plays(*n), false));
    }
    let mut ranked = |ui: &mut Ui, name: &str, tops: &[Top], round: bool| {
        tops.iter().take(10).enumerate().fold(col().w_full().gap(2.0), |list, (i, top)| list.child(song_row(ui, &mut covers, id_at(name, i), i + 1, &top.name, &plays(top.plays), &top.cover, time_heard(top.minutes), round)))
    };
    let artists = ranked(ui, "stats-artist", &s.top_artists, true);
    let albums = ranked(ui, "stats-album", &s.top_albums, false);
    if let Some(i) = started {
        shell.play_list(songs, i);
    }

    let weekdays = DAYS.iter().zip(s.weekdays).map(|(d, m)| (tr_str(d).chars().take(3).collect(), m)).collect();
    let hours = (0..24).map(|h| (if h % 6 == 0 { hour_name(h) } else { String::new() }, s.hours[h])).collect();
    let pair = |a: El<'a>, b: El<'a>| if width > 700.0 { row().w_full().align_start().gap(16.0).child(a.w(0.0)).child(b.w(0.0)) } else { col().w_full().gap(16.0).child(a.w_full()).child(b.w_full()) };
    let mut out = page
        .child(total.w_full())
        .child(facts.w_full())
        .child(pair(card("Top songs").child(song_list), card("Top artists").child(artists)))
        .child(pair(card("Days of the week").child(bars(weekdays, 110.0, 280.0)), card("Time of day").child(bars(hours, 110.0, 24.0 * 34.0))));
    if !s.top_albums.is_empty() {
        out = out.child(card("Top albums").w_full().child(albums));
    }
    if let Some((song, day, n)) = &s.on_loop {
        let line = tr(format!("You played {} {n} times on {day}.", song.title).into()).into_owned();
        out = out.child(card("On loop").w_full().child(text_raw(line, bold(18.0, TEXT))));
    }
    out
}

// the story

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chapter {
    Hello,
    Minutes,
    When,
    Artist,
    Artists,
    Song,
    Songs,
    Loop,
    New,
    Streak,
    Summary,
}

// only the chapters there's something to say in
pub(crate) fn chapters(s: &Stats) -> Vec<Chapter> {
    let mut all = vec![Chapter::Hello, Chapter::Minutes, Chapter::When];
    if !s.top_artists.is_empty() {
        all.push(Chapter::Artist);
    }
    if s.top_artists.len() > 2 {
        all.push(Chapter::Artists);
    }
    all.push(Chapter::Song);
    if s.top_songs.len() > 2 {
        all.push(Chapter::Songs);
    }
    if s.on_loop.is_some() {
        all.push(Chapter::Loop);
    }
    if s.new_songs > 0 && s.has_earlier {
        all.push(Chapter::New);
    }
    if s.streak > 1 {
        all.push(Chapter::Streak);
    }
    all.push(Chapter::Summary);
    all
}

const PAPER: [(Color, Color); 6] = [
    (Color::hex(0xff7a45), Color::hex(0x5b1a5e)),
    (Color::hex(0x2dd4a7), Color::hex(0x0b3b5a)),
    (Color::hex(0x8b7bff), Color::hex(0x2a1259)),
    (Color::hex(0xffc24b), Color::hex(0xb0364a)),
    (Color::hex(0x4aa8ff), Color::hex(0x173a8a)),
    (Color::hex(0xff6f91), Color::hex(0x5a1440)),
];

// the running story over the whole window, taps move it along and the picture button saves the page
pub(super) fn story(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let (Some((at, through)), Some(s)) = (shell.stats.story, shell.stats.found.clone()) else { return };
    let all = chapters(&s);
    let at = at.min(all.len() - 1);
    let held = ui.dragging(id("story-back")) || ui.dragging(id("story-on"));
    let mut through = if held { through } else { through + ui.dt() / CHAPTER_SECS };
    let mut next = at;
    if ui.clicked(id("story-back")) {
        (next, through) = (at.saturating_sub(1), 0.0);
    } else if ui.clicked(id("story-on")) || through >= 1.0 {
        if at + 1 < all.len() {
            (next, through) = (at + 1, 0.0);
        } else {
            // the last page stays until it's closed
            through = 1.0;
        }
    }
    if ui.clicked(id("story-close")) || (ui.clicked(id("story-on")) && at + 1 == all.len()) {
        shell.stats.story = None;
        return;
    }
    if ui.clicked(id("story-share")) {
        shell.share = Some(Share::Recap(all[at]));
    }
    shell.stats.story = Some((next, through));
    if through < 1.0 {
        ui.keep_moving();
    }

    let t = if animations_enabled(&shell.settings) { through * CHAPTER_SECS } else { 99.0 };
    chapter(shell, scene, text_system, Rect::new(0.0, 0.0, w, h), &s, all[at], t);
    let (left, right) = (div().id(id("story-back")).w_full().h_full(), div().id(id("story-on")).w_full().h_full());
    ui.render(scene, text_system, left, Rect::new(0.0, 80.0, w * 0.33, h - 80.0));
    ui.render(scene, text_system, right, Rect::new(w * 0.33, 80.0, w * 0.67, h - 80.0));

    // clear of the window's own buttons on a computer
    let top = shell.insets.top + if crate::system::MOBILE { 16.0 } else { 54.0 };
    let gap = 5.0;
    let each = (w - 48.0 - gap * (all.len() - 1) as f32) / all.len() as f32;
    for i in 0..all.len() {
        let x = 24.0 + i as f32 * (each + gap);
        let done = if i < at { 1.0 } else if i == at { through } else { 0.0 };
        scene.fill(Rect::new(x, top, each, 3.0), 1.5, Color::WHITE.with_alpha(0.25));
        scene.fill(Rect::new(x, top, each * done, 3.0), 1.5, Color::WHITE);
    }
    let disc = |ui: &mut Ui, me: Id, glyph: &'static str| {
        let lit = hover(ui, me);
        row().id(me).size(38.0, 38.0).radius(19.0).center().bg(Color::BLACK.with_alpha(0.22 + 0.2 * lit)).child(icon(glyph, 15.0, Color::WHITE))
    };
    let buttons = row().w_full().h_full().justify_end().gap(8.0).child(disc(ui, id("story-share"), "share")).child(disc(ui, id("story-close"), "close"));
    ui.render(scene, text_system, buttons, Rect::new(w - 124.0, top + 14.0, 100.0, 38.0));
}

// eased 0 to 1 between two moments of a chapter
fn seg(t: f32, from: f32, to: f32) -> f32 {
    1.0 - (1.0 - ((t - from) / (to - from)).clamp(0.0, 1.0)).powi(3)
}

struct Page<'a, 'b> {
    scene: &'a mut Scene,
    text: &'b mut TextSystem,
    area: Rect,
    // everything is measured in this, so the same page works on a phone, a wide window and a saved picture
    unit: f32,
    t: f32,
}

impl Page<'_, '_> {
    // one block of words in the middle column, rising into place, and how far down it ends
    fn say(&mut self, words: &str, y: f32, size: f32, alpha: f32, after: f32) -> f32 {
        let wide = (self.unit * 0.86).min(self.area.w * 0.9);
        let mut style: TextStyle = bold(self.unit * size, Color::WHITE.with_alpha(alpha)).tracking(-0.04).align(Align::Center).wrap(wide);
        style.line_height = 1.08;
        // a long word gets smaller letters rather than breaking in two
        let longest = words.split_whitespace().map(|word| self.text.measure(word, &style.clone().wrap(f32::MAX)).0).fold(0.0, f32::max);
        style.size *= (wide * 0.97 / longest.max(1.0)).min(1.0);
        let tall = self.text.measure(words, &style).1;
        let e = seg(self.t, after, after + 0.7);
        self.scene.push_opacity(e);
        self.scene.text(self.text, words, self.area.x + (self.area.w - wide) * 0.5, y + self.unit * 0.05 * (1.0 - e), &style);
        self.scene.pop_opacity();
        y + tall
    }

    fn picture(&mut self, picture: Option<crate::gfx::ImageId>, y: f32, side: f32, round: bool, after: f32) -> f32 {
        let side = self.unit * side;
        let e = seg(self.t, after, after + 0.8);
        let k = 0.8 + 0.2 * e;
        let at = Rect::new(self.area.x + (self.area.w - side * k) * 0.5, y + side * (1.0 - k) * 0.5, side * k, side * k);
        let corner = if round { at.w * 0.5 } else { self.unit * 0.035 };
        self.scene.push_opacity(e);
        self.scene.soft(at.translate(0.0, self.unit * 0.03), corner, self.unit * 0.08, Color::BLACK.with_alpha(0.35));
        match picture {
            Some(p) => self.scene.image(p, at, corner, 1.0),
            None => self.scene.fill(at, corner, Color::WHITE.with_alpha(0.15)),
        }
        self.scene.pop_opacity();
        y + side
    }

    fn list(&mut self, rows: Vec<(String, String, Option<crate::gfx::ImageId>)>, y: f32, round: bool, after: f32) {
        let wide = (self.unit * 0.84).min(self.area.w * 0.9);
        let x = self.area.x + (self.area.w - wide) * 0.5;
        let tall = self.unit * 0.135;
        for (i, (name, side, picture)) in rows.into_iter().enumerate() {
            let e = seg(self.t, after + i as f32 * 0.22, after + 0.7 + i as f32 * 0.22);
            let y = y + i as f32 * tall + self.unit * 0.04 * (1.0 - e);
            let art = tall * 0.8;
            self.scene.push_opacity(e);
            self.scene.text(self.text, &format!("{}", i + 1), x, y + art * 0.26, &bold(self.unit * 0.05, Color::WHITE.with_alpha(0.6)));
            let at = Rect::new(x + self.unit * 0.075, y, art, art);
            let corner = if round { art * 0.5 } else { art * 0.14 };
            match picture {
                Some(p) => self.scene.image(p, at, corner, 1.0),
                None => self.scene.fill(at, corner, Color::WHITE.with_alpha(0.15)),
            }
            let room = wide - self.unit * 0.075 - art - self.unit * 0.03;
            let from = at.right() + self.unit * 0.03;
            self.scene.text(self.text, &name, from, y + art * 0.08, &bold(self.unit * 0.044, Color::WHITE).wrap(room).lines(1));
            self.scene.text(self.text, &side, from, y + art * 0.56, &font(self.unit * 0.034, Color::WHITE.with_alpha(0.72)).wrap(room).lines(1));
            self.scene.pop_opacity();
        }
    }
}

// one page of the story t seconds in, drawn the same for the window and for a saved picture
pub(super) fn chapter(shell: &mut Shell, scene: &mut Scene, text_system: &mut TextSystem, area: Rect, s: &Stats, chapter: Chapter, t: f32) -> bool {
    let (light, deep) = PAPER[chapter as usize % PAPER.len()];
    scene.fill(area, 0.0, Fill::Linear { from: (area.x, area.y), to: (area.right(), area.bottom()), start: light, end: deep });
    let unit = area.w.min(area.h * 0.62);
    // two slow lights drifting over the paper
    for (i, (x, y)) in [(0.2, 0.25), (0.85, 0.7)].into_iter().enumerate() {
        let sway = (t.min(30.0) * 0.4 + i as f32 * 2.0).sin() * unit * 0.08;
        let r = unit * 0.42;
        scene.soft(Rect::new(area.x + area.w * x - r + sway, area.y + area.h * y - r - sway, r * 2.0, r * 2.0), r, unit * 0.5, if i == 0 { Color::WHITE.with_alpha(0.13) } else { Color::BLACK.with_alpha(0.16) });
    }
    let scale = scene.scale();
    // whether every cover on the page has arrived, which a saved picture waits for
    let mut whole = true;
    let mut cover = |shell: &mut Shell, url: &str, side: f32| {
        let found = shell.images.get(&shell.backend, url, side * unit, side * unit, scale);
        whole &= found.is_some() || url.is_empty();
        found
    };
    let mid = area.y + area.h * 0.5;
    let span = if s.label.is_empty() { tr_str("All time").to_string() } else { s.label.clone() };
    let top_song = s.top_songs.first();
    match chapter {
        Chapter::Hello => {
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("Your music in"), mid - unit * 0.24, 0.07, 0.8, 0.1);
            p.say(&span, y + unit * 0.01, 0.19, 1.0, 0.45);
        }
        Chapter::Minutes => {
            let shown = (s.minutes * f64::from(seg(t, 0.4, 2.4))).round() as i64;
            let days = s.minutes / 1440.0;
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("You listened for"), mid - unit * 0.32, 0.065, 0.8, 0.0);
            let y = p.say(&grouped(shown), y, 0.27, 1.0, 0.25);
            let y = p.say(tr_str("minutes"), y - unit * 0.02, 0.075, 1.0, 0.5);
            if days >= 1.0 {
                p.say(&tr(format!("That's {days:.1} days without a break.").into()), y + unit * 0.06, 0.05, 0.8, 2.2);
            }
        }
        Chapter::When => {
            let (day, hour) = (highest(&s.weekdays), highest(&s.hours));
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("Your day for music was"), mid - unit * 0.52, 0.06, 0.8, 0.0);
            let y = p.say(tr_str(DAYS[day]), y, 0.17, 1.0, 0.25);
            let y = p.say(&tr(format!("around {}", hour_name(hour)).into()), y + unit * 0.01, 0.075, 0.9, 0.7) + unit * 0.09;
            let most = s.hours.iter().copied().fold(1.0, f64::max);
            let (wide, tall) = (unit * 0.84, unit * 0.3);
            let each = wide / 24.0;
            for (i, minutes) in s.hours.iter().enumerate() {
                let share = (minutes / most) as f32 * seg(t, 1.0 + i as f32 * 0.03, 1.8 + i as f32 * 0.03);
                let h = (tall * share).max(each * 0.5);
                p.scene.fill(Rect::new(area.x + (area.w - wide) * 0.5 + i as f32 * each, y + tall - h, each * 0.62, h), each * 0.31, Color::WHITE.with_alpha(if i == hour { 1.0 } else { 0.4 }));
            }
        }
        Chapter::Artist => {
            if let Some(top) = s.top_artists.first() {
                let picture = cover(shell, &top.cover, 0.56);
                let mut p = Page { scene, text: text_system, area, unit, t };
                let y = p.say(tr_str("Your top artist"), mid - unit * 0.6, 0.06, 0.8, 0.0);
                let y = p.picture(picture, y + unit * 0.05, 0.56, true, 0.3);
                let y = p.say(&top.name, y + unit * 0.06, 0.12, 1.0, 0.8);
                p.say(&format!("{} · {}", plays(top.plays), time_heard(top.minutes)), y + unit * 0.02, 0.05, 0.8, 1.3);
            }
        }
        Chapter::Artists => {
            let rows = s.top_artists.iter().take(5).map(|a| (a.name.clone(), plays(a.plays), cover(shell, &a.cover, 0.12))).collect();
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("The artists you came back to"), mid - unit * 0.55, 0.075, 1.0, 0.0);
            p.list(rows, y + unit * 0.07, true, 0.4);
        }
        Chapter::Song => {
            if let Some((song, n, _)) = top_song {
                let picture = cover(shell, &song.thumbnail, 0.6);
                let mut p = Page { scene, text: text_system, area, unit, t };
                let y = p.say(tr_str("Your song"), mid - unit * 0.62, 0.06, 0.8, 0.0);
                let y = p.picture(picture, y + unit * 0.05, 0.6, false, 0.3);
                let y = p.say(&song.title, y + unit * 0.06, 0.1, 1.0, 0.8);
                p.say(&format!("{} · {}", song.artist_names(), plays(*n)), y + unit * 0.02, 0.048, 0.8, 1.2);
            }
        }
        Chapter::Songs => {
            let rows = s.top_songs.iter().take(5).map(|(song, n, _)| (song.title.clone(), format!("{} · {}", song.artist_names(), plays(*n)), cover(shell, &song.thumbnail, 0.12))).collect();
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("Your top songs"), mid - unit * 0.5, 0.09, 1.0, 0.0);
            p.list(rows, y + unit * 0.06, false, 0.4);
        }
        Chapter::Loop => {
            if let Some((song, day, n)) = &s.on_loop {
                let picture = cover(shell, &song.thumbnail, 0.4);
                let mut p = Page { scene, text: text_system, area, unit, t };
                let y = p.say(day, mid - unit * 0.6, 0.06, 0.8, 0.0);
                let y = p.say(&tr(format!("{n} times in one day").into()), y + unit * 0.01, 0.12, 1.0, 0.3);
                let y = p.picture(picture, y + unit * 0.06, 0.4, false, 0.8);
                p.say(&song.title, y + unit * 0.05, 0.075, 1.0, 1.2);
            }
        }
        Chapter::New => {
            let shown = (s.new_songs as f32 * seg(t, 0.3, 1.8)).round() as i64;
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("You found"), mid - unit * 0.3, 0.065, 0.8, 0.0);
            let y = p.say(&grouped(shown), y, 0.26, 1.0, 0.2);
            let y = p.say(tr_str("new songs"), y - unit * 0.02, 0.075, 1.0, 0.5);
            if s.new_artists > 0 {
                p.say(&tr(format!("and {} new artists", s.new_artists).into()), y + unit * 0.04, 0.055, 0.8, 1.6);
            }
        }
        Chapter::Streak => {
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(tr_str("Music every day for"), mid - unit * 0.28, 0.062, 0.8, 0.0);
            let y = p.say(&s.streak.to_string(), y, 0.3, 1.0, 0.25);
            p.say(tr_str("days in a row"), y - unit * 0.02, 0.07, 1.0, 0.6);
        }
        Chapter::Summary => {
            let art = top_song.and_then(|(song, ..)| cover(shell, &song.thumbnail, 0.42));
            let mut p = Page { scene, text: text_system, area, unit, t };
            let y = p.say(&span, mid - unit * 0.72, 0.1, 1.0, 0.0);
            let y = p.picture(art, y + unit * 0.05, 0.42, false, 0.2) + unit * 0.07;
            let mut lines = vec![(tr_str("Listened"), time_heard(s.minutes)), (tr_str("Songs"), grouped(s.songs as i64))];
            lines.extend(s.top_artists.first().map(|a| (tr_str("Top artist"), a.name.clone())));
            lines.extend(top_song.map(|(song, ..)| (tr_str("Top song"), song.title.clone())));
            let wide = unit * 0.76;
            let x = area.x + (area.w - wide) * 0.5;
            for (i, (label, value)) in lines.into_iter().enumerate() {
                let y = y + i as f32 * unit * 0.09;
                let e = seg(t, 0.5 + i as f32 * 0.2, 1.2 + i as f32 * 0.2);
                p.scene.push_opacity(e);
                p.scene.text(p.text, label, x, y, &font(unit * 0.042, Color::WHITE.with_alpha(0.7)));
                let style = bold(unit * 0.046, Color::WHITE).lines(1).align(Align::Right).wrap(wide * 0.68);
                p.scene.text(p.text, &value, x + wide * 0.32, y, &style);
                p.scene.pop_opacity();
            }
        }
    }
    whole
}

// the mark at the foot of a saved picture
pub(super) fn signature<'a>(size: f32) -> El<'a> {
    row().w_full().h_full().center().gap(size * 0.5).opacity(0.75).child(icon("hummoth", size * 1.5, Color::WHITE)).child(text("Hummoth", bold(size, Color::WHITE)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_easily() {
        assert_eq!((grouped(7), grouped(1234), grouped(1234567)), ("7".into(), "1,234".into(), "1,234,567".into()));
        assert_eq!((time_heard(59.4), time_heard(61.0)), ("59m".into(), "1h 1m".into()));
        assert_eq!((hour_name(0), hour_name(13)), ("12 AM".into(), "1 PM".into()));
    }

    #[test]
    fn the_story_skips_what_there_is_nothing_to_say_about() {
        let short = chapters(&Stats::default());
        assert_eq!(short, [Chapter::Hello, Chapter::Minutes, Chapter::When, Chapter::Song, Chapter::Summary]);
        assert!(chapters(&Stats { streak: 4, new_songs: 3, has_earlier: true, ..Stats::default() }).contains(&Chapter::New));
    }
}
