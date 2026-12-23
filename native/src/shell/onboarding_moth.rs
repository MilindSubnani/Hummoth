// the hummoth on the welcome screen, a moth whose wings are sound waves that ripple out like a song is playing

use crate::gfx::{Color, Fill, Rect, Scene};
use std::f32::consts::TAU;

// the same moth as assets/icons/hummoth.svg, drawn in a 100 by 100 box
const BODY: (f32, f32) = (36.0, 74.0);
const BODY_W: f32 = 8.8;
const RINGS: [f32; 3] = [13.0, 23.5, 34.0];
const RING_W: f32 = 6.4;
const RING_CENTER: (f32, f32) = (7.0, 52.0);
const ANTENNA: [(f32, f32); 4] = [(48.0, 27.0), (46.0, 18.0), (39.0, 13.0), (31.0, 14.0)];
const ANTENNA_W: f32 = 4.6;

// how far a wave stands from its resting place, each one a little behind the one inside it
fn ripple(ring: usize, t: f32) -> f32 {
    1.3 * (TAU * t / 2.2 - ring as f32 * 0.9).sin()
}

pub(crate) fn draw(scene: &mut Scene, bounds: Rect, t: f32, animated: bool, opacity: f32) {
    if opacity <= 0.001 {
        return;
    }
    let k = bounds.w.min(bounds.h) / 100.0;
    let bob = if animated { (TAU * t / 5.0).sin() * 1.6 } else { 0.0 };
    let (ox, oy) = (bounds.x + (bounds.w - 100.0 * k) * 0.5, bounds.y + (bounds.h - 100.0 * k) * 0.5 + bob * k);
    let fill = Fill::Linear { from: (ox, oy + 12.0 * k), to: (ox, oy + 82.0 * k), start: Color::hex(0xffe3a6), end: Color::hex(0xff9f4a) };
    scene.push_opacity(opacity);
    // curves are close round dots, so they need no texture of their own
    let mut dot = |x: f32, y: f32, w: f32, h: f32| scene.fill(Rect::new(ox + (x - w * 0.5) * k, oy + (y - h * 0.5) * k, w * k, h * k), w * 0.5 * k, fill);
    dot(50.0, (BODY.0 + BODY.1) * 0.5, BODY_W, BODY.1 - BODY.0 + BODY_W);
    for step in 0..=40 {
        let t = step as f32 / 40.0;
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let x: f32 = ANTENNA.iter().zip(weights).map(|(p, w)| p.0 * w).sum();
        let y: f32 = ANTENNA.iter().zip(weights).map(|(p, w)| p.1 * w).sum();
        dot(x, y, ANTENNA_W, ANTENNA_W);
        dot(100.0 - x, y, ANTENNA_W, ANTENNA_W);
    }
    for (i, rest) in RINGS.into_iter().enumerate() {
        let r = rest + if animated { ripple(i, t) } else { 0.0 };
        let reach = (58.0 - i as f32 * 3.0).to_radians();
        let steps = (rest * 3.0) as usize;
        for step in 0..=steps {
            let angle = -reach + 2.0 * reach * step as f32 / steps as f32;
            let (dx, y) = (RING_CENTER.0 + r * angle.cos(), RING_CENTER.1 + r * angle.sin());
            dot(50.0 - dx, y, RING_W, RING_W);
            dot(50.0 + dx, y, RING_W, RING_W);
        }
    }
    scene.pop_opacity();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_never_touch_each_other_or_the_body() {
        for step in 0..2000 {
            let t = step as f32 * 0.01;
            let at = |i: usize| RINGS[i] + ripple(i, t);
            assert!(at(1) - at(0) > RING_W + 1.0 && at(2) - at(1) > RING_W + 1.0, "at {t}");
            assert!(RING_CENTER.0 + at(0) - RING_W * 0.5 > BODY_W * 0.5 + 1.0, "at {t}");
        }
    }
}
