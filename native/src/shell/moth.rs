// the player with hummoth's own look: a round cover with a moth's wings of sound rings around it, and a seek bar that's a plucked string

use super::settings_prefs::{animations_enabled, pref_bool};
use super::own::Shape;
use super::{cover_fade, player_styles, Shell};
use crate::gfx::{Color, Fill, ImageId, PluckedString, Rect, Scene, TextSystem};
use crate::look::{Look, HOUSE, PLAIN};
use crate::theme::bold;
use crate::ui::{div, id, paint, sub, El, Spring, Ui};
use std::f32::consts::{PI, TAU};

// the lines a front and a back wing are engraved with
const FRONT: usize = 17;
const BACK: usize = 14;
// how long each line waits after the one inside it, so a beat runs out along the wing
const LAG: f32 = 0.021;
// how much smaller the wings are held while nothing plays
const FOLDED: f32 = 0.16;
// how fast the cover turns, in radians a second
const TURNING: f32 = 0.16;
// how much of the screen's width the cover has to be thrown before the song changes
const SKIP_AT: f32 = 0.2;
// how far up it has to be pulled before letting go throws it
const THROW_AT: f32 = 70.0;
// how long a new song's colours take to spread
const WASH_SECS: f32 = 0.7;

#[derive(Default)]
pub(crate) struct MothUi {
    wings: Spring,
    side: Spring,
    lean: Spring,
    burst: Spring,
    size: Spring,
    // the string where a finger has it, and the knob on it
    pull: Spring,
    knob: Spring,
    // which way this finger went first, sideways or not, and how far it has gone
    sideways: Option<bool>,
    moved: (f32, f32),
    held: bool,
    // the song's on its way out to this side
    leaving: f32,
    // how far it's been lifted, and whether it's off the top on its way to another device
    lift: Spring,
    flying: bool,
    lifted: bool,
    on_cover: bool,
    posed: bool,
    // how far round the cover has turned
    turn: f32,
    // when the last two beats landed, how hard, and how loud the low end usually is
    beats: [(f32, f32); 2],
    usual: f32,
    song: Option<String>,
    // the frame this last moved on, so it only steps once a frame
    stepped: u64,
}

// the look everything is drawn in, the one it's coming from, and when that started
pub(crate) struct Wearing {
    from: Look,
    to: Look,
    since: f32,
}

impl Default for Wearing {
    fn default() -> Self {
        Self { from: HOUSE, to: HOUSE, since: f32::MIN }
    }
}

pub(crate) fn song_colours(shell: &Shell) -> bool {
    pref_bool(&shell.settings, &["appearance", "songColours"], true) && !shell.theme.active()
}

// this frame's colours, none when they're off
pub(super) fn wear(shell: &mut Shell, ui: &mut Ui) -> Option<Look> {
    if !song_colours(shell) {
        return None;
    }
    let wanted = if let Some(mood) = shell.asks_look() { mood } else { match &shell.current {
        // until the cover lands it stays in the colours it has
        Some(song) => shell.images.look(&song.thumbnail).unwrap_or(shell.wearing.to),
        None => HOUSE,
    } };
    let now = ui.time();
    let wearing = &mut shell.wearing;
    if wanted != wearing.to {
        *wearing = Wearing { from: mix(wearing, now), to: wanted, since: now };
    }
    if now - wearing.since < WASH_SECS {
        ui.keep_moving();
    }
    Some(mix(wearing, now))
}

fn mix(w: &Wearing, now: f32) -> Look {
    let t = ((now - w.since) / (WASH_SECS * 0.6)).clamp(0.0, 1.0);
    if t >= 1.0 { w.to } else { w.from.lerp(w.to, t * t * (3.0 - 2.0 * t)) }
}

pub(super) fn on(shell: &Shell) -> bool {
    player_styles::picked(&shell.settings) == player_styles::Style::Moth
}

// what the wings are drawn in, song colours or not
pub(crate) fn colours(scene: &Scene) -> Look {
    scene.look.unwrap_or(PLAIN)
}

// the dark room and the light the song throws into it, centred at light and this far across and down
pub(super) fn room(scene: &mut Scene, rect: Rect, look: &Look, light: (f32, f32), reach: (f32, f32)) {
    scene.fill(rect, 0.0, look.deep);
    glow(scene, rect, look, light, reach);
}

pub(crate) fn glow(scene: &mut Scene, rect: Rect, look: &Look, light: (f32, f32), reach: (f32, f32)) {
    scene.fill(rect, 0.0, Fill::Radial { center: light, radius: reach, inner: look.ground, outer: look.ground.with_alpha(0.0), eased: true });
}

// the player's room, where a new song's colour spreads out from its cover
pub(super) fn ground(shell: &Shell, scene: &mut Scene, rect: Rect, from: (f32, f32), time: f32) {
    let look = colours(scene);
    let (light, reach) = ((rect.x + rect.w * 0.5, rect.y + rect.h * 0.35), (rect.w * 1.3, rect.h * 0.65));
    let t = ((time - shell.wearing.since) / WASH_SECS).clamp(0.0, 1.0);
    if scene.look.is_none() || t >= 1.0 {
        return room(scene, rect, &look, light, reach);
    }
    room(scene, rect, &shell.wearing.from, light, reach);
    let r = rect.w.hypot(rect.h) * (1.0 - (1.0 - t).powi(3));
    scene.push_clip(rect, 0.0);
    scene.push_clip(Rect::new(from.0 - r, from.1 - r, r * 2.0, r * 2.0), r);
    room(scene, rect, &shell.wearing.to, light, reach);
    scene.pop_clip();
    scene.pop_clip();
}

// moves everything on by a frame, and changes the song when the cover was thrown far enough
pub(super) fn step(shell: &mut Shell, ui: &mut Ui, w: f32, throwable: bool) {
    if shell.moth.stepped == ui.frame() {
        return;
    }
    let anim = animations_enabled(&shell.settings);
    let (now, dt) = (ui.time(), ui.dt());
    let playing = shell.playing();
    let held = shell.along.holds();
    let audio = shell.player.theme_audio();
    let key = shell.current.as_ref().map(|s| s.id.clone());
    let mut thrown = 0.0;
    let mut away = false;
    let phone = shell.phone;
    let m = &mut shell.moth;
    let first = m.stepped == 0;
    m.stepped = ui.frame();
    if first {
        m.size = Spring::at(1.0);
        m.wings = Spring::at(if playing { 1.0 } else { 0.0 });
    }

    // a new song shakes the wings open again
    if m.song != key {
        m.song = key;
        m.turn = 0.0;
        if !first {
            m.size = Spring::at(0.86);
            m.burst.v = 5.0;
        }
    }

    // a beat is the low end jumping over what it usually is
    let low = audio[0];
    if playing && low > m.usual * 1.22 + 0.04 && now - m.beats[0].0 > 0.24 {
        m.beats = [(now, ((low - m.usual) * 3.0).clamp(0.45, 1.0)), m.beats[0]];
    }
    m.usual += (low - m.usual) * (1.0 - (-dt * if low > m.usual { 5.0 } else { 2.0 }).exp());

    // a finger's sideways travel carries the cover, and on a computer the mouse can hold it too
    let me = id("moth-cover");
    let hand = if phone {
        let (dx, dy) = (ui.input.raw_scroll_x(), ui.input.raw_scroll_y());
        if !ui.input.touching {
            m.sideways = None;
            m.moved = (0.0, 0.0);
            // only a finger that began on the cover can throw it off the top
            m.on_cover = ui.rect(me).zip(ui.input.pointer).is_none_or(|(r, (x, y))| Rect::new(r.x - 50.0, r.y - 50.0, r.w + 100.0, r.h + 100.0).contains(x, y));
            None
        } else {
            m.moved = (m.moved.0 - dx, m.moved.1 - dy);
            if m.sideways.is_none() && m.moved.0.hypot(m.moved.1) > 3.0 {
                m.sideways = Some(m.moved.0.abs() > m.moved.1.abs());
            }
            throwable.then_some(m.moved).filter(|_| m.sideways.is_some())
        }
    } else {
        let held = ui.dragging(me);
        let from = ui.gesture_origin(me);
        let moved = held.then(|| ui.input.pointer.zip(from).map(|(at, from)| (at.0 - from.0, at.1 - from.1))).flatten();
        // the way it first went is the way it goes
        if moved.is_none() {
            m.sideways = None;
        } else if let Some((x, y)) = moved.filter(|(x, y)| m.sideways.is_none() && x.hypot(*y) > 3.0) {
            m.sideways = Some(x.abs() > y.abs());
        }
        moved.filter(|_| m.sideways.is_some())
    };
    // up is for another device, and the phone's player comes down by itself
    let up = hand.filter(|_| m.sideways == Some(false) && (m.on_cover || !phone)).map(|(_, y)| y.min(0.0));
    let hand = hand.filter(|_| m.sideways == Some(true)).map(|(x, _)| x);
    if let Some(y) = up {
        if !m.flying {
            m.lift.v = (y - m.lift.x) / dt.max(0.004) * 0.5 + m.lift.v * 0.5;
            m.lift.x = y;
        }
        m.lifted = true;
    } else if std::mem::take(&mut m.lifted) && m.lift.x < -THROW_AT {
        // a flick or a long pull lets go of it
        m.flying = m.lift.x + m.lift.v * 0.1 < -THROW_AT * 1.6;
    }
    if m.posed {
        (m.lift.x, m.lifted) = (-THROW_AT * 1.2, true);
    } else if m.flying {
        m.lift.step(-w.max(700.0) * 1.3, 200.0, 1.0, dt);
        if !anim || m.lift.x < -w.max(700.0) * 0.8 {
            away = true;
            m.flying = false;
            m.lift = Spring { x: -w.max(700.0) * 0.8, v: 0.0 };
        }
    } else if up.is_none() {
        m.lift.step(0.0, 120.0, 0.7, dt);
        if !anim {
            m.lift = Spring::default();
        }
    }
    if let Some(x) = hand {
        if m.leaving == 0.0 {
            m.side.v = (x - m.side.x) / dt.max(0.004) * 0.5 + m.side.v * 0.5;
            m.side.x = x;
        }
    } else if m.held && m.leaving == 0.0 {
        // only the moment it's let go decides, or the next cover sliding in would count as thrown too
        let going = m.side.x + m.side.v * 0.12;
        if going.abs() > w * SKIP_AT && m.side.x.abs() > 12.0 {
            m.leaving = going.signum();
        }
    }
    m.held = hand.is_some();
    if m.leaving != 0.0 {
        // out past the edge, then the next one comes in from the other side
        m.side.step(m.leaving * w * 1.1, 260.0, 1.0, dt);
        if !anim || m.side.x.abs() > w * 0.72 {
            thrown = m.leaving;
            m.side = Spring { x: -m.leaving * w * 0.72, v: m.leaving * 700.0 };
            m.leaving = 0.0;
        }
    } else if hand.is_none() {
        m.side.step(0.0, 210.0, 0.72, dt);
    }
    let lean = (m.side.v * 0.0022).clamp(-3.0, 3.0);
    m.lean.step(lean, 90.0, 0.37, dt);
    let spread = if playing { 1.0 } else { 0.0 };
    if playing && anim && !held {
        m.turn += dt * TURNING;
    }
    m.wings.step(spread, 70.0, 0.54, dt);
    m.burst.step(0.0, 160.0, 0.36, dt);
    m.size.step(1.0, 150.0, 0.57, dt);
    if !anim {
        m.wings = Spring::at(spread);
        (m.lean, m.burst, m.size) = (Spring::default(), Spring::default(), Spring::at(1.0));
    }

    // the string follows the finger up and down as well as along, and twangs when it's let go
    let seek = id("fp-seek");
    let held = ui.dragging(seek);
    let bend = held.then(|| ui.rect(seek).zip(ui.input.pointer)).flatten().map(|(r, at)| (at.1 - r.y - r.h * 0.5).clamp(-24.0, 24.0));
    match bend {
        Some(to) if anim => m.pull.step(to, 900.0, 0.9, dt),
        _ => m.pull.step(0.0, 520.0, if anim { 0.2 } else { 1.0 }, dt),
    }
    m.knob.step(if held { 1.0 } else { 0.0 }, 400.0, 0.45, dt);

    let still = |s: &Spring, to: f32| s.settled(to);
    let resting = still(&m.side, 0.0) && still(&m.lift, 0.0) && still(&m.lean, 0.0) && still(&m.burst, 0.0) && still(&m.size, 1.0) && still(&m.pull, 0.0) && (still(&m.knob, 0.0) || held) && still(&m.wings, spread);
    if !resting {
        ui.keep_moving();
    } else if playing && anim {
        ui.keep_swaying();
    }
    if away {
        super::play_on::throw(shell);
    }
    // throwing it left brings the next song, like turning a page
    if thrown < 0.0 {
        shell.next();
    } else if thrown > 0.0 {
        shell.previous();
    }
}

// whether this finger set off sideways, so the player doesn't also come down with it
pub(super) fn sideways(shell: &Shell) -> bool {
    shell.moth.sideways == Some(true) || shell.moth.leaving != 0.0
}

// a song thrown here from another device drops in from the top
// held up in someone's hand, for a snapshot
pub(super) fn hold_up(shell: &mut Shell) {
    shell.moth.posed = true;
}

pub(super) fn land(shell: &mut Shell) {
    shell.moth.lift = Spring { x: -760.0, v: 0.0 };
    shell.moth.burst.v = 4.0;
}

// how far up it's being pulled, for the words that say where it'll go
pub(super) fn lifted(shell: &Shell) -> f32 {
    if shell.moth.lifted { (-shell.moth.lift.x / THROW_AT).max(0.0) } else { 0.0 }
}

// says where the song will land while it's pulled up, with a dotted way up to it
pub(super) fn throw_hint(shell: &Shell, scene: &mut Scene, text: &mut TextSystem, area: Rect) {
    let pull = lifted(shell);
    if pull < 0.15 {
        return;
    }
    let look = colours(scene);
    let show = ((pull - 0.15) / 0.85).min(1.0);
    let ready = pull >= 1.0;
    let words = super::play_on::throw_words(shell);
    let style = bold(15.0, if ready { look.deep } else { look.ink }).lines(1);
    let wide = text.measure(&words, &style).0 + 36.0;
    let pill = Rect::new(area.x + (area.w - wide) * 0.5, area.y, wide, 40.0);
    scene.push_opacity(show);
    scene.fill(pill, 20.0, if ready { look.figure } else { look.panel() });
    scene.text(text, &words, pill.x + 18.0, pill.y + 11.0, &style);
    scene.pop_opacity();
}

// whether the cover has been carried anywhere by a hand
pub(super) fn moving(shell: &Shell) -> bool {
    let m = &shell.moth;
    m.side.x.abs() > 4.0 || m.lift.x.abs() > 4.0 || m.leaving != 0.0 || m.flying
}

// draws words and marks in the room's dark instead of its light, for on top of the bright colour
pub(super) fn in_the_dark(scene: &mut Scene, draw: impl FnOnce(&mut Scene)) {
    let worn = scene.look;
    scene.look = worn.map(|look| Look { ink: look.deep, ..look });
    draw(scene);
    scene.look = worn;
}

// how far a beat still pushes a ring that felt it late
fn push(m: &MothUi, now: f32, lag: f32) -> f32 {
    let since = |b: (f32, f32)| {
        let t = now - b.0 - lag;
        if t <= 0.0 { 0.0 } else { (-7.0 * t).exp() * (1.0 - (-60.0 * t).exp()) * b.1 }
    };
    since(m.beats[0]).max(since(m.beats[1]))
}

// how hard the music beats right now, felt this much late
pub(super) fn beat(shell: &Shell, now: f32, late: f32) -> f32 {
    if shell.playing() { push(&shell.moth, now, late) } else { 0.0 }
}

// a hand turns the record this much further
pub(super) fn turn_by(shell: &mut Shell, by: f32) {
    shell.moth.turn += by;
}

// how far round the playing cover has turned
pub(super) fn turned(shell: &Shell) -> f32 {
    shell.moth.turn
}

// where the cover sits and how big it is, before the beat and the finger move it
#[derive(Clone, Copy)]
pub(super) struct Perch {
    pub center: (f32, f32),
    pub across: f32,
    // how much of the wings shows, and how much room there is for them on either side of the middle
    pub wings: f32,
    pub reach: f32,
    // how much a throw and a beat move it, none while it's small in a header or the mini player
    pub loose: f32,
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, perch: Perch) {
    let look = colours(scene);
    let anim = animations_enabled(&shell.settings);
    let now = ui.time();
    let m = &shell.moth;
    let playing = shell.playing() && anim;
    let hit = if playing { push(m, now, 0.0) } else { 0.0 };
    let side = m.side.x * perch.loose;
    let center = (perch.center.0 + side, perch.center.1 + side.abs() * 0.06 + m.lift.x * perch.loose);
    let size = 1.0 + (m.size.x - 1.0) * perch.loose;
    let across = perch.across * size;
    let fold = (1.0 - m.side.x.abs() / (perch.across * 1.1)).clamp(0.0, 1.0);

    if perch.wings > 0.004 {
        let r = across * 0.5;
        let w = Wings {
            center,
            r,
            gap: ((perch.reach - r - 6.0) / FRONT as f32).min(r * 0.115).max(0.5),
            open: (1.0 - FOLDED + FOLDED * m.wings.x) * fold,
            live: if playing { 1.0 } else { 0.0 },
            alpha: perch.wings,
            shape: shell.moth_shape(),
            played: super::along::played(shell, &look),
        };
        wings(scene, &look, m, now, &w);
    }

    let r = across * 0.5 * (1.0 + hit * 0.03 * perch.loose);
    let url = shell.current.as_ref().map(|s| shell.backend.downloads.song_cover(s)).unwrap_or_default();
    let s = scene.scale();
    // the mini player's small copy stands in until the big one lands
    let big = if shell.phone { 230.0 } else { 300.0 };
    let still = cover_fade::cover(ui, id("moth-art"), &url, anim, |u| shell.images.get(&shell.backend, u, big, big, s).or_else(|| shell.images.get(&shell.backend, u, 44.0, 44.0, s)));
    let live = shell.yt_video_image.or(shell.canvas_image);
    let song = shell.current.as_ref().map(|s| id(&s.id)).unwrap_or(0);
    let live_fade = ui.flag(sub(id("moth-live"), song), live.is_some(), if anim { 0.45 } else { 0.0 });
    // a moving picture stays upright, only a still cover turns
    let turn = shell.moth.turn * (1.0 - live_fade);
    let pictures = [still.under, still.over, live.map(|l| (l, live_fade))];
    disc(scene, &pictures, center, r, turn);
}

// a cover as a record: a soft shadow under it and light from above along its edge
pub(crate) fn disc(scene: &mut Scene, pictures: &[Option<(ImageId, f32)>], center: (f32, f32), r: f32, turn: f32) {
    let look = colours(scene);
    let rect = Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0);
    scene.soft(rect.translate(0.0, r * 0.14), r, r * 0.17, Color::BLACK.with_alpha(0.42));
    if !pictures.iter().flatten().any(|(_, a)| *a > 0.999) {
        scene.fill(rect, r, look.panel());
    }
    for (image, alpha) in pictures.iter().flatten().filter(|(_, a)| *a > 0.001) {
        scene.disc(*image, center, r, turn, *alpha);
    }
    scene.arc(center, r - 0.6, -PI * 0.5, 1.15, 1.2, look.ink.with_alpha(0.42));
    scene.stroke(rect, r, 1.0, look.ink.with_alpha(0.1));
}

struct Wings {
    center: (f32, f32),
    r: f32,
    gap: f32,
    open: f32,
    live: f32,
    alpha: f32,
    shape: Shape,
    // while someone plays along, each fourth line belongs to one of the song's parts
    played: Option<super::along::Played>,
}

// wings engraved in fine lines either side of the cover, each line feeling the beat a moment after the one inside it
fn wings(scene: &mut Scene, look: &Look, m: &MothUi, now: f32, w: &Wings) {
    let ((cx, cy), r, gap, own) = (w.center, w.r, w.gap, w.shape);
    let flap = (now * 2.6).sin() * 0.05 * w.live + (1.0 - w.open) * 0.5;
    // the front pair reaches up and out, the back pair down
    for (tilt, spread, long, lines) in [(-0.5 + flap, own.front, 1.0, FRONT), (0.52 - flap, 0.4, own.tail, BACK)] {
        let lines = ((lines as f32 * own.grown).round() as usize).max(4);
        for k in 0..lines {
            let n = k as f32;
            let u = n / (lines - 1) as f32;
            let accent = k % own.stripe == own.stripe - 1;
            // the music, drums, bass and voice take turns, and in singing only the voice's lines come and go
            let who = [3, 1, 2, 0][k % 4];
            let level = w.played.as_ref().map_or(1.0, |p| { let plain = if accent { p.levels[0] } else { 1.0 }; plain + (p.levels[who] - plain) * p.own });
            if level < 0.01 {
                continue;
            }
            let hit = push(m, now, n * LAG) * w.live * w.played.as_ref().map_or(1.0, |p| p.levels[1]);
            let out = r + 9.0 * (r / 80.0).min(1.0) + n * gap * long * w.open + hit * 5.0 * (1.0 - u * 0.4) + m.burst.x * (n + 1.0) * 1.6 + (1.0 - level) * gap * 3.0;
            let half = (spread * (1.0 - 0.8 * u.powf(2.1)) * (0.7 + 0.3 * w.open)).max(0.01);
            let mid = tilt + if tilt < 0.0 { -0.26 } else { 0.2 } * u * u;
            let mut colour = if accent { look.second } else { look.figure };
            let mut lean = m.lean.x * (n + 1.0) * 0.006;
            if let Some(p) = &w.played {
                colour = colour.lerp(p.colours[who], p.own);
                lean += p.lag * (0.3 + u);
            }
            let colour = colour.with_alpha((0.95 - u * 0.62) * (0.74 + hit * 0.26) * w.alpha * level);
            for angle in [mid + lean, PI - mid + lean] {
                scene.arc((cx, cy), out.max(1.0), angle, half, if accent { 1.9 } else { 1.05 }, colour);
                // an echo runs on out past the wing, a ring for every repeat
                if let Some(p) = w.played.as_ref().filter(|p| p.glow > 0.02 && k % 4 == 3) {
                    for j in 1..4 {
                        let past = (j as f32 * 13.0 + (p.beat / 0.75).fract() * 13.0) * (r / 95.0).min(1.3);
                        scene.arc((cx, cy), out + past * p.glow, angle, half, 1.0, look.second.with_alpha((0.95 - u * 0.62) * w.alpha * p.glow * 0.55f32.powi(j)));
                    }
                }
            }
        }
    }
    let far = r + gap * FRONT as f32 * 0.56 * own.grown * w.open;
    let low = r + gap * BACK as f32 * 0.5 * own.grown * own.tail * w.open;
    let lag = w.played.as_ref().map_or(0.0, |p| p.lag * 0.86);
    for way in [-1.0f32, 1.0] {
        // both sides go the way the record's turned
        let (sin, cos) = (-0.6 + flap + lag * way).sin_cos();
        let (low_sin, low_cos) = (0.62 - flap + lag * way).sin_cos();
        // the eye on each front wing, and a smaller one on the back once it's old enough
        let eye = (cx + way * cos * far, cy + sin * far);
        let back = (cx + way * low_cos * low, cy + low_sin * low);
        for (eye, rings, size) in [(eye, own.eyes, 4.0), (back, if own.back_eyes { own.eyes.min(3) } else { 0 }, 2.8)] {
            for k in 0..rings {
                scene.arc(eye, (size - 1.0 + k as f32 * size) * (r / 80.0).clamp(0.4, 1.4), 0.0, PI, 1.1, look.second.with_alpha((0.9 - k as f32 * 0.64 / rings as f32) * w.alpha));
            }
        }
        // a feeler that swings as the cover's pushed about
        let sway = m.lean.x * 0.1 + push(m, now, 0.0) * 0.05 * w.live;
        let at = |x: f32, y: f32| (cx + way * r * x, cy - r * y);
        let f = own.feelers;
        if let Some((c, radius, mid, half)) = arc_through(at(0.2, 1.02), at(0.485 * f + sway * 0.3 * way, 1.02 + 0.615 * f), at(0.92 * f + sway * way, 1.02 + 0.84 * f)) {
            scene.arc(c, radius, mid, half, 1.3, look.second.with_alpha(0.85 * w.alpha));
        }
    }
}

// one that sits still with its wings open, for a page about it
pub(super) fn portrait(scene: &mut Scene, rect: Rect, shape: Shape, cover: Option<ImageId>) {
    let look = colours(scene);
    let center = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.52);
    let r = (rect.h * 0.21).min(rect.w * 0.15);
    wings(scene, &look, &MothUi::default(), 0.0, &Wings { center, r, gap: r * 0.115, open: 1.0, live: 0.0, alpha: 1.0, shape, played: None });
    disc(scene, &[cover.map(|c| (c, 1.0))], center, r, 0.0);
}

// the piece of a circle that runs from a to c by way of b
fn arc_through(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> Option<((f32, f32), f32, f32, f32)> {
    let d = 2.0 * (a.0 * (b.1 - c.1) + b.0 * (c.1 - a.1) + c.0 * (a.1 - b.1));
    if d.abs() < 1e-3 {
        return None;
    }
    let sq = |p: (f32, f32)| p.0 * p.0 + p.1 * p.1;
    let o = ((sq(a) * (b.1 - c.1) + sq(b) * (c.1 - a.1) + sq(c) * (a.1 - b.1)) / d, (sq(a) * (c.0 - b.0) + sq(b) * (a.0 - c.0) + sq(c) * (b.0 - a.0)) / d);
    let angle = |p: (f32, f32)| (p.1 - o.1).atan2(p.0 - o.0);
    let turn = |from: f32, to: f32| (to - from + PI).rem_euclid(TAU) - PI;
    // each half of a feeler is well under half a circle, so the short way round is the right one
    let (first, second) = (turn(angle(a), angle(b)), turn(angle(b), angle(c)));
    let whole = first + second;
    Some((o, (a.0 - o.0).hypot(a.1 - o.1), angle(a) + whole * 0.5, whole.abs() * 0.5))
}

// the seek bar: it ripples up to the song's place while it plays, and bends to the finger that holds it
pub(super) fn string<'a>(shell: &Shell, ui: &Ui, progress: f32, tall: f32) -> El<'a> {
    let seek = id("fp-seek");
    let progress = ui.scrub_fraction(seek).unwrap_or(progress).clamp(0.0, 1.0);
    let m = &shell.moth;
    let now = ui.time();
    let live = if animations_enabled(&shell.settings) { m.wings.x.clamp(0.0, 1.0) } else { 0.0 };
    let wave = (2.4 + push(m, now, 0.0) * 5.0) * live;
    let (pull, knob) = (m.pull.x, m.knob.x);
    div().id(seek).says(shell.how_far()).h(tall).w_full().child(
        paint(move |p, r| {
            let look = colours(p.scene);
            let line = PluckedString { x0: r.x, at: r.x + r.w * progress, y: r.y + r.h * 0.5, wave, phase: (now * 9.0).rem_euclid(TAU), ripple: 0.12, pull, spread: 46.0 };
            p.scene.string(&line, line.at, r.right(), 1.2, look.ink.with_alpha(0.34));
            if r.w * progress > 1.0 {
                p.scene.string(&line, r.x, line.at, 2.2, look.figure);
            }
            let dot = 7.0 + knob * 6.0;
            p.scene.fill(Rect::new(line.at - dot, line.y + pull - dot, dot * 2.0, dot * 2.0), dot, look.ink);
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
    )
}

// the mouse can take hold of the cover here and throw it, the way a finger does on a phone
pub(super) fn handle(ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, perch: &Perch) {
    let (c, r) = (perch.center, perch.across * 0.5);
    ui.render(scene, text, div().id(id("moth-cover")).w_full().h_full(), Rect::new(c.0 - r, c.1 - r, r * 2.0, r * 2.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arc_passes_its_three_points() {
        let (a, b, c) = ((10.0, 0.0), (0.0, -10.0), (-10.0, 0.0));
        let (o, r, mid, half) = arc_through(a, b, c).unwrap();
        assert!(o.0.hypot(o.1) < 1e-3 && (r - 10.0).abs() < 1e-3);
        assert!((mid + PI / 2.0).abs() < 1e-3 && (half - PI / 2.0).abs() < 1e-3);
        assert!(arc_through((0.0, 0.0), (1.0, 1.0), (2.0, 2.0)).is_none());
    }

    #[test]
    fn a_beat_reaches_the_outer_rings_later_and_fades() {
        let m = MothUi { beats: [(1.0, 1.0), (0.0, 0.0)], ..Default::default() };
        assert_eq!(push(&m, 1.01, LAG), 0.0);
        assert!(push(&m, 1.05, 0.0) > 0.5);
        assert!(push(&m, 2.0, 0.0) < 0.01);
    }
}
