// the phone's TransitionPicture, two songs as rounded bars in a bow tie with the old one narrowing into the crossing while the next opens out of it

use crate::gfx::Rect;
use crate::ui::{paint, sub, Curve, El, Id, Painter, Ui};

// overlap is how much of the width the blend takes (0 for gapless), and active lets a soft light drift along the songs
pub(super) fn picture<'a>(ui: &mut Ui, me: Id, overlap: f32, active: bool) -> El<'a> {
    let span = ui.anim(sub(me, 1), overlap.clamp(0.02, 0.9), 0.55, Curve::Ios);
    let on = ui.anim(sub(me, 2), if active { 1.0 } else { 0.0 }, 0.5, Curve::Ease);
    let time = ui.time();
    // the drifting light needs frames only while it shows
    if on > 0.01 {
        ui.keep_moving();
    }
    paint(move |p: &mut Painter<'_>, r: Rect| draw(p, r, span, on, time))
}

fn draw(p: &mut Painter<'_>, r: Rect, span: f32, on: f32, time: f32) {
    let left = r.x + (r.w * 0.06).clamp(10.0, 22.0);
    let right = r.right() - (left - r.x);
    let wide = right - left;
    let cy = r.y + r.h * 0.5;
    let half = r.h * 0.3;
    let fade_start = left + wide * (1.0 - span) * 0.5;
    let fade = (wide * span).max(1.0);
    let mid = left + wide * 0.5;
    // 1 while only the old song plays, -1 once only the new one does, eased so the lines leave and land flat
    let opening = |x: f32| {
        let t = ((x - fade_start) / fade).clamp(0.0, 1.0);
        1.0 - 2.0 * (t * t * t * (t * (t * 6.0 - 15.0) + 10.0))
    };
    let sweep = left + (((time * 0.16) % 1.0) * 1.3 - 0.15) * wide;
    let sweep_w = wide * 0.08;

    let look = super::moth::colours(p.scene);
    let step = 4.5;
    let bar_w = 1.8;
    let count = ((wide - step) / step) as i32;
    let start = left + (wide - count as f32 * step) * 0.5;
    for i in 0..=count {
        let x = start + i as f32 * step;
        let u = (x - left) / wide;
        let open = opening(x).abs();
        let loud = bar_level(i, if x < mid { 0.0 } else { 2.9 });
        let near = if on > 0.01 { (-((x - sweep) / sweep_w).powi(2)).exp() * on } else { 0.0 };
        // the ends fade out instead of stopping on a hard bar
        let edge = smooth((u / 0.08).clamp(0.0, 1.0)) * smooth(((1.0 - u) / 0.08).clamp(0.0, 1.0));
        let reach = (half * open * loud * (1.0 + 0.14 * near)).max(0.8);
        let alpha = ((0.22 + 0.5 * open) * edge + 0.35 * near).min(1.0);
        p.scene.fill(Rect::new(x - bar_w * 0.5, cy - reach, bar_w, reach * 2.0), bar_w * 0.5, if x < mid { look.figure } else { look.second }.with_alpha(alpha));
    }

    // the volume as two smooth lines crossing in the middle
    for (sign, ink) in [(1.0f32, look.figure), (-1.0, look.second)] {
        let line: Vec<(f32, f32)> = (0..=60).map(|k| left + wide * k as f32 / 60.0).map(|x| (x, cy - sign * half * opening(x))).collect();
        p.scene.path(&line, 1.6, ink.with_alpha(0.7 + 0.3 * on));
    }
}

// a made-up but steady song shape, a slow swell, a gentler ripple and a little grain so no two bars match
fn bar_level(index: i32, seed: f32) -> f32 {
    let i = index as f32;
    let swell = 0.5 + 0.5 * (i * 0.31 + seed).sin();
    let ripple = 0.5 + 0.5 * (i * 0.83 + seed * 1.7).sin();
    0.38 + 0.36 * swell + 0.16 * ripple + 0.1 * grain(index + (seed * 100.0) as i32)
}

fn grain(index: i32) -> f32 {
    let mut h = index.wrapping_mul(374_761_393).wrapping_add(668_265_263) as u32;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}
