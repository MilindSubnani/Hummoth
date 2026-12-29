// the stats page, and the recap told as a story a chapter at a time

use super::settings_prefs::animations_enabled;
use super::share::Share;
use super::{moth, Shell};
use crate::gfx::{Align, Color, Rect, Scene, TextStyle, TextSystem};
use crate::i18n::{tr, tr_str};
use crate::pages::local::count_label;
use crate::pages::Covers;
use crate::pages::library::columns;
use crate::theme::{bold, cover_corner, font, title, ACCENT, LIFT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, text_raw, El, Id, Painter, Ui};
use crate::widgets::{filter_capsule, go_with, heading, hover, icon_button};
use mochy_core::library::stats::{Span, Stats, Top};
use mochy_core::youtube::models::SongItem;
use std::f32::consts::{PI, TAU};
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
        if self.span != Span::All {
            // your own moth goes by everything you've ever played
            backend.stats(Span::All, 0);
        }
    }

    // an answer, kept when it's for the span that's showing
    pub fn take(&mut self, found: Stats) {
        if found.label.is_empty() == (self.span == Span::All) {
            self.found = Some(Arc::new(found));
        }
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

// bars with the tallest one lit, their names under them where there's room
fn bars<'a>(values: Vec<(String, f64)>, height: f32, width: f32) -> El<'a> {
    let most = values.iter().map(|v| v.1).fold(0.0, f64::max).max(1.0);
    let count = values.len();
    let every = (count * 34).div_ceil(width.max(100.0) as usize).max(1);
    row().w_full().h(height).gap(if count > 14 { 3.0 } else { 10.0 }).align_end().children(values.into_iter().enumerate().map(|(i, (name, value))| {
        let share = (value / most) as f32;
        let tall = ((height - 28.0) * share).max(2.0);
        let color = if share >= 1.0 { ACCENT } else { TEXT.with_alpha(0.24) };
        col()
            .grow(1.0)
            .min_w(0.0)
            .w(0.0)
            .h_full()
            .justify_end()
            .align_center()
            .gap(9.0)
            .child(div().w_full().h(tall).radius(3.0).bg(color))
            .child(text_raw(if i % every == 0 { name } else { String::new() }, font(14.0, TEXT_SECONDARY).lines(1).align(Align::Center)).size(44.0, 18.0).no_shrink())
    }))
}

// the day as a clock, more arcs standing on an hour the more was heard in it
fn day_ring<'a>(hours: [f64; 24]) -> El<'a> {
    let best = highest(&hours);
    let most = hours[best].max(1.0);
    paint(move |p, r| {
        let look = moth::colours(p.scene);
        let c = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        for (hour, minutes) in hours.iter().enumerate() {
            let at = hour as f32 / 24.0 * TAU - PI * 0.5;
            let arcs = (minutes / most * 10.0).ceil() as usize;
            p.scene.arc(c, 40.0, at, 0.08, 1.0, look.ink.with_alpha(0.2));
            for k in 0..arcs {
                let ink = if hour == best { look.second } else { look.figure };
                p.scene.arc(c, 46.0 + k as f32 * 6.5, at, 0.1, 2.0, ink.with_alpha(0.95 - k as f32 * 0.05));
            }
        }
        for (name, x, y) in [("midnight", 0.0, -128.0), ("6 am", 142.0, 0.0), ("noon", 0.0, 128.0), ("6 pm", -142.0, 0.0)] {
            middle(p, tr_str(name), (c.0 + x, c.1 + y), &font(14.0, TEXT_SECONDARY));
        }
        middle(p, &hour_name(best), c, &title(17.0, TEXT));
    })
    .w_full()
    .h(290.0)
}

fn middle(p: &mut Painter<'_>, words: &str, at: (f32, f32), style: &TextStyle) {
    let (w, h) = p.text.measure(words, style);
    p.scene.text(p.text, words, at.0 - w * 0.5, at.1 - h * 0.5, style);
}

#[allow(clippy::too_many_arguments)]
fn song_row<'a>(ui: &mut Ui, covers: &mut Covers<'_>, me: Id, name: &str, under: &str, cover: &str, side: String, round: bool) -> El<'a> {
    let lit = hover(ui, me);
    let corner = if round { 26.0 } else { cover_corner(8.0) };
    let art = match covers.get(cover, 52.0, 52.0) {
        Some(picture) => image(picture).size(52.0, 52.0).radius(corner).no_shrink(),
        None => div().size(52.0, 52.0).radius(corner).bg(LIFT).no_shrink(),
    };
    row()
        .id(me)
        .w_full()
        .h(68.0)
        .gap(15.0)
        .no_shrink()
        .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(TEXT.with_alpha(0.04 * lit)))
        .child(art)
        .child(col().grow(1.0).min_w(0.0).child(text_raw(name.to_string(), bold(16.0, TEXT).lines(1))).child(text_raw(under.to_string(), font(14.5, TEXT_SECONDARY).lines(1))))
        .child(text_raw(side, font(14.5, TEXT_SECONDARY)).no_shrink())
}

fn plays(n: usize) -> String {
    count_label(n, "play", "plays")
}

fn fact<'a>(value: String, label: impl crate::ui::IntoText<'a>) -> El<'a> {
    col().w(0.0).grow(1.0).min_w(130.0).child(text_raw(value, title(27.0, TEXT).lines(1))).child(text(label, font(15.0, TEXT_SECONDARY)))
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
    let wide = width > 560.0;
    let at = SPANS.iter().position(|x| x.0 == shell.stats.span).unwrap_or(0);
    let name = text(["Your week", "Your month", "Your year", "All your music"][at], title(if wide { 38.0 } else { 31.0 }, TEXT).lines(1)).grow(1.0).min_w(0.0);
    let head = row().w_full().h(48.0).no_shrink().child(name).child(icon_button(ui, id("open-settings"), "settings", (24.0, 24.0), 44.0, 1.0).margin(0.0, -10.0, 0.0, 0.0));
    let page = col().scroll_y(id("stats-page")).no_scrollbar().w_full().h_full().pad(pad.0, pad.1, pad.2, pad.3).child(head);
    let Some(s) = shell.stats.found.clone() else { return page };
    if ui.clicked(id("stats-story")) && s.plays >= STORY_PLAYS {
        shell.stats.story = Some((0, 0.0));
    }

    let spans = filter_capsule(ui, "stats-span", &SPANS.map(|(_, name)| name), at).margin(12.0, 0.0, 0.0, 0.0);
    let mut page = page.child(spans);
    if shell.stats.span != Span::All {
        let step = |ui: &mut Ui, me: &str, glyph: &'static str, on: bool| icon_button(ui, id(me), glyph, (20.0, 20.0), 44.0, 1.0).opacity(if on { 1.0 } else { 0.25 });
        page = page.child(row().w_full().h(48.0).no_shrink().margin(8.0, 0.0, 0.0, 0.0)
            .child(step(ui, "stats-earlier", "arrowLeft", earlier).margin(0.0, 0.0, 0.0, -12.0))
            .child(text_raw(s.label.clone(), bold(16.0, TEXT)))
            .child(step(ui, "stats-later", "arrowRight", shell.stats.back > 0)));
    }
    if s.plays == 0 {
        return page.child(text("Nothing here yet", title(22.0, TEXT)).margin(26.0, 0.0, 6.0, 0.0)).child(text("Play some music and your numbers show up here.", font(16.0, TEXT_SECONDARY)));
    }

    let day = tr_str(DAYS[highest(&s.weekdays)]);
    let change = match s.before {
        Some(before) if before >= 1.0 => {
            let by = ((s.minutes / before - 1.0) * 100.0).round() as i64;
            tr(format!("{}% {} than {}", by.abs(), if by < 0 { "less" } else { "more" }, ["the week before", "the month before", "the year before"][at.min(2)]).into()).into_owned() + ". "
        }
        _ => String::new(),
    };
    let (big, unit) = if s.minutes >= 90.0 { (grouped((s.minutes / 60.0).round() as i64), "hours of music") } else { (grouped(s.minutes.round() as i64), "minutes of music") };
    let loud = tr(format!("{day} was your day.").into()).into_owned();
    page = page
        .child(text_raw(big, title(76.0, TEXT)).margin(12.0, 0.0, 0.0, 0.0))
        .child(text(unit, bold(17.0, TEXT)))
        .child(text_raw(change + &loud, font(16.0, TEXT_SECONDARY)).margin(3.0, 0.0, 0.0, 0.0))
        .child(bars(s.bars.clone(), 172.0, width).margin(22.0, 0.0, 24.0, 0.0))
        .child_if(s.plays >= STORY_PLAYS, || row().w_full().child(go_with(ui, id("stats-story"), Some("play"), "Play your recap", true).grow(if wide { 0.0 } else { 1.0 })))
        .child(
            row().w_full().wrap().gap(22.0).margin(34.0, 0.0, 0.0, 0.0)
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
    let mut song_list = Vec::new();
    for (i, (song, n, _)) in s.top_songs.iter().take(10).enumerate() {
        let me = id_at("stats-song", i);
        if ui.clicked(me) {
            started = Some(i);
        }
        song_list.push(song_row(ui, &mut covers, me, &song.title, &song.artist_names(), &song.thumbnail, plays(*n), false));
    }
    let mut ranked = |ui: &mut Ui, name: &str, tops: &[Top], round: bool| -> Vec<El<'a>> {
        tops.iter().take(10).enumerate().map(|(i, top)| song_row(ui, &mut covers, id_at(name, i), &top.name, &plays(top.plays), &top.cover, time_heard(top.minutes), round)).collect()
    };
    let artists = ranked(ui, "stats-artist", &s.top_artists, true);
    let albums = ranked(ui, "stats-album", &s.top_albums, false);
    if let Some(i) = started {
        shell.play_list(songs, i);
    } else if ui.clicked(id("stats-dj")) {
        shell.dj_with(songs);
    }

    let favourite = s.top_songs.first().and_then(|(song, ..)| Covers::new(&mut shell.images, &shell.backend, scale).get(&song.thumbnail, 130.0, 130.0));
    page = page.child(super::own::section(shell, ui, favourite));
    let across = if wide { 2 } else { 1 };
    let part = |name: &'static str| heading(name).margin(34.0, 0.0, 6.0, 0.0);
    let weekdays = DAYS.iter().zip(s.weekdays).map(|(d, m)| (tr_str(d).chars().take(3).collect(), m)).collect();
    page = page
        .child(part("Most loved")).child_if(!song_list.is_empty(), || row().margin(6.0, 0.0, 8.0, 0.0).child(go_with(ui, id("stats-dj"), Some("dj"), "DJ my top songs", false).h(46.0))).child(columns(song_list, across))
        .child(part("Top artists")).child(columns(artists, across))
        .child(part("Time of day")).child(day_ring(s.hours))
        .child(part("Days of the week")).child(bars(weekdays, 150.0, 280.0).margin(12.0, 0.0, 0.0, 0.0));
    if !albums.is_empty() {
        page = page.child(part("Top albums")).child(columns(albums, across));
    }
    if let Some((song, day, n)) = &s.on_loop {
        let line = tr(format!("You played {} {n} times on {day}.", song.title).into()).into_owned();
        page = page.child(part("On loop")).child(text_raw(line, font(17.0, TEXT_SECONDARY)));
    }
    page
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
        // the number or name the page is about is in the song's own colour
        let ink = if size >= 0.17 { ACCENT } else { TEXT.with_alpha(alpha) };
        let mut style: TextStyle = title(self.unit * size * 0.86, ink).align(Align::Center).wrap(wide);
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

    fn picture(&mut self, picture: Option<crate::gfx::ImageId>, y: f32, side: f32, after: f32) -> f32 {
        let side = self.unit * side;
        let e = seg(self.t, after, after + 0.8);
        let k = 0.8 + 0.2 * e;
        let (center, r) = ((self.area.x + self.area.w * 0.5, y + side * 0.5), side * 0.5 * k);
        let figure = moth::colours(self.scene).figure;
        self.scene.push_opacity(e);
        for i in 0..9 {
            let ring = r + (8.0 + i as f32 * 11.0) * self.unit / 393.0 * e;
            self.scene.stroke(Rect::new(center.0 - ring, center.1 - ring, ring * 2.0, ring * 2.0), ring, 1.0, figure.with_alpha(0.36 - i as f32 * 0.04));
        }
        moth::disc(self.scene, &[picture.map(|p| (p, 1.0))], center, r, 0.0);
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
    // every page is lit by another of the songs
    let lit = s.top_songs.get(chapter as usize % s.top_songs.len().max(1)).map(|t| t.0.thumbnail.clone()).unwrap_or_default();
    let scale = scene.scale();
    let _ = shell.images.get(&shell.backend, &lit, 128.0, 128.0, scale);
    let look = shell.images.look(&lit).unwrap_or(crate::look::HOUSE);
    let worn = scene.look.replace(look);
    let unit = area.w.min(area.h * 0.62);
    let drift = (t.min(30.0) * 0.4).sin() * unit * 0.1;
    moth::room(scene, area, &look, (area.x + area.w * 0.7 + drift, area.y + area.h * 0.14), (area.w.max(area.h) * 0.8, area.h * 0.9));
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
                p.scene.fill(Rect::new(area.x + (area.w - wide) * 0.5 + i as f32 * each, y + tall - h, each * 0.62, h), each * 0.31, if i == hour { ACCENT } else { TEXT.with_alpha(0.35) });
            }
        }
        Chapter::Artist => {
            if let Some(top) = s.top_artists.first() {
                let picture = cover(shell, &top.cover, 0.56);
                let mut p = Page { scene, text: text_system, area, unit, t };
                let y = p.say(tr_str("Your top artist"), mid - unit * 0.6, 0.06, 0.8, 0.0);
                let y = p.picture(picture, y + unit * 0.05, 0.56, 0.3);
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
                let y = p.picture(picture, y + unit * 0.05, 0.6, 0.3);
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
                let y = p.picture(picture, y + unit * 0.06, 0.4, 0.8);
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
            let y = p.picture(art, y + unit * 0.05, 0.42, 0.2) + unit * 0.07;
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
    scene.look = worn;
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
