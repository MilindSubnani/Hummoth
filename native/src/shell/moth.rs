// the player with hummoth's own look: a round cover with a moth's wings of sound rings around it, and a seek bar that's a plucked string

use super::settings_prefs::{animations_enabled, pref_bool};
use super::{cover_fade, player_styles, Shell};
use crate::gfx::{PluckedString, Rect, Scene, TextSystem};
use crate::look::{Look, HOUSE, PLAIN};
use crate::theme::SURFACE;
use crate::ui::{div, id, paint, sub, El, Spring, Ui};
use std::f32::consts::{PI, TAU};

const RINGS: usize = 8;
// how long each ring waits after the one inside it, so a beat runs out along the wing
const RING_LAG: f32 = 0.05;
// how open the wings stay while nothing plays
const RESTING: f32 = 0.34;
// how much of the screen's width the cover has to be thrown before the song changes
const SKIP_AT: f32 = 0.2;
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
pub(super) fn wear(shell: &mut Shell, ui: &mut Ui, desk: bool) -> Option<Look> {
    if !song_colours(shell) {
        return None;
    }
    let wanted = match &shell.current {
        // until the cover lands it stays in the colours it has
        Some(song) => shell.images.look(&song.thumbnail).unwrap_or(shell.wearing.to),
        None => HOUSE,
    };
    let now = ui.time();
    let wearing = &mut shell.wearing;
    if wanted != wearing.to {
        *wearing = Wearing { from: mix(wearing, now), to: wanted, since: now };
    }
    if now - wearing.since < WASH_SECS {
        ui.keep_moving();
    }
    Some(Look { desk, ..mix(wearing, now) })
}

fn mix(w: &Wearing, now: f32) -> Look {
    let t = ((now - w.since) / (WASH_SECS * 0.6)).clamp(0.0, 1.0);
    if t >= 1.0 { w.to } else { w.from.lerp(w.to, t * t * (3.0 - 2.0 * t)) }
}

pub(super) fn on(shell: &Shell) -> bool {
    player_styles::picked(&shell.settings) == player_styles::Style::Moth
}

// what the wings are drawn in, song colours or not
pub(super) fn colours(scene: &Scene) -> Look {
    scene.look.unwrap_or(PLAIN)
}

// the page behind it all, a new song's colour spreading out from its cover
pub(super) fn ground(shell: &Shell, scene: &mut Scene, w: f32, h: f32, from: (f32, f32), time: f32) {
    let full = Rect::new(0.0, 0.0, w, h);
    let look = scene.look.take();
    let t = ((time - shell.wearing.since) / WASH_SECS).clamp(0.0, 1.0);
    match look {
        Some(_) if t < 1.0 => {
            scene.fill(full, 0.0, shell.wearing.from.ground);
            let r = w.hypot(h) * (1.0 - (1.0 - t).powi(3));
            scene.fill(Rect::new(from.0 - r, from.1 - r, r * 2.0, r * 2.0), r, shell.wearing.to.ground);
        }
        Some(look) => scene.fill(full, 0.0, look.ground),
        None => scene.fill(full, 0.0, PLAIN.ground),
    }
    scene.look = look;
}

// moves everything on by a frame, and changes the song when the cover was thrown far enough
pub(super) fn step(shell: &mut Shell, ui: &mut Ui, w: f32, throwable: bool) {
    if shell.moth.stepped == ui.frame() {
        return;
    }
    let anim = animations_enabled(&shell.settings);
    let (now, dt) = (ui.time(), ui.dt());
    let playing = shell.playing();
    let audio = shell.player.theme_audio();
    let key = shell.current.as_ref().map(|s| s.id.clone());
    let mut thrown = 0.0;
    let m = &mut shell.moth;
    let first = m.stepped == 0;
    m.stepped = ui.frame();
    if first {
        m.size = Spring::at(1.0);
        m.wings = Spring::at(RESTING);
    }

    // a new song shakes the wings open again
    if m.song != key {
        m.song = key;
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
    let hand = if shell.phone {
        let (dx, dy) = (ui.input.raw_scroll_x(), ui.input.raw_scroll_y());
        if !ui.input.touching {
            m.sideways = None;
            m.moved = (0.0, 0.0);
            None
        } else {
            m.moved = (m.moved.0 - dx, m.moved.1 - dy);
            if m.sideways.is_none() && m.moved.0.hypot(m.moved.1) > 3.0 {
                m.sideways = Some(m.moved.0.abs() > m.moved.1.abs());
            }
            (throwable && m.sideways == Some(true)).then_some(m.moved.0)
        }
    } else {
        let held = ui.dragging(me);
        let from = ui.gesture_origin(me);
        held.then(|| ui.input.pointer.zip(from).map(|(at, from)| at.0 - from.0)).flatten()
    };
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
    let spread = if playing { 1.0 } else { RESTING };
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
    let resting = still(&m.side, 0.0) && still(&m.lean, 0.0) && still(&m.burst, 0.0) && still(&m.size, 1.0) && still(&m.pull, 0.0) && (still(&m.knob, 0.0) || held) && still(&m.wings, spread);
    if !resting || (playing && anim) {
        ui.keep_moving();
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

// how far a beat still pushes a ring that felt it late
fn push(m: &MothUi, now: f32, lag: f32) -> f32 {
    let since = |b: (f32, f32)| {
        let t = now - b.0 - lag;
        if t <= 0.0 { 0.0 } else { (-7.0 * t).exp() * (1.0 - (-60.0 * t).exp()) * b.1 }
    };
    since(m.beats[0]).max(since(m.beats[1]))
}

// where the cover sits and how big it is, before the beat and the finger move it
#[derive(Clone, Copy)]
pub(super) struct Perch {
    pub center: (f32, f32),
    pub across: f32,
    // how much of the wings shows, and how far below the middle their tips may reach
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
    let center = (perch.center.0 + side, perch.center.1 + side.abs() * 0.06);
    let size = 1.0 + (m.size.x - 1.0) * perch.loose;
    let across = perch.across * size;
    let fold = (1.0 - m.side.x.abs() / (perch.across * 1.1)).clamp(0.0, 1.0);

    if perch.wings > 0.004 {
        let spread = m.wings.x * fold;
        wings(scene, &look, m, now, Wings { center, across, spread, reach: perch.reach, live: if playing { 1.0 } else { 0.0 }, alpha: perch.wings });
    }

    let across = across * (1.0 + hit * 0.035 * perch.loose);
    let rect = Rect::new(center.0 - across * 0.5, center.1 - across * 0.5, across, across);
    let url = shell.current.as_ref().map(|s| s.thumbnail.clone()).unwrap_or_default();
    let s = scene.scale();
    // the mini player's small copy stands in until the big one lands
    let big = if shell.phone { 230.0 } else { 300.0 };
    let still = cover_fade::cover(ui, id("moth-art"), &url, anim, |u| shell.images.get(&shell.backend, u, big, big, s).or_else(|| shell.images.get(&shell.backend, u, 40.0, 40.0, s)));
    let live = shell.yt_video_image.or(shell.canvas_image);
    let song = shell.current.as_ref().map(|s| id(&s.id)).unwrap_or(0);
    let live_fade = ui.flag(sub(id("moth-live"), song), live.is_some(), if anim { 0.45 } else { 0.0 });
    if still.gap() > 0.001 && live.is_none() {
        scene.fill(rect, across * 0.5, SURFACE);
    }
    if live_fade < 0.999 {
        still.draw(scene, rect, across * 0.5, 1.0);
    }
    if let Some(live) = live.filter(|_| live_fade > 0.001) {
        scene.image(live, rect, across * 0.5, live_fade);
    }
}

struct Wings {
    center: (f32, f32),
    across: f32,
    spread: f32,
    reach: f32,
    live: f32,
    alpha: f32,
}

// arcs either side of the cover, pushed out one after another by each beat and folded behind it while nothing plays
fn wings(scene: &mut Scene, look: &Look, m: &MothUi, now: f32, w: Wings) {
    let (cx, cy) = w.center;
    let r0 = w.across * 0.5 + 4.0;
    let gap = w.across * 0.118;
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    for i in (0..RINGS).rev() {
        let n = i as f32;
        let spread = (w.spread * 1.5 - n * 0.09).clamp(0.0, 1.08);
        if spread < 0.02 {
            continue;
        }
        let hit = push(m, now, n * RING_LAG) * w.live;
        let breath = (now * 1.4 - n * 0.5).sin() * 1.6 * w.live;
        let r = (r0 + gap * (n * lerp(0.45, 1.0, spread) + 0.55) + hit * (13.0 - n * 0.8) + breath + m.burst.x * (n + 2.0) * 3.0).max(1.0);
        // wide rings open less, so the tips stop level instead of running into the words under them
        let half = (lerp(0.1, 0.98 - n * 0.035, spread) + hit * 0.16 + m.burst.x * 0.1).min((w.reach / r).min(0.95).asin()).max(0.02);
        let color = if i % 3 == 1 { look.second } else { look.figure }.with_alpha((1.0 - n / (RINGS as f32 + 3.0)) * w.alpha);
        let width = gap * 0.46 * (1.0 + hit * 0.45);
        let off = gap * 0.35;
        let tilt = m.lean.x * (n + 1.0) * 0.012;
        scene.arc((cx + off, cy), r, tilt, half, width, color);
        scene.arc((cx - off, cy), r, PI + tilt, half, width, color);
        if (i == 2 || i == 3) && spread > 0.6 {
            let (at, size) = if i == 2 { (-0.63, 0.3) } else { (0.45, 0.38) };
            let (sin, cos) = (at * half).sin_cos();
            for way in [-1.0f32, 1.0] {
                let dot = gap * size * spread;
                let c = (cx + way * (off + r * cos), cy + r * sin);
                scene.fill(Rect::new(c.0 - dot, c.1 - dot, dot * 2.0, dot * 2.0), dot, look.ink.with_alpha(w.alpha));
            }
        }
    }
    // two feelers that swing as the cover's pushed about
    let spread = w.spread.clamp(0.0, 1.1);
    if spread > 0.05 {
        let len = r0 * 0.62 * spread;
        let sway = m.lean.x * 0.12 + ((now * 1.1).sin() * 0.05 + push(m, now, 0.0) * 0.12) * w.live;
        for way in [-1.0f32, 1.0] {
            let from = (cx + way * r0 * 0.14, cy - r0 * 0.97);
            let to = (cx + way * r0 * (0.6 + sway * way * 0.5), cy - r0 - len);
            let bow = (cx + way * r0 * 0.24 + sway * 20.0, cy - r0 - len * 0.62);
            if let Some((c, r, mid, half)) = arc_through(from, bow, to) {
                scene.arc(c, r, mid, half, gap * 0.3, look.figure.with_alpha(w.alpha));
            }
        }
    }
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
    let live = if animations_enabled(&shell.settings) { ((m.wings.x - RESTING) / (1.0 - RESTING)).clamp(0.0, 1.0) } else { 0.0 };
    let wave = (2.4 + push(m, now, 0.0) * 5.0) * live;
    let (pull, knob) = (m.pull.x, m.knob.x);
    div().id(seek).h(tall).w_full().child(
        paint(move |p, r| {
            let look = colours(p.scene);
            let line = PluckedString { x0: r.x, at: r.x + r.w * progress, y: r.y + r.h * 0.5, wave, phase: (now * 9.0).rem_euclid(TAU), ripple: 0.16, pull, spread: 46.0 };
            p.scene.string(&line, line.at, r.right(), 4.0, look.ink.with_alpha(0.28));
            if r.w * progress > 1.0 {
                p.scene.string(&line, r.x, line.at, 5.0, look.figure);
            }
            let dot = 8.0 + knob * 6.0;
            p.scene.fill(Rect::new(line.at - dot, line.y + pull - dot, dot * 2.0, dot * 2.0), dot, look.ink);
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
    )
}

// on a computer the moth has the left side of the window over the song's name and buttons, and the mouse can throw its cover too
pub(super) fn column(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, cw: f32, h: f32) {
    let (center, across) = perch(cw, h);
    let hold = Rect::new(center.0 - across * 0.5, center.1 - across * 0.5, across, across);
    ui.render(scene, text, div().id(id("moth-cover")).w_full().h_full(), hold);
    draw(shell, ui, scene, Perch { center, across, wings: 1.0, reach: h - INFO_H - center.1 - 6.0, loose: 1.0 });
}

// the name, the string and the buttons under the moth on a computer
const INFO_H: f32 = 200.0;

pub(super) fn perch(cw: f32, h: f32) -> ((f32, f32), f32) {
    let room = h - INFO_H;
    ((cw * 0.5, room * 0.55), (cw * 0.42).min(room * 0.46))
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
        assert_eq!(push(&m, 1.01, RING_LAG), 0.0);
        assert!(push(&m, 1.05, 0.0) > 0.5);
        assert!(push(&m, 2.0, 0.0) < 0.01);
    }
}
