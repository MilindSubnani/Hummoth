// the hummoth on the welcome screen, a moth whose wings are equalizer bars that move like a song is playing

use crate::gfx::{Color, Fill, Rect, Scene};
use std::f32::consts::TAU;

// the same moth as assets/icons/hummoth.svg, drawn in a 100 by 100 box
const BODY: (f32, f32) = (36.0, 78.0);
const BODY_W: f32 = 8.6;
const BARS: [(f32, f32); 4] = [(33.0, 66.0), (24.0, 79.0), (30.0, 72.0), (40.0, 60.0)];
const BAR_W: f32 = 6.6;
const FIRST_BAR: f32 = 12.4;
const BAR_STEP: f32 = 10.2;

fn glow() -> (Color, Color) {
    (Color::hex(0xffe3a6), Color::hex(0xff9f4a))
}

// how tall a wing bar stands against its resting height, always between 0.62 and 1.0
fn bar_level(bar: usize, t: f32) -> f32 {
    let phase = bar as f32 * 0.9;
    0.81 + 0.12 * (TAU * t / 1.9 + phase).sin() + 0.07 * (TAU * t / 0.83 + phase * 1.7).sin()
}

pub(crate) fn draw(scene: &mut Scene, bounds: Rect, t: f32, animated: bool, opacity: f32) {
    if opacity <= 0.001 {
        return;
    }
    let k = bounds.w.min(bounds.h) / 100.0;
    let bob = if animated { (TAU * t / 5.0).sin() * 1.6 } else { 0.0 };
    let (ox, oy) = (bounds.x + (bounds.w - 100.0 * k) * 0.5, bounds.y + (bounds.h - 100.0 * k) * 0.5 + bob * k);
    let (start, end) = glow();
    let fill = Fill::Linear { from: (ox, oy + 12.0 * k), to: (ox, oy + 82.0 * k), start, end };
    // round capped like the svg, so each bar reaches half its width past both ends
    let mut bar = |cx: f32, top: f32, bottom: f32, w: f32| {
        let r = w * 0.5;
        scene.fill(Rect::new(ox + (cx - r) * k, oy + (top - r) * k, w * k, (bottom - top + w) * k), r * k, fill);
    };
    scene_antennae(&mut bar);
    bar(50.0, BODY.0, BODY.1, BODY_W);
    for (i, (top, bottom)) in BARS.into_iter().enumerate() {
        let level = if animated { bar_level(i, t) } else { 1.0 };
        let (mid, half) = ((top + bottom) * 0.5, (bottom - top) * 0.5 * level);
        let dx = FIRST_BAR + i as f32 * BAR_STEP;
        for cx in [50.0 - dx, 50.0 + dx] {
            bar(cx, mid - half, mid + half, BAR_W);
        }
    }
}

// two curves out of the head, close dots along the svg's bezier so they need no texture of their own
fn scene_antennae(bar: &mut impl FnMut(f32, f32, f32, f32)) {
    let points = [(48.0, 27.0), (46.0, 18.0), (39.0, 13.0), (31.0, 14.0)];
    for step in 0..=40 {
        let t = step as f32 / 40.0;
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let x: f32 = points.iter().zip(weights).map(|(p, w)| p.0 * w).sum();
        let y: f32 = points.iter().zip(weights).map(|(p, w)| p.1 * w).sum();
        bar(x, y, y, 4.6);
        bar(100.0 - x, y, y, 4.6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wings_never_flatten_or_overshoot_their_resting_shape() {
        for bar in 0..BARS.len() {
            for step in 0..2000 {
                let level = bar_level(bar, step as f32 * 0.01);
                assert!((0.61..=1.01).contains(&level), "bar {bar} at step {step} is {level}");
            }
        }
    }
}
