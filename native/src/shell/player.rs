// the player filling a computer's window: the cover on the left with the song and its words beside it, or one of the other looks, and buttons that step back while nobody needs them

use super::now::{self, Spots};
use super::player_styles::{self, Style};
use super::settings_prefs::animations_enabled;
use super::{along, cover_fade, module_theme, moth, volume, Shell};
use crate::gfx::{Color, Fill, Layer, Rect, Scene, TextSystem};
use crate::theme::{font, ACCENT, ACCENT_INK, SURFACE, TEXT, TEXT_SECONDARY};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{div, icon, id, row, sub, text, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover, icon_button};
use std::f32::consts::PI;

pub(super) const OPEN_SECS: f32 = 0.62;
pub(super) const CLOSE_SECS: f32 = 0.48;

// the cover's side of the window, and where the song's side begins and ends
const ART_W: f32 = 0.52;
const SONG_FROM: f32 = 0.55;

// how long after the pointer goes still while a song plays before the buttons step back
const CONTROLS_IDLE_SECS: f32 = 1.6;

// tells the event loop when the player controls should wake up to auto-hide
pub(super) fn controls_hide_in(shell: &Shell, time: f32) -> Option<f32> {
    if !shell.playing()
        || shell.queue_open
        || shell.sheet.is_open()
        || shell.lyrics_menu.is_some()
        || shell.settings_ui.open
        || shell.full_progress.is_some()
        || shell.fp_controls_at <= 0.0
    {
        return None;
    }
    let left = CONTROLS_IDLE_SECS - (time - shell.fp_controls_at);
    (left > 0.0).then_some(left)
}

// grows from the playing song's own place in the page to the whole window, rounding out mid flight and landing square
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, open: f32, from: Rect, time: f32) {
    if moth::on(shell) {
        moth::step(shell, ui, if shell.phone { w } else { w * ART_W }, shell.along.mode.is_none() && (!shell.phone || !(shell.lyrics_open || shell.queue_open || super::sheet::any_open(shell))));
    }
    if shell.phone {
        return now::phone(shell, ui, scene, text_system, w, h, time, open);
    }
    let moving = open < 0.999;
    if moving {
        scene.fill(Rect::new(0.0, 0.0, w, h), 0.0, Color::BLACK.with_alpha(0.6 * open));
        let lerp = |a: f32, b: f32| a + (b - a) * open;
        let rect = Rect::new(lerp(from.x, 0.0), lerp(from.y, 0.0), lerp(from.w, w), lerp(from.h, h));
        let scale = (rect.w / w).max(rect.h / h);
        let offset = (rect.x + (rect.w - w * scale) * 0.5, rect.y + (rect.h - h * scale) * 0.5);
        scene.push_clip(rect, 34.0 * (PI * open).sin());
        scene.push_transform(scale, (0.0, 0.0), offset);
        scene.push_opacity((open * 3.0).min(1.0));
    }
    content(shell, ui, scene, text_system, w, h, time);
    if moving {
        scene.pop_opacity();
        scene.pop_transform();
        scene.pop_clip();
    }
}

fn content(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, time: f32) {
    let full = Rect::new(0.0, 0.0, w, h);
    let anim = animations_enabled(&shell.settings);
    let style = player_styles::picked(&shell.settings);
    let url = shell.current.as_ref().map(|song| shell.backend.downloads.song_cover(song)).unwrap_or_default();
    let awake = awake(shell, ui, anim, time);

    let perch = moth::Perch { center: (w * 0.275, h * 0.5), across: (w * 0.2).min(h * 0.42), wings: 1.0, reach: w * 0.255, loose: 1.0 };
    if style.is_dark() {
        scene.fill(full, 0.0, Color::hex(0x050304));
    } else {
        moth::ground(shell, scene, full, perch.center, time);
    }
    let k = along::shown(shell, ui);
    if style.is_dark() && k > 0.0 {
        scene.push_opacity(k);
        moth::ground(shell, scene, full, perch.center, time);
        scene.pop_opacity();
    }
    module_theme::player(shell, scene, full, &url, time);

    if k > 0.0 {
        along::draw(shell, ui, scene, text_system, w, h, k);
        // from another look it fades in where it's going to be
        let perch = along::perch(shell, perch, k, w, h);
        scene.push_opacity(if style == Style::Moth { 1.0 } else { k });
        moth::draw(shell, ui, scene, perch);
        scene.pop_opacity();
        if k > 0.999 {
            return;
        }
        scene.push_opacity(1.0 - k);
    }
    if style.is_split() {
        let art = shell.theme.placement(0);
        scene.push_transform(art.scale, (w * 0.275, h * 0.5), (art.dx * w, art.dy * h));
        match style {
            Style::Moth if k > 0.0 => {}
            Style::Moth => {
                moth::handle(ui, scene, text_system, &perch);
                moth::draw(shell, ui, scene, perch);
                moth::throw_hint(shell, scene, text_system, Rect::new(0.0, 58.0, w * 0.55, 40.0));
            }
            _ => cover(shell, ui, scene, &url, style == Style::Edge, (w, h), anim),
        }
        scene.pop_transform();
        song_side(shell, ui, scene, text_system, &url, time, (w, h), anim);
    } else {
        let area = Rect::new(0.0, 0.0, w, h - 58.0);
        player_styles::draw(shell, &mut player_styles::Canvas { ui, scene, text: text_system, area, awake, time }, style);
        // the words and the queue come in over the other looks on a side of their own
        let list = ui.flag(id("fp-list"), shell.queue_open, if anim { 0.3 } else { 0.0 });
        if list > 0.001 {
            let spots = Spots::new(Rect::new(w - 440.0, 0.0, 440.0, h), 52.0, 70.0 - 390.0);
            scene.fill(Rect::new(w - 440.0, 0.0, 440.0, h), 0.0, moth::colours(scene).deep.with_alpha(0.94 * list));
            now::over(shell, ui, scene, text_system, &spots, 0.0, list);
        }
        scene.push_opacity(0.25 + 0.75 * awake);
        // beside a poster it stands on the picture's side
        let x = if style == Style::Poster { w * 0.46 + 28.0 } else { (w - 330.0) * 0.5 };
        now::more_row(shell, ui, scene, text_system, Rect::new(x, h - 56.0, 330.0, 44.0), true);
        scene.pop_opacity();
    }
    module_theme::decorations(shell, scene, full, anim);
    corners(shell, ui, scene, text_system, w, 0.28 + 0.72 * awake, style == Style::Poster);
    if k > 0.0 {
        scene.pop_opacity();
    }
}

// whether the buttons are wanted: while anything's open, the song's paused, or the pointer has moved lately
fn awake(shell: &mut Shell, ui: &mut Ui, anim: bool, time: f32) -> f32 {
    let pointer = ui.input.pointer;
    let moved = pointer != shell.fp_last_pointer;
    shell.fp_last_pointer = pointer;
    let keep = moved
        || ui.over_anything()
        || ui.input.down
        || !shell.playing()
        || shell.queue_open
        || shell.sheet.is_open()
        || shell.lyrics_menu.is_some()
        || shell.settings_ui.open
        || shell.full_progress.is_some();
    if keep || shell.fp_controls_at <= 0.0 {
        shell.fp_controls_at = time;
    }
    let wanted = keep || (time - shell.fp_controls_at) < CONTROLS_IDLE_SECS;
    let secs = if !anim { 0.0 } else if wanted { 0.30 } else { 0.48 };
    ui.anim(id("fp-controls-vis"), if wanted { 1.0 } else { 0.0 }, secs, if wanted { Curve::Ios } else { Curve::FastOutSlowIn })
}

// the song's side: its words or the queue over its name, the string and the buttons, or those alone in the middle
#[allow(clippy::too_many_arguments)]
fn song_side(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, url: &str, time: f32, (w, h): (f32, f32), anim: bool) {
    let dur = if anim { 0.36 } else { 0.0 };
    let list = ui.flag(id("fp-list"), shell.queue_open, dur);
    let words = ui.flag(id("fp-words"), shell.lyrics_open && !shell.queue_open, dur);
    let away = words.max(list);
    let place = shell.theme.placement(1).apply(Rect::new((w * SONG_FROM).min(w - 330.0), 0.0, (w * 0.4).clamp(310.0, 620.0), h), w, h);
    let low = Spots::new(place, 40.0, 30.0);
    // with nothing over it the song sits in the middle of its side
    let lift = (h - 30.0 - low.height()) * 0.5 * (1.0 - away);
    let spots = Spots::new(place, 40.0, 30.0 + lift.max(0.0));
    if away > 0.001 {
        let column = shell.theme.placement(2).apply(low.stage(), w, h);
        module_theme::lyrics_background(shell, scene, column, url, time, anim);
        let effect = shell.theme.lyrics_effect(if anim { time } else { 0.0 });
        if let Some(effect) = &effect {
            scene.push_layer(Layer::new(column).shader(module_theme::size(effect.clone(), scene, column)));
        }
        now::over(shell, ui, scene, text_system, &low, words, list);
        if effect.is_some() {
            scene.pop_layer();
        }
    }
    now::controls(shell, ui, scene, text_system, &spots, 1.0);
    now::more_row(shell, ui, scene, text_system, spots.more_row(), true);
}

// a square cover, or one that fills its side and melts into the room
fn cover(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, url: &str, edge: bool, (w, h): (f32, f32), anim: bool) {
    let rest = if shell.playing() || edge { 1.0 } else { 0.94 };
    let k = ui.anim(id("fp-cover-size"), rest, if anim { 0.5 } else { 0.0 }, Curve::Ios);
    let side = if edge { (w * 0.64).max(h) } else { (h * 0.7).min(w * 0.42) };
    let rect = if edge { Rect::new(0.0, (h - side) * 0.5, side, side) } else { Rect::new(w * 0.275 - side * k * 0.5, (h - side * k) * 0.5, side * k, side * k) };
    let scale = scene.scale();
    let song = shell.current.as_ref().map(|s| id(&s.id)).unwrap_or(0);
    let still = cover_fade::cover(ui, id("fp-cover"), url, anim, |u| shell.images.get(&shell.backend, u, side, side, scale));
    let live = shell.yt_video_image.or(shell.canvas_image);
    let live_fade = ui.flag(sub(id("fp-canvas-fade"), song), live.is_some(), if anim { 0.45 } else { 0.0 });
    if edge {
        let fade = Some(((w * 0.62, 0.0), (w * 0.26, 0.0)));
        for (image, alpha) in [still.under, still.over, live.map(|l| (l, live_fade))].into_iter().flatten() {
            scene.image_ramped(image, rect, alpha, [fade, None]);
        }
        // darker under the buttons, all the way across so it has no end to see
        scene.fill(Rect::new(0.0, 0.0, w, 110.0), 0.0, Fill::Linear { from: (0.0, 0.0), to: (0.0, 110.0), start: Color::BLACK.with_alpha(0.36), end: Color::BLACK.with_alpha(0.0) });
        return;
    }
    let corner = crate::theme::cover_corner(20.0);
    scene.soft(rect.translate(0.0, 26.0), corner, 34.0, Color::BLACK.with_alpha(0.45));
    if still.gap() > 0.001 && live.is_none() {
        scene.fill(rect, corner, SURFACE);
    }
    still.draw(scene, rect, corner, 1.0);
    if let Some(live) = live {
        scene.image(live, rect, corner, live_fade);
    }
}

// back to the page, the whole screen and the volume, along the top
fn corners(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, shown: f32, bright: bool) {
    let close = icon_button(ui, id("fp-close"), "down", (24.0, 24.0), 44.0, 1.0);
    let mut left = row().gap(4.0).opacity(shown).child(close);
    if !crate::system::MOBILE {
        left = left.child(icon_button(ui, id("fp-fullscreen"), "expand", (20.0, 20.0), 44.0, 1.0));
    }
    if let Some(badge) = shell.sleep_timer.badge() {
        left = left.child(now::sleep_badge(ui, badge));
    }
    let x = if shell.mac { 84.0 } else { 16.0 };
    let at = Rect::new(x, 10.0, 260.0, 44.0);
    if bright {
        moth::in_the_dark(scene, |scene| ui.render(scene, text_system, left, at));
    } else {
        ui.render(scene, text_system, left, at);
    }
    // while a phone is steered the bar moves the phone's volume, and hides for an older phone that doesn't say its volume
    if shell.steered().is_none_or(|r| r.volume.is_some()) {
        let bar = row().justify_end().opacity(shown).child(volume::mini(shell, ui));
        ui.render(scene, text_system, bar, Rect::new(w - 330.0, 10.0, 180.0, 44.0));
    }
}

// the string the song runs along, or an add-on's own bar
pub(super) fn seek_line<'a>(shell: &Shell, ui: &mut Ui, progress: f32, tall: f32) -> El<'a> {
    let seek = id("fp-seek");
    let at = ui.scrub_fraction(seek).unwrap_or(progress);
    let url = shell.current.as_ref().map(|song| shell.backend.downloads.song_cover(song)).unwrap_or_default();
    let anim = animations_enabled(&shell.settings);
    match shell.theme.seek(anim && shell.playing(), if anim { ui.time() } else { 0.0 }, at, ui.dragging(seek), module_theme::accent(shell, &url)) {
        Some(effect) => row().h(tall).w_full().child(div().id(seek).says(shell.how_far()).h(16.0).grow(1.0).child(effect)),
        None => moth::string(shell, ui, progress, tall),
    }
}

// how far in the song is and how long it runs, at either end of the seek line
pub(super) fn time_row<'a>(position: f64, duration: f64) -> El<'a> {
    let time = |at: f64| text(clock(at), font(14.0, TEXT_SECONDARY));
    row().w_full().justify_between().child(time(position)).child(time(duration))
}

// shuffle, previous, play, next and repeat in one row, the shell answers their clicks by id
pub(super) fn transport_row<'a>(shell: &Shell, ui: &mut Ui, size: f32) -> El<'a> {
    let (prev, next, play) = (id("fp-prev"), id("fp-next"), id("fp-play"));
    let (back, on) = (ui.clicked(prev), ui.clicked(next));
    let back = skip_glyph(ui, prev, true, back, 27.0, TEXT);
    let on = skip_glyph(ui, next, false, on, 27.0, TEXT);
    let pose = shell.theme.transport_motion(shell.player.theme_audio(), animations_enabled(&shell.settings));
    let glyph = play_glyph(ui, play, shell.playing(), size * 0.34, ACCENT_INK).scale(pose.scale).offset(pose.x, pose.y).opacity(pose.opacity);
    let themed_like = shell.current.is_some() && shell.theme.declares_action("like");
    row().w_full().justify_between()
        .child(mode_button(ui, id("fp-shuffle"), "shuffle", shell.shuffle, 48.0).margin(0.0, 0.0, 0.0, -10.0))
        .child(round_button(ui, prev, back, 56.0))
        .child(play_button(ui, play, glyph, size))
        .child(round_button(ui, next, on, 56.0))
        .child(mode_button(ui, id("fp-repeat"), if shell.repeat == 1 { "repeatOne" } else { "repeat" }, shell.repeat != 0, 48.0).margin(0.0, -10.0, 0.0, 0.0))
        .child_if(themed_like, || {
            let pose = shell.theme.like_motion(false, animations_enabled(&shell.settings));
            let liked = shell.current_liked();
            row().offset(pose.x, pose.y).scale(pose.scale).opacity(pose.opacity).child(mode_button(ui, id("theme-fp-like"), if liked { "heartFilled" } else { "heart" }, liked, 48.0))
        })
}

// shuffle and repeat, quiet until they're on
pub(super) fn mode_button<'a>(ui: &mut Ui, me: Id, name: &'static str, on: bool, size: f32) -> El<'a> {
    let lit = hover(ui, me);
    let t = ui.flag(sub(me, 4), on, 0.25);
    let press = bounce(ui, me, 1.06, 0.88);
    row().id(me).size(size, size).center().no_shrink().scale(press)
        .child(icon(name, 23.0, TEXT_SECONDARY.lerp(TEXT, lit)).opacity(1.0 - t))
        .child(row().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().opacity(t).child(icon(name, 23.0, ACCENT)))
}

// a transport glyph on a disc that lights under the pointer and gives under a press
pub(super) fn round_button<'a>(ui: &mut Ui, me: Id, glyph: El<'a>, size: f32) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.05, 0.90);
    row().id(me).size(size, size).radius(size * 0.5).center().no_shrink().bg(Color::WHITE.with_alpha(0.13 * lit)).scale(press).child(glyph)
}

// the play button, a ball lit from its upper left in the song's two colours
pub(super) fn play_button<'a>(ui: &mut Ui, me: Id, glyph: El<'a>, size: f32) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.04, 0.92);
    row().id(me).size(size, size).center().no_shrink().scale(press).child(
        crate::ui::paint(move |p, r| {
            let look = moth::colours(p.scene);
            let half = r.w * 0.5;
            p.scene.soft(r.translate(0.0, 14.0).inset(8.0), half, 17.0, look.figure.with_alpha(0.36 + 0.14 * lit));
            p.scene.fill(r, half, Fill::Radial { center: (r.x + r.w * 0.38, r.y + r.h * 0.28), radius: (r.w * 0.6, r.h * 0.6), inner: look.second, outer: look.figure, eased: false });
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
    ).child(glyph)
}

// seconds the way the player shows them, like 3 07
pub(super) fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
