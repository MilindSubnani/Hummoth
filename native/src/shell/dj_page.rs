// the dj's own page: how the night should feel before a set, and in the middle of one the two songs as records with four strands changing hands between them

use super::settings_prefs::{animations_enabled, pref_bool};
use super::sheet::{centred, dj_with, panel, scrim};
use super::{moth, Metrics, Shell};
use crate::backend::{CollectionId, LOCAL_LIKED_ID};
use crate::dj::plan::{self, Mix, Urge};
use crate::dj::split::{BASS, DRUMS, REST, VOICE};
use crate::gfx::{Color, Fill, ImageId, Rect, Scene, Strand, TextSystem};
use crate::look::{Look, HOUSE};
use crate::theme::{bold, cover_corner, font, title, ACCENT, ACCENT_INK, LIFT, LINE, SURFACE, TEXT, TEXT_SECONDARY};
use crate::transport::play_glyph;
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, text_raw, El, Id, Ui};
use crate::widgets::{bounce, filter_capsule, go, go_with, heading, hover, icon_button, line, list_row, slider, text_field, toggle_switch, word_button, TextFieldOpts};
use mochy_core::youtube::models::{SongItem, YTItem};
use serde_json::json;
use std::f32::consts::PI;

// set lengths in minutes, 0 plays on until it's stopped
const LENGTHS: [(u32, &str); 4] = [(30, "30 min"), (60, "1 hour"), (120, "2 hours"), (0, "Non-stop")];
const SHAPES: [&str; 3] = ["A slow climb", "Party", "Dinner"];
// how long the button's held before it's a build up and not a tap
const HELD: f32 = 0.35;
// how long the records take to move over once a song has left
const SHIFT_SECS: f32 = 1.05;

#[derive(Clone, Default)]
struct View {
    // the two songs last shown, and the cover of the one on its way out
    left: String,
    right: String,
    gone: String,
    moved: Option<f32>,
    // when the big button went down, and whether that became a build up
    pressed: Option<f32>,
    building: bool,
    dropped: Option<f32>,
    how: bool,
}

// a night to start from, the first one being the dj's own when nobody has drawn anything
fn shape(at: usize) -> Vec<f32> {
    let n = plan::NIGHT.len();
    let along = |f: &dyn Fn(f32) -> f32| (0..n).map(|i| f(i as f32 / (n - 1) as f32).clamp(0.05, 0.97)).collect();
    match at {
        0 => Vec::new(),
        1 => along(&|u| 0.5 + 0.3 * (u * 14.0 - 1.2).sin() * (0.6 + u * 0.5) + 0.14 * u),
        _ => along(&|u| 0.2 + 0.09 * (u * 9.0).sin() + 0.1 * u),
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// the room at the page's sides, and what its songs and pictures can run out to
struct Page {
    side: f32,
    wide: f32,
    short: bool,
    desk: bool,
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, main: Rect, side: Option<Rect>, m: &Metrics) {
    let mut view = ui.memory::<View>(id("dj-view")).clone();
    let page = Page { side: if m.phone { 24.0 } else { 36.0 }, wide: main.w, short: main.h < 720.0, desk: !m.phone };
    let top = if m.phone { m.safe_top + 14.0 } else { 38.0 };
    let foot = if m.phone { 24.0 } else { 36.0 };
    let live = shell.dj.on();
    // a computer has a side to put what's coming in
    let beside = side.filter(|_| live);
    if !live && (shell.ready.open || shell.train.open) {
        let (name, inside) = if shell.train.open { ("dj-train", super::train::page(shell, ui, scene.scale(), page.desk)) } else { ("dj-ready", super::ready::page(shell, ui, scene.scale(), page.desk)) };
        let body = col().w_full().h_full().scroll_y(id(name)).no_scrollbar().pad(top - 10.0, page.side, foot, page.side).children(inside);
        return ui.render(scene, text_system, if page.desk { row().w_full().h_full().child(body.max_w(720.0)) } else { body }, main);
    }
    if let Some(step) = shell.asks.step.filter(|_| !live) {
        let side = if page.desk { 40.0 } else { page.side };
        let inside = if m.phone { Rect::from_edges(main.x, m.safe_top + 4.0, main.right(), super::phone::foot_top(shell, m) - 6.0) } else { main };
        let asked = super::asks::page(shell, ui, step, (inside.h, side, page.desk), main.w);
        return ui.render(scene, text_system, asked, inside);
    }
    let mut body = col().w_full().h_full().scroll_y(id(if live { "dj-live" } else { "dj-page" })).no_scrollbar().pad(top, page.side, foot, page.side);
    body = if live { body.children(on_air(shell, ui, scene.scale(), &page, &mut view, beside.is_none())) } else { body.children(before(shell, ui, scene.scale(), &page, &mut view)) };
    ui.render(scene, text_system, body, main);
    if live {
        let over = Rect::new(main.x, main.y + top + 52.0, main.w, 150.0);
        if let Some(card) = super::asks::small(shell, ui, over) {
            ui.render(scene, text_system, card, over);
        }
    }
    if let Some(rect) = beside {
        scene.fill(Rect::new(rect.x, rect.y, 1.0, rect.h), 0.0, LINE);
        let list = col().w_full().h_full().scroll_y(id("dj-beside")).no_scrollbar().pad(58.0, 28.0, 28.0, 28.0).children(best_next(shell, ui, scene.scale())).children(coming(shell, ui, scene.scale(), 12));
        ui.render(scene, text_system, list, rect);
    }
    *ui.memory::<View>(id("dj-view")) = view;
}

// ---------- before a set

fn before<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, page: &Page, view: &mut View) -> Vec<El<'a>> {
    let mut out = super::asks::welcome(shell, ui, if page.desk { 40.0 } else if page.short { 26.0 } else { 32.0 });
    out.extend([
        text("Or draw the night yourself.", title(if page.desk { 24.0 } else { 21.0 }, TEXT)).margin(30.0, 0.0, 0.0, 0.0),
        text("Low is calm, high is wild.", font(15.5, TEXT_SECONDARY)).margin(8.0, 0.0, 0.0, 0.0),
        night(shell, ui, scale, page, if page.short { 150.0 } else { 210.0 }).margin(14.0, -page.side, 0.0, -page.side),
    ]);

    let drawn = shell.dj_night();
    let near = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    let picked = (0..SHAPES.len()).find(|i| near(&shape(*i), &drawn));
    if let Some(i) = (0..SHAPES.len()).find(|i| ui.clicked(id_at("dj-shape", *i))) {
        shell.dj_set("night", json!(shape(i)));
    }
    out.push(filter_capsule(ui, "dj-shape", &SHAPES, picked.unwrap_or(usize::MAX)));

    let minutes = shell.dj_minutes();
    let mut lengths = row().w_full().h(54.0).no_shrink().justify_between();
    for (i, (length, name)) in LENGTHS.into_iter().enumerate() {
        let me = id_at("dj-length", i);
        if ui.clicked(me) {
            shell.dj_set("minutes", json!(length));
        }
        let on = minutes == length;
        let t = ui.flag(crate::ui::sub(me, 4), on, 0.24);
        let lit = hover(ui, me).max(t);
        lengths = lengths.child(
            row().id(me).h_full().center().gap(8.0 * t)
                .child(div().size(7.0 * t, 7.0 * t).radius(3.5).bg(ACCENT))
                .child(text(name, bold(15.0, TEXT_SECONDARY.lerp(TEXT, lit)).lines(1))),
        );
    }
    out.push(lengths);
    out.push(line());

    // what to play, words to look up, or a list that's already here
    let look = TextFieldOpts { placeholder: "From my queue, or type an artist", max_len: 100, icon: Some("music"), clearable: true, ..TextFieldOpts::default() };
    let (field, _, entered) = text_field(ui, id("dj-find"), &mut shell.dj.find, look);
    out.push(field);
    out.push(sources(shell, ui));

    let start = id("dj-start");
    if (entered || ui.clicked(start)) && !shell.dj.finding {
        if shell.dj.find.trim().is_empty() {
            shell.dj_just_play();
        } else {
            shell.dj.finding = true;
            ui.blur();
            shell.backend.dj_find(shell.dj.find.trim());
        }
    }
    let how = id("dj-how");
    if ui.clicked(how) {
        view.how = true;
    }
    let main = go(ui, start, if shell.dj.finding { "Finding songs…" } else { "Start the night" }, true).grow(1.0);
    out.push(row().w_full().gap(10.0).margin(18.0, 0.0, 0.0, 0.0).no_shrink().child(main).child(round(ui, how, "settings")));
    let ready = id("dj-ready-open");
    if ui.clicked(ready) {
        shell.ready.open = true;
    }
    out.push(list_row(ui, ready, Some("download"), "Get ready on Wi-Fi", Some(crate::i18n::tr_str("Fetch and study a playlist before the party").into()), None).margin(14.0, 0.0, 0.0, 0.0));
    let train = id("dj-train-open");
    if ui.clicked(train) {
        shell.open_training();
    }
    out.push(list_row(ui, train, Some("swap"), "Train the DJ", Some(crate::i18n::tr_str("Pick the better of two mixes, so it learns your taste").into()), None));
    out
}

fn round<'a>(ui: &mut Ui, me: Id, glyph: &'static str) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.92);
    row().id(me).size(54.0, 54.0).radius(27.0).center().no_shrink().bg(LIFT.with_alpha(LIFT.a + 0.06 * lit)).scale(press).child(icon(glyph, 23.0, TEXT))
}

fn sources<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let mut sources: Vec<(String, String)> = Vec::new();
    if let Some(snap) = shell.library.snapshot() {
        if !snap.liked_songs.is_empty() {
            sources.push((crate::i18n::tr("Liked songs".into()).to_string(), LOCAL_LIKED_ID.into()));
        }
        sources.extend(snap.playlists.iter().chain(snap.device_playlists.iter().filter(|p| p.in_my_playlists)).map(|p| (p.name.clone(), p.id.clone())));
    }
    sources.truncate(12);
    if let Some(i) = (0..sources.len()).find(|i| ui.clicked(id_at("dj-source", *i))) {
        dj_with(shell, CollectionId::Playlist(sources[i].1.clone()));
    }
    let mut names = row().w_full().gap(8.0).scroll_x(id("dj-sources")).no_shrink().margin(14.0, 0.0, 0.0, 0.0);
    for (i, (name, _)) in sources.into_iter().enumerate() {
        let me = id_at("dj-source", i);
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.0, 0.95);
        names = names.child(row().id(me).h(40.0).px(16.0).radius(20.0).center().no_shrink().bg(LIFT.with_alpha(LIFT.a + 0.06 * lit)).scale(press).child(text_raw(name, bold(14.0, TEXT).lines(1)).max_w(190.0)));
    }
    names
}

// the night as one line, to be drawn before a set and followed in the middle of one, with the songs on it like beads
fn night<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, page: &Page, tall: f32) -> El<'a> {
    let me = id("dj-night");
    let live = shell.dj.on();
    let (pad, above, under) = (page.side, 16.0, if live { 24.0 } else { 30.0 });
    let mut drawn = shell.dj_night();
    if drawn.len() != plan::NIGHT.len() {
        drawn = plan::NIGHT.to_vec();
    }
    if ui.dragging(me) || ui.clicked(me) {
        if let (Some(r), Some((x, y))) = (ui.rect(me), ui.input.pointer) {
            let last = drawn.len() - 1;
            let to = (1.0 - (y - r.y - above) / (r.h - above - under).max(1.0)).clamp(0.03, 1.0);
            let at = (((x - r.x - pad) / (r.w - pad * 2.0).max(1.0)).clamp(0.0, 1.0) * last as f32).round() as usize;
            // a quick stroke skips over points, and they follow along between where it was and where it is
            let was = *ui.memory::<Option<(usize, f32)>>(me);
            let (from, old) = was.unwrap_or((at, to));
            let mut changed = false;
            for i in from.min(at)..=from.max(at) {
                let v = if from == at { to } else { mix(old, to, (i as f32 - from as f32) / (at as f32 - from as f32)) };
                changed |= (drawn[i] - v).abs() > 0.01;
                drawn[i] = v;
            }
            *ui.memory::<Option<(usize, f32)>>(me) = Some((at, to));
            if changed {
                shell.dj_set("night", json!(drawn));
            }
        }
    } else {
        *ui.memory::<Option<(usize, f32)>>(me) = None;
    }

    let songs: Vec<SongItem> = shell.queue.iter().skip(shell.index + usize::from(live)).take(if live { 6 } else { 7 }).cloned().collect();
    let size = if live { 20.0 } else { 28.0 };
    let beads: Vec<Option<ImageId>> = songs.iter().map(|s| { let url = shell.backend.downloads.song_cover(s); shell.covers(scale).get(&url, size, size) }).collect();
    let minutes = shell.dj_minutes();
    let through = if live { shell.dj_through() } else { 0.0 };
    let clock = |t: chrono::DateTime<chrono::Local>| t.format("%-I:%M %p").to_string();
    let start = chrono::Local::now() - chrono::Duration::seconds(if live { shell.dj.played as i64 } else { 0 });
    let end = if minutes == 0 { crate::i18n::tr_str("Until you stop it").to_string() } else { clock(start + chrono::Duration::minutes(i64::from(minutes))) };
    let start = clock(start);
    let beat = if live { moth::beat(shell, ui.time(), 0.0) } else { 0.0 };

    div().id(me).w(page.wide).h(tall).no_shrink().margin(0.0, -page.side, 0.0, -page.side).child(
        paint(move |p, r| {
            let look = moth::colours(p.scene);
            let (top, low) = (r.y + above, r.bottom() - under);
            let x = |u: f32| r.x + pad + u * (r.w - pad * 2.0);
            // the points are joined with a soft curve rather than straight lines
            let level = |u: f32| {
                let at = u.clamp(0.0, 1.0) * (drawn.len() - 1) as f32;
                let i = (at as usize).min(drawn.len() - 2);
                mix(drawn[i], drawn[i + 1], smooth(at - i as f32))
            };
            let y = |u: f32| mix(low, top, level(u));
            let lit = if live { through } else { 1.0 };
            let strips = ((r.w - pad * 2.0) / 3.0) as usize;
            for i in 0..strips {
                let (a, b) = (i as f32 / strips as f32, (i + 1) as f32 / strips as f32);
                if a >= lit {
                    break;
                }
                let strip = Rect::from_edges(x(a), y((a + b) * 0.5), x(b.min(lit)), low);
                p.scene.fill(strip, 0.0, Fill::Linear { from: (0.0, top), to: (0.0, low), start: look.figure.with_alpha(0.34), end: look.figure.with_alpha(0.0) });
            }
            let along = |from: f32, to: f32| -> Vec<(f32, f32)> { (0..=72).map(|i| mix(from, to, i as f32 / 72.0)).map(|u| (x(u), y(u))).collect() };
            if live {
                p.scene.path(&along(through, 1.0), 2.0, look.deep.lerp(look.ink, 0.36));
            }
            if lit > 0.0 {
                p.scene.path(&along(0.0, lit), 2.2, look.figure);
            }
            for (i, bead) in beads.iter().enumerate() {
                let u = if live { through + (1.0 - through) * (i as f32 + 0.8) / (beads.len() as f32 + 0.3) } else { (i as f32 + 0.5) / beads.len() as f32 };
                let dot = Rect::new(x(u) - size * 0.5, y(u) - size * 0.5, size, size);
                p.scene.fill(dot, size * 0.5, look.panel());
                if let Some(picture) = bead {
                    p.scene.image(*picture, dot, size * 0.5, 1.0);
                }
                p.scene.stroke(dot, size * 0.5, 1.2, look.ink);
            }
            if live {
                let at = (x(through), y(through));
                let ring = |k: f32| Rect::new(at.0 - k, at.1 - k, k * 2.0, k * 2.0);
                p.scene.fill(ring(11.0 + beat * 5.0), 11.0 + beat * 5.0, look.figure.with_alpha(0.3));
                p.scene.fill(ring(5.0), 5.0, look.ink);
            }
            let words = font(13.0, TEXT_SECONDARY);
            p.scene.text(p.text, &start, r.x + pad, r.bottom() - 19.0, &words);
            let wide = p.text.measure(&end, &words).0;
            p.scene.text(p.text, &end, r.right() - pad - wide, r.bottom() - 19.0, &words);
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
    )
}

// ---------- in the middle of one

// the two songs on the records, how much of each part has gone over, and what to say between them
struct Pair {
    left: SongItem,
    right: Option<SongItem>,
    parts: [f32; 4],
    when: String,
}

// how much of the voice, drums, bass and the rest belongs to the next song at a beat of the hand-over
fn gone_over(m: &Mix, beat: f32) -> [f32; 4] {
    let mut parts = match &m.hands {
        Some(hands) => hands.gains(true, beat),
        None => [smooth((beat - m.swap) / (m.length * 0.3).max(1.0) + 0.5); 4],
    };
    // the voice has gone over once this song's singer is out of the way and the next one can be heard
    let [ours, theirs] = m.singers(beat);
    parts[VOICE] = theirs.min(1.0 - ours).clamp(0.0, 1.0);
    parts
}

fn pair(shell: &Shell) -> Option<Pair> {
    let current = shell.current.clone()?;
    let position = shell.player.position() * 1000.0;
    let mixing = shell.player.mixing();
    let queued = |at: usize| shell.queue.get(shell.index + at).cloned();
    let saying = |parts: &[f32; 4]| {
        // the part that's changing hands right now, the quickest of them first or it would never be named
        let names = [(VOICE, "Voice"), (DRUMS, "Drums"), (BASS, "Bass"), (REST, "Music")];
        let name = names.into_iter().find(|(p, _)| (0.02..0.98).contains(&parts[*p])).map_or("Mixing", |n| n.1);
        crate::i18n::tr_str(name).to_string()
    };
    // what's heard and not what was planned, since songs that weren't taken apart in time go over another way
    let on_air = shell.player.on_air();
    if let Some(next) = shell.dj.next.as_ref() {
        let right = shell.queue.iter().find(|s| s.id == next.id).cloned();
        if mixing {
            let m = on_air.as_ref().unwrap_or(&next.mix);
            let parts = gone_over(m, ((position - m.out_start) / m.out_beat) as f32);
            return Some(Pair { left: current, right, when: saying(&parts), parts });
        }
        let left = ((next.mix.out_start - position) / 1000.0).max(0.0) as u32;
        return Some(Pair { left: current, right, parts: [0.0; 4], when: format!("{}:{:02}", left / 60, left % 60) });
    }
    // past the swap the next song is the one that's on, while the last of the old one still rings
    if let (true, Some((m, _)), [.., was, _]) = (mixing, shell.dj.last_mix.as_ref(), &shell.dj.set[..]) {
        let m = on_air.as_ref().unwrap_or(m);
        let parts = gone_over(m, m.swap + ((position - m.in_cue) / m.in_beat) as f32);
        return Some(Pair { left: was.clone(), right: Some(current), when: saying(&parts), parts });
    }
    Some(Pair { left: current, right: queued(1), parts: [0.0; 4], when: String::new() })
}

fn on_air<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, page: &Page, view: &mut View, with_list: bool) -> Vec<El<'a>> {
    let Some(songs) = pair(shell) else { return Vec::new() };
    let now = ui.time();
    moth::step(shell, ui, page.wide, false);
    let mut out = Vec::new();

    let how = id("dj-how");
    if ui.clicked(how) {
        view.how = true;
    }
    let minutes = (shell.dj.played / 60.0).round() as u32;
    let since = if minutes < 2 { crate::i18n::tr_str("Just started").to_string() } else { format!("{minutes} {}", crate::i18n::tr_str("minutes in")) };
    let play = id("fp-play");
    let glyph = play_glyph(ui, play, shell.playing(), 22.0, TEXT);
    let stop = id("dj-stop");
    out.push(
        row().w_full().h(44.0).gap(4.0).no_shrink().margin(0.0, -10.0, 0.0, 0.0)
            .child(text_raw(since, bold(15.5, TEXT).lines(1)).grow(1.0))
            .child(row().id(play).size(44.0, 44.0).center().no_shrink().child(glyph))
            .child(icon_button(ui, how, "settings", (22.0, 22.0), 44.0, 1.0))
            .child(word_button(ui, stop, "Stop", true).px(10.0)),
    );
    if ui.clicked(stop) {
        shell.stop_dj();
        shell.toast("The DJ stopped. The song plays on.".into());
    }

    out.push(stage(shell, ui, scale, page, view, &songs));

    let name = |s: Option<&SongItem>, right: bool| {
        let (a, b) = s.map_or((crate::i18n::tr_str("Choosing…").to_string(), String::new()), |s| (s.title.clone(), s.artist_names()));
        let mut words = col().grow(1.0).w(0.0).gap(3.0);
        if right {
            words = words.align_end();
        }
        words.child(text_raw(a, title(if page.desk { 20.0 } else { 16.0 }, TEXT).lines(2).align(if right { crate::gfx::Align::Right } else { crate::gfx::Align::Left })).max_w(300.0)).child(text_raw(b, font(14.5, TEXT_SECONDARY).lines(1)))
    };
    let when = if songs.when.is_empty() && shell.dj_done() { crate::i18n::tr_str("Last song").to_string() } else { songs.when.clone() };
    let planned = songs.right.as_ref().filter(|r| shell.dj.next.as_ref().is_some_and(|n| n.id == r.id) || shell.player.mixing());
    out.push(row().w_full().min_h(if page.short { 60.0 } else { 74.0 }).gap(12.0).align_start().no_shrink().margin(4.0, 0.0, 0.0, 0.0).child(name(Some(&songs.left), false)).child(text_raw(when, title(20.0, ACCENT).lines(1)).no_shrink()).child(name(planned, true)));
    out.push(night(shell, ui, scale, page, if page.short { 72.0 } else { 88.0 }));
    out.push(buttons(shell, ui, page, view, now));

    // said once after every hand-over, for a little while
    let fire = id("dj-fire");
    let hot = shell.dj.last_mix.as_ref().is_some_and(|(_, at)| !shell.player.mixing() && shell.dj.played - at < super::dj::FIRE);
    if ui.clicked(fire) {
        shell.dj_fire();
    }
    let t = ui.flag(fire, hot, 0.3);
    let lit = hover(ui, fire);
    let press = bounce(ui, fire, 1.0, 0.95);
    let cheers = shell.crowd.as_ref().map(|c| c.taps()).filter(|_| shell.dj.cheered.is_some_and(|at| shell.dj.played - at < 8.0));
    let said = if let Some(n) = cheers.filter(|_| t < 0.01) {
        row().h(44.0).gap(9.0).center().child(icon("fire", 21.0, ACCENT)).child(text_raw(format!("{} {n}", crate::i18n::tr_str("Fire from your friends:")), bold(15.0, ACCENT)))
    } else if t > 0.01 {
        row().id(fire).h(44.0).px(18.0).gap(9.0).radius(22.0).center().bg(LIFT.with_alpha(LIFT.a + 0.06 * lit)).opacity(t).scale(press * (0.94 + 0.06 * t)).child(icon("fire", 21.0, ACCENT)).child(text("That mix was fire", bold(15.0, TEXT)))
    } else {
        text(if pref_bool(&shell.settings, &["behavior", "taps"], false) { "Tap to build up, again to drop" } else { "Hold to build up, let go to drop" }, font(14.0, TEXT_SECONDARY).lines(2)).max_w(if page.desk { 300.0 } else { 150.0 })
    };
    // hands on the record, on a page of its own so they're never taken for a swipe
    let along = id("dj-along");
    let (lit, press) = (hover(ui, along), bounce(ui, along, 1.0, 0.96));
    let along = row().id(along).h(44.0).px(20.0).gap(9.0).radius(22.0).center().no_shrink().scale(press).stroke(1.0, ACCENT.with_alpha(0.55 + 0.35 * lit)).child(icon("vinyl", 20.0, ACCENT)).child(text("Play along", bold(15.0, TEXT)));
    out.push(row().w_full().h(44.0).no_shrink().justify_center().align_center().gap(if page.desk { 18.0 } else { 12.0 }).child(said).child(along));
    if with_list {
        out.push(div().h(24.0).no_shrink());
        out.extend(best_next(shell, ui, scale));
        out.extend(coming(shell, ui, scale, 6));
    }
    out
}

struct Colours {
    art: Option<ImageId>,
    look: Look,
}

fn record(shell: &mut Shell, scale: f32, url: &str, across: f32) -> Colours {
    let art = shell.covers(scale).get(url, across, across);
    Colours { art, look: shell.images.look(url).unwrap_or(HOUSE) }
}

// two records with a strand for the voice, the drums, the bass and the music between them, each in the colour of the song that owns it
fn stage<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, page: &Page, view: &mut View, songs: &Pair) -> El<'a> {
    let anim = animations_enabled(&shell.settings);
    let now = ui.time();
    let tall = if page.desk { 290.0 } else if page.short { 170.0 } else { 220.0 };
    let right = songs.right.as_ref().map(|s| s.id.clone()).unwrap_or_default();
    // the song that was coming is the one that's on now, so the records move over
    if view.left != songs.left.id {
        if view.right == songs.left.id && anim {
            view.moved = Some(now);
        }
    }
    let cover = |shell: &Shell, s: &SongItem| shell.backend.downloads.song_cover(s);
    let left_url = cover(shell, &songs.left);
    if view.left == songs.left.id {
        view.gone = left_url.clone();
    }
    (view.left, view.right) = (songs.left.id.clone(), right);
    let shift = view.moved.map_or(1.0, |at| (now - at) / SHIFT_SECS);
    if shift >= 1.0 {
        view.moved = None;
        view.gone = left_url.clone();
    }
    let big = (page.wide * 0.285).min(tall * 0.44);
    let gone = record(shell, scale, &view.gone, big * 2.0);
    let one = record(shell, scale, &left_url, big * 2.0);
    let two = songs.right.as_ref().map(|s| { let url = cover(shell, s); record(shell, scale, &url, big * 2.0) });
    let playing = shell.playing() && anim;
    let hits: [f32; 4] = std::array::from_fn(|i| moth::beat(shell, now, i as f32 * 0.08));
    if playing || shift < 1.0 {
        ui.keep_moving();
    }
    let turn = moth::turned(shell);
    let parts = songs.parts;
    let drop = view.dropped.map_or(0.0, |at| (1.0 - (now - at) * 0.9).max(0.0));
    let charge = if view.building { 1.0 } else { 0.0 };
    let desk = page.desk;
    let names = [VOICE, DRUMS, BASS, REST].map(|p| crate::i18n::tr_str(match p { VOICE => "Voice", DRUMS => "Drums", BASS => "Bass", _ => "Music" }));

    paint(move |p, r| {
        let s = smooth(shift);
        let y = r.y + r.h * 0.5 + 2.0;
        let (ra, rb) = (big, big * 0.82);
        let (ax, bx) = (r.x + r.w * if desk { 0.13 } else { 0.075 }, r.x + r.w * if desk { 0.9 } else { 0.955 });
        let t = now * 2.0;
        let hum = if playing { hits[0] } else { 0.0 };
        // the strands wait for the records to arrive
        let fade = smooth((shift - 0.62) * 2.7);
        let two_look = two.as_ref().map_or(one.look, |t| t.look);
        if fade > 0.01 && two.is_some() {
            for (n, part) in [VOICE, DRUMS, BASS, REST].into_iter().enumerate() {
                let k = n as f32 - 1.5;
                let (y0, y1) = (k * ra * 0.42, k * rb * 0.42);
                let (x0, x1) = (ax + (ra * ra - y0 * y0).max(0.0).sqrt() + 3.0, bx - (rb * rb - y1 * y1).max(0.0).sqrt() - 3.0);
                if x1 - x0 < 20.0 {
                    continue;
                }
                let force = if playing { 1.0 + drop * 1.6 + charge * 1.4 } else { 0.12 };
                let (ripples, phase, high) = match part {
                    VOICE => (11.0, t * 2.6, 4.5 * (0.55 + 0.45 * (t * 0.8).sin())),
                    DRUMS => (46.0, t * 9.0, 8.5 * hits[1].max(0.06)),
                    BASS => (7.0, t * 3.1, 7.0 * (0.4 + 0.6 * hits[2])),
                    _ => (18.0, t * 4.0, 3.8),
                };
                let bow = k * r.h * 0.068;
                let strand = Strand { a: (x0, y + y0), b: (x1, y + y1), bow, wave: high * force, ripples, phase, from: 0.0, to: 1.0, glow: 0.2 };
                let words = bold(13.0, TEXT);
                let half = (p.text.measure(names[n], &words).0 * 0.5 + 9.0) / (x1 - x0);
                let q = smooth(parts[part]);
                let (ours, theirs) = (one.look.figure, two_look.figure);
                let mut run = |from: f32, to: f32, colour: Color| {
                    if to - from > 0.004 {
                        p.scene.strand(&Strand { from, to, ..strand }, 2.2, colour.with_alpha(fade));
                    }
                };
                // it changes colour from the next song's end, either side of its name
                let (edge, a, b) = (1.0 - q, 0.5 - half, 0.5 + half);
                run(0.0, edge.min(a), ours);
                run(b, b.max(edge), ours);
                run(edge.clamp(0.0, a), a, theirs);
                run(edge.max(b), 1.0, theirs);
                let colour = if q > 0.5 { theirs } else { ours };
                p.scene.text(p.text, names[n], (x0 + x1) * 0.5 - (half * (x1 - x0) - 9.0), y + (y0 + y1) * 0.5 + bow - 9.5, &bold(13.0, colour.with_alpha(fade)));
            }
        }
        let mut disc = |c: &Colours, x: f32, r: f32, turn: f32| moth::disc(p.scene, &[c.art.map(|a| (a, 1.0))], (x, y), r, turn);
        if s < 1.0 {
            disc(&gone, mix(ax, r.x - ra * 1.6, s), ra, turn);
        }
        if let Some(two) = &two {
            disc(two, mix(r.right() + rb * 1.7, bx, s), rb * (1.0 + hum * 0.012 * smooth((parts[DRUMS] - 0.5) * 2.0)), -turn * 0.8);
        }
        disc(&one, mix(bx, ax, s), mix(rb, ra, s) * (1.0 + hum * 0.014 * (1.0 - parts[DRUMS])), turn);
        if drop > 0.01 {
            for n in 0..3 {
                p.scene.arc((ax, y), ra + (1.0 - drop) * (120.0 + n as f32 * 70.0), 0.0, PI, 1.5, two_look.second.with_alpha(drop * 0.7));
            }
        }
    })
    .w(page.wide)
    .h(tall)
    .no_shrink()
    .margin(4.0, -page.side, 0.0, -page.side)
}

// keep this, the drop that builds up while it's held, and next
fn buttons<'a>(shell: &mut Shell, ui: &mut Ui, page: &Page, view: &mut View, now: f32) -> El<'a> {
    let ready = shell.current.as_ref().is_some_and(|s| shell.dj.of(&s.id).is_some()) && shell.dj.in_hand() > 0;
    let (keep, drop, next) = (id("dj-keep"), id("dj-drop"), id("dj-next"));
    if ui.clicked(keep) {
        shell.dj_keep();
    }
    if pref_bool(&shell.settings, &["behavior", "taps"], false) {
        // two taps instead of holding, one to build it up and one to let it drop
        if ui.clicked(drop) && !view.building && ready {
            view.building = true;
            shell.dj_build_up();
        } else if ui.clicked(drop) {
            view.building = false;
            if shell.dj_urge(Urge::Drop) {
                view.dropped = Some(now);
            } else {
                shell.toast("Still getting the next song ready.".into());
            }
        }
    } else if ui.holding(drop) {
        let since = *view.pressed.get_or_insert(now);
        if !view.building && now - since > HELD {
            view.building = true;
            shell.dj_build_up();
        }
        ui.keep_moving();
    } else if view.pressed.take().is_some() || ui.clicked(drop) {
        view.building = false;
        if shell.dj_urge(Urge::Drop) {
            view.dropped = Some(now);
        } else {
            shell.toast("Still getting the next song ready.".into());
        }
    }
    if view.dropped.is_some_and(|at| now - at > 1.2) {
        view.dropped = None;
    }
    if ui.clicked(next) && !shell.dj_urge(Urge::Next) {
        shell.toast("Still getting the next song ready.".into());
    }
    let side = |ui: &mut Ui, me: Id, glyph: &'static str, name: &'static str, on: bool| {
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.0, 0.92);
        row().grow(1.0).w(0.0).justify_center().child(
            col().id(me).h(62.0).px(12.0).gap(5.0).align_center().justify_center().scale(press).opacity(if on { 1.0 } else { 0.5 }).child(icon(glyph, 23.0, TEXT)).child(text(name, bold(15.0, TEXT_SECONDARY.lerp(TEXT, 0.6 + 0.4 * lit)).lines(1))),
        )
    };
    let across = if page.short { 92.0 } else { 104.0 };
    let press = bounce(ui, drop, 1.03, 0.94);
    let charge = shell.dj.building(shell.player.position() * 1000.0).filter(|_| view.building).unwrap_or(0.0);
    let hum = if shell.playing() { moth::beat(shell, now, 0.0) } else { 0.0 };
    let big = row().id(drop).size(across, across).radius(across * 0.5).center().no_shrink().scale(press).opacity(if ready { 1.0 } else { 0.55 }).child(
        paint(move |p, r| {
            let look = moth::colours(p.scene);
            let half = r.w * 0.5;
            p.scene.soft(r.translate(0.0, 16.0).inset(8.0), half, 20.0, look.figure.with_alpha(0.3 + 0.2 * hum));
            p.scene.fill(r, half, Fill::Radial { center: (r.x + r.w * 0.38, r.y + r.h * 0.28), radius: (r.w * 0.62, r.h * 0.62), inner: look.second, outer: look.figure, eased: false });
            if charge > 0.0 {
                p.scene.arc((r.x + half, r.y + half), half + 8.0, -PI * 0.5 + PI * charge, PI * charge, 2.5, look.ink);
            }
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
    ).child(text("Drop", title(17.0, ACCENT_INK)));
    row().w_full().justify_center().no_shrink().margin(10.0, 0.0, 10.0, 0.0).child(
        row().w_full().max_w(440.0).align_center()
            .child(side(ui, keep, "heart", "Keep this", true))
            .child(big)
            .child(side(ui, next, "next", "Next", ready)),
    )
}

// the three songs that would go best after this one, how well each fits and why, the dj going on with the first unless another is tapped
fn best_next<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32) -> Vec<El<'a>> {
    if shell.dj.offers.is_empty() {
        return Vec::new();
    }
    let from = shell.dj.page * 3;
    let shown: Vec<(super::dj::Offer, SongItem)> = shell.dj.offers.iter().skip(from).take(3).filter_map(|o| Some((o.clone(), shell.queue.iter().find(|s| s.id == o.id)?.clone()))).collect();
    let next = shell.dj.next.as_ref().map(|n| n.id.clone()).or(shell.dj.picked.clone()).unwrap_or_default();
    let note = if shell.dj.picked.is_some() { "Your pick is coming in." } else { "Tap the one you want, or leave it to the DJ." };
    let mut out = vec![heading("Best next").no_shrink(), text(note, font(15.0, TEXT_SECONDARY)).margin(5.0, 0.0, 12.0, 0.0).no_shrink()];
    let mut picked = None;
    for (i, (offer, song)) in shown.into_iter().enumerate() {
        let me = id_at("dj-best", i);
        if ui.clicked(me) {
            picked = Some(song.clone());
        }
        if ui.context_clicked(me) {
            super::sheet::open_item(shell, YTItem::Song(song.clone()), me, ui.input.pointer);
        }
        let on = ui.flag(me, offer.id == next, 0.26);
        let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.97));
        let url = shell.backend.downloads.song_cover(&song);
        let art = match shell.covers(scale).get(&url, 60.0, 60.0) {
            Some(picture) => image(picture).size(60.0, 60.0).radius(cover_corner(10.0)).no_shrink(),
            None => div().size(60.0, 60.0).no_shrink().radius(cover_corner(10.0)).bg(SURFACE),
        };
        let why = format!("{} {}", crate::i18n::tr_str(offer.why[0]), crate::i18n::tr_str(offer.why[1]));
        let words = col().grow(1.0).w(0.0).gap(2.0).child(text_raw(song.title.clone(), bold(16.0, TEXT).lines(1))).child(text_raw(why, font(14.0, TEXT_SECONDARY).line_height(1.3).lines(3)));
        let score = text_raw(offer.score.to_string(), title(24.0, ACCENT)).no_shrink();
        out.push(
            row().id(me).w_full().no_shrink().gap(14.0).pad(11.0, 14.0, 11.0, 11.0).radius(22.0).align_center().scale(press).margin(0.0, 0.0, 8.0, 0.0)
                .bg(LIFT.lerp(ACCENT.with_alpha(0.15), on).with_alpha(LIFT.a + (0.15 - LIFT.a) * on + 0.05 * lit))
                .stroke(1.8, ACCENT.with_alpha(on))
                .child(art).child(words).child(score),
        );
    }
    if shell.dj.offers.len() > 3 {
        let others = id("dj-others");
        if ui.clicked(others) {
            shell.dj_others();
        }
        out.push(row().no_shrink().margin(4.0, 0.0, 0.0, 0.0).child(go_with(ui, others, Some("swap"), "Show three others", false)));
    }
    out.push(div().h(26.0).no_shrink());
    if let Some(song) = picked {
        shell.dj_choose(&song.id);
    }
    out
}

// a song to ask for, and the ones on their way
fn coming<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, most: usize) -> Vec<El<'a>> {
    let look = TextFieldOpts { placeholder: if shell.dj.asking { "Finding…" } else { "Ask for a song" }, max_len: 100, icon: Some("plus"), clearable: true, ..TextFieldOpts::default() };
    let (field, _, entered) = text_field(ui, id("dj-ask"), &mut shell.dj.ask, look);
    if entered {
        ui.blur();
        shell.dj_ask();
    }
    let mut out = vec![field, heading("Coming up").margin(24.0, 0.0, 6.0, 0.0)];
    let songs: Vec<SongItem> = shell.queue.iter().skip(shell.index + 1).take(most).cloned().collect();
    let mut asked = None;
    for (i, song) in songs.iter().enumerate() {
        let me = id_at("dj-coming", i);
        if ui.clicked(me) {
            asked = Some(song.clone());
        }
        if ui.context_clicked(me) {
            super::sheet::open_queued(shell, song.clone(), shell.index + 1 + i, me, ui.input.pointer);
        }
        let url = shell.backend.downloads.song_cover(song);
        let art = match shell.covers(scale).get(&url, 48.0, 48.0) {
            Some(picture) => image(picture).size(48.0, 48.0).radius(cover_corner(8.0)),
            None => div().size(48.0, 48.0).no_shrink().radius(cover_corner(8.0)).bg(SURFACE),
        };
        let note = if shell.dj.next.as_ref().is_some_and(|n| n.id == song.id) { "next" } else if shell.dj.wants.iter().any(|(w, _)| *w == song.id) { "asked for" } else { "" };
        let press = bounce(ui, me, 1.0, 0.98);
        out.push(row().id(me).w_full().h(62.0).gap(15.0).no_shrink().scale(press).child(art).child(col().grow(1.0).min_w(0.0).child(text_raw(song.title.clone(), bold(16.0, TEXT).lines(1))).child(text_raw(song.artist_names(), font(14.5, TEXT_SECONDARY).lines(1)))).child_if(!note.is_empty(), || text(note, font(14.0, TEXT_SECONDARY))));
    }
    // a tap on one of them asks for it sooner
    if let Some(song) = asked {
        shell.dj_wants(song);
    }
    let hand = shell.dj.in_hand();
    if hand > 0 {
        let whole = if hand == 1 { crate::i18n::tr_str("1 song ready, even if the internet drops").to_string() } else { format!("{hand} {}", crate::i18n::tr_str("songs ready, even if the internet drops")) };
        out.push(text_raw(whole, font(14.0, TEXT_SECONDARY)).margin(12.0, 0.0, 0.0, 0.0));
    }
    let save = id("dj-save");
    if ui.clicked(save) {
        let set = shell.dj.set.clone();
        super::playlist_form::open_new(shell, set);
    }
    out.push(go_with(ui, save, Some("playlistAdd"), "Save this set", false).margin(20.0, 0.0, 0.0, 0.0));
    out
}

// ---------- how it mixes

pub(super) fn how_open(ui: &mut Ui) -> bool {
    ui.memory::<View>(id("dj-view")).how
}

pub fn open_dj_how(ui: &mut Ui) {
    ui.memory::<View>(id("dj-view")).how = true;
}

pub(super) fn shut_how(ui: &mut Ui) {
    ui.memory::<View>(id("dj-view")).how = false;
}

pub(super) fn how(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let mut view = ui.memory::<View>(id("dj-view")).clone();
    let open = ui.flag(id("dj-how-open"), view.how, if view.how { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("dj-how-scrim")) || ui.clicked(id("dj-how-done")) {
        view.how = false;
        *ui.memory::<View>(id("dj-view")) = view;
    }
    const WIDTH: f32 = 480.0;
    const PAD: f32 = 26.0;
    scrim(ui, scene, text_system, id("dj-how-scrim"), open, w, h);
    let wild = shell.dj_wild();
    let (bar, moved) = slider(ui, id("dj-energy"), wild, 0.0, 1.0, 0.05);
    if let Some(to) = moved {
        shell.dj_set("energy", json!(to));
    }
    let brave = shell.dj_brave();
    let (bold_bar, braver) = slider(ui, id("dj-brave"), brave, 0.0, 1.0, 0.05);
    if let Some(to) = braver {
        shell.dj_be_brave(to);
    }
    let says = match brave {
        b if b < 0.25 => "Nobody notices",
        b if b < 0.6 => "A few surprises",
        b if b < 0.85 => "Hands in the air",
        _ => "Anything goes",
    };
    let ends = row().w_full().justify_between().child(text("Chill", font(14.0, TEXT_SECONDARY))).child(text("Energy", bold(14.0, TEXT))).child(text("Wild", font(14.0, TEXT_SECONDARY)));
    let mut body = col().w_full().child(bar.no_shrink()).child(ends.margin(0.0, 0.0, 14.0, 0.0)).child(line())
        .child(text("How brave tonight?", bold(16.0, TEXT)).margin(16.0, 0.0, 0.0, 0.0)).child(text(says, title(27.0, ACCENT)).margin(6.0, 0.0, 6.0, 0.0)).child(bold_bar.no_shrink().margin(0.0, 0.0, 10.0, 0.0)).child(line());
    let rows = [
        ("bestParts", "Only the best parts", "Skips long intros, talking and applause.", shell.dj_parts()),
        ("mashups", "Mashups", "One song's singer over another song's music", shell.dj_may("mashups")),
        ("builds", "Build-ups and drops", "Made from the song that's playing", shell.dj_may("builds")),
        ("surprises", "A surprise now and then", "An old favourite or a sudden change", shell.dj_may("surprises")),
        ("extras", "Drums from other songs", "A little extra rhythm around a change.", shell.dj_extras()),
        ("room", "Feel the room", "Uses the microphone for loudness only. Nothing is kept or sent.", shell.dj_feels()),
        ("keepOrder", "Keep my order", "Plays your songs in the order you made.", shell.dj_keeps_order()),
    ];
    for (i, (name, what, why, on)) in rows.into_iter().enumerate() {
        let me = id_at("dj-toggle", i);
        if ui.clicked(me) {
            shell.dj_set(name, json!(!on));
        }
        let switch = toggle_switch(ui, me, on);
        body = body.child(list_row(ui, me, None, what, Some(crate::i18n::tr_str(why).into()), Some(switch)));
    }
    let friends = id("dj-friends");
    if ui.clicked(friends) {
        shell.dj_let_friends(shell.crowd.is_none());
    }
    let switch = toggle_switch(ui, friends, shell.crowd.is_some());
    body = body.child(list_row(ui, friends, None, "Friends can tap Fire", Some(crate::i18n::tr_str("They scan a code, with no app to install").into()), Some(switch)));
    if let Some(crowd) = &shell.crowd {
        let squares = crowd.code.clone();
        let code = paint(move |p, r| {
            // a code needs its quiet white edge and whole pixels, or cameras give up on it
            p.scene.fill(r, 18.0, Color::WHITE);
            let one = ((r.w - 28.0) / squares.len() as f32).floor();
            let edge = (r.w - one * squares.len() as f32) * 0.5;
            for (y, line) in squares.iter().enumerate() {
                for (x, _) in line.iter().enumerate().filter(|(_, on)| **on) {
                    p.scene.fill(crate::gfx::Rect::new(r.x + edge + x as f32 * one, r.y + edge + y as f32 * one, one, one), 0.0, Color::hex(0x120a22));
                }
            }
        });
        body = body.child(col().w_full().align_center().gap(12.0).pad(10.0, 0.0, 16.0, 0.0).child(code.size(203.0, 203.0).no_shrink())
            .child(text("Scan this with a phone's camera. It has to be on the same Wi-Fi.", font(14.0, TEXT_SECONDARY).line_height(1.4).align(crate::gfx::Align::Center)))
            .child(text_raw(crowd.link.clone(), font(13.0, TEXT_SECONDARY))));
    }
    let train = id("dj-how-train");
    if ui.clicked(train) {
        if shell.dj.on() {
            shell.toast("Stop the DJ first, then train it.".into());
        } else {
            shut_how(ui);
            shell.open_training();
        }
    }
    body = body.child(list_row(ui, train, None, "Train the DJ", Some(crate::i18n::tr_str("Pick the better of two mixes, so it learns your taste").into()), None));
    let done = go(ui, id("dj-how-done"), "Done", true).w_full();
    let rect = centred(shell, ui, w, h, WIDTH, 640.0);
    let inner = col().w_full().h_full().gap(12.0).child(text("How it mixes", title(20.0, TEXT))).child(body.scroll_y(id("dj-how-body")).no_scrollbar().grow(1.0).min_h(0.0)).child(done);
    ui.render(scene, text_system, panel(shell, id("dj-how-panel"), open, rect, PAD).child(inner), rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dj::hands::{Hands, Turn};
    use crate::dj::moves::Move;

    #[test]
    fn every_night_to_start_from_can_be_told_apart() {
        let all: Vec<Vec<f32>> = (0..SHAPES.len()).map(shape).collect();
        assert!(all[0].is_empty() && all[1..].iter().all(|n| n.len() == plan::NIGHT.len() && n.iter().all(|v| (0.0..=1.0).contains(v))));
        assert!(all[1].iter().zip(&all[2]).any(|(a, b)| (a - b).abs() > 0.2));
    }

    // the voice's strand says who is singing: the one before until they're done, and then the next
    #[test]
    fn the_voice_strand_follows_the_singer() {
        let whole = Mix { mv: Move::Seamless, length: 16.0, swap: 8.0, quick: false, out_start: 0.0, out_beat: 500.0, in_cue: 8000.0, in_beat: 500.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: Some((9.0, 9.5)), sung: Default::default() };
        // the next one has a bar of nothing but music first, so their voice is let in from the start and still isn't there
        let hands = Some(Hands::locked(16.0, 8.0, Turn { leaves: (10.0, 10.5), comes: (0.0, 0.05), cost: 0.0, cut: false }));
        let drop = Mix { mv: Move::DropCut, length: 8.0, swap: 8.0, hush: None, carry: 2.0, spare: Some((0.0, 10.0)), ..whole.clone() };
        for (m, last) in [(whole.clone(), 9.0), (Mix { hands, hush: None, ..whole }, 10.0), (drop, 9.9)] {
            let voice = |beat: f32| gone_over(&m, beat)[VOICE];
            assert!((0..(last * 10.0) as usize - 6).all(|n| voice(n as f32 / 10.0) < 0.35), "{:?} says the next one sings already", m.mv);
            assert!(voice(m.length + m.carry + 1.0) > 0.9);
        }
    }
}
