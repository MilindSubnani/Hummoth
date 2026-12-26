// the transport buttons' motion from the phone's TransportIcons.kt, play and pause squash, swap while tiny and spring back, and a skip runs one cycle per press on a single spring so quick presses run together

use crate::gfx::Color;
use crate::ui::{icon, sub, El, Id, Spring, Ui};

// how small play and pause get before they swap and spring back
const SQUASH_LOW: f32 = 0.5;
const SQUASH_SECS: f32 = 0.11;
const PLAY_STIFFNESS: f32 = 420.0;
const PLAY_DAMPING: f32 = 0.34;
const SKIP_STIFFNESS: f32 = 320.0;
const SKIP_DAMPING: f32 = 0.6;

// how far a skip runs off to its side before it's back
const SKIP_RUN: f32 = 7.0;

struct PlayGlyph {
    shows_pause: Option<bool>,
    target: bool,
    // where the squash started from and when, while it's squashing
    squash: Option<(f32, f32)>,
    spring: Spring,
}

impl Default for PlayGlyph {
    fn default() -> Self {
        Self { shows_pause: None, target: false, squash: None, spring: Spring::at(1.0) }
    }
}

#[derive(Default)]
struct SkipGlyph {
    target: f32,
    spring: Spring,
}

// the tween's curve is fast out and linear in, so a slow start then straight in
fn squash_curve(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (1.2 - 0.2 * x)
}

// the play or pause glyph, size wide by tall, squashing and springing whenever playing flips
pub fn play_glyph<'a>(ui: &mut Ui, me: Id, playing: bool, size: f32, color: Color) -> El<'a> {
    let (now, dt) = (ui.time(), ui.dt());
    let g: &mut PlayGlyph = ui.memory(sub(me, 7));
    if g.shows_pause.is_none() {
        g.shows_pause = Some(playing);
        g.target = playing;
    }
    if playing != g.target {
        g.target = playing;
        g.squash = Some((g.spring.x, now));
    }
    let mut moving = false;
    if let Some((from, started)) = g.squash {
        let t = (now - started) / SQUASH_SECS;
        g.spring.x = from + (SQUASH_LOW - from) * squash_curve(t);
        moving = true;
        // the swap happens while it's at its smallest, where the change can't be seen
        if t >= 1.0 {
            g.squash = None;
            g.shows_pause = Some(g.target);
            g.spring = Spring::at(SQUASH_LOW);
        }
    } else if !g.spring.settled(1.0) {
        g.spring.step(1.0, PLAY_STIFFNESS, PLAY_DAMPING, dt);
        moving = true;
    }
    let (scale, pause) = (g.spring.x, g.shows_pause == Some(true));
    if moving {
        ui.keep_moving();
    }
    icon(if pause { "pause" } else { "play" }, size, color).scale(scale)
}

// the skip glyph, running off to its side and in again from the other with every press
pub fn skip_glyph<'a>(ui: &mut Ui, me: Id, backwards: bool, pressed: bool, size: f32, color: Color) -> El<'a> {
    let dt = ui.dt();
    let g: &mut SkipGlyph = ui.memory(sub(me, 8));
    if pressed {
        g.target += 1.0;
    }
    let moving = !g.spring.settled(g.target);
    if moving {
        g.spring.step(g.target, SKIP_STIFFNESS, SKIP_DAMPING, dt);
    }
    // how far into the newest step it is, and when far behind it just plays the steps it's catching up on
    let behind = g.spring.x - (g.target - 1.0);
    let phase = if behind >= 0.0 { behind.min(1.0) } else { g.spring.x - g.spring.x.floor() };
    if moving {
        ui.keep_moving();
    }
    // the first half goes out and the second comes in from behind, faded where they meet
    let along = if phase < 0.5 { phase * 2.0 } else { phase * 2.0 - 2.0 };
    let way = if backwards { -1.0 } else { 1.0 };
    icon(if backwards { "prev" } else { "next" }, size, color).offset(along * SKIP_RUN * way, 0.0).opacity(1.0 - along.abs() * 0.9)
}
