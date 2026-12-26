// the playing song's cover fading in over the last one once it lands, so a skip never flashes an empty square

use crate::gfx::{ImageId, Rect, Scene};
use crate::ui::{Curve, Id, Ui};

// how long a new cover takes to fade in over the one before it
const FADE_SECS: f32 = 0.5;

// the old cover stays up this long while the new one is on its way, then fades out to the empty square
const HOLD_SECS: f32 = 1.2;

#[derive(Default)]
struct Swap {
    // the cover on top, whether it had a picture last frame, and the one fading out under it
    shown: String,
    ready: bool,
    under: String,
    since: f32,
    // the cover being waited on and since when
    waiting: String,
    asked: f32,
    // the frame this spot was last drawn on
    drawn: u64,
}

// the old cover is drawn first and the new one over it, each with how strongly it shows
#[derive(Clone, Copy, Default)]
pub(super) struct Faded {
    pub under: Option<(ImageId, f32)>,
    pub over: Option<(ImageId, f32)>,
}

impl Faded {
    // how much the empty square behind still shows, 1 with no picture and 0 once a cover fully covers it
    pub fn gap(&self) -> f32 {
        let cover = |c: Option<(ImageId, f32)>| c.map_or(0.0, |(_, a)| a);
        (1.0 - cover(self.under)) * (1.0 - cover(self.over))
    }

    pub fn draw(&self, scene: &mut Scene, rect: Rect, radius: f32, opacity: f32) {
        self.draw_uv(scene, rect, [0.0, 0.0, 1.0, 1.0], radius, opacity);
    }

    pub fn draw_uv(&self, scene: &mut Scene, rect: Rect, uv: [f32; 4], radius: f32, opacity: f32) {
        for (id, alpha) in [self.under, self.over].into_iter().flatten() {
            scene.image_uv(id, rect, uv, radius, opacity * alpha);
        }
    }
}

// the cover for url this frame, where pick asks the image cache for one size of it and me keeps this spot's fade apart from others
pub(super) fn cover(ui: &mut Ui, me: Id, url: &str, animate: bool, mut pick: impl FnMut(&str) -> Option<ImageId>) -> Faded {
    let (now, frame) = (ui.time(), ui.frame());
    let wanted = pick(url);
    let mut s = std::mem::take(ui.memory::<Swap>(me));
    // a spot that wasn't drawn last frame, like the full player opening again, shows what it has at once rather than fading from an old song
    if s.drawn.wrapping_add(1) != frame {
        s = Swap::default();
        if wanted.is_some() {
            (s.shown, s.ready, s.since) = (url.to_string(), true, now - FADE_SECS);
        }
    }
    s.drawn = frame;
    if url == s.shown {
        // a cover that turns up late still fades in instead of popping
        if wanted.is_some() && !s.ready {
            s.since = now;
        }
        s.ready = wanted.is_some();
        s.waiting.clear();
    } else {
        if s.waiting != url {
            s.waiting = url.to_string();
            s.asked = now;
        }
        if wanted.is_some() || url.is_empty() || !animate || now - s.asked >= HOLD_SECS {
            let old = std::mem::replace(&mut s.shown, url.to_string());
            s.under = if s.ready { old } else { String::new() };
            s.ready = wanted.is_some();
            s.since = now;
        }
    }
    let t = if animate { Curve::FastOutSlowIn.at(((now - s.since) / FADE_SECS).clamp(0.0, 1.0)) } else { 1.0 };
    if t >= 1.0 {
        s.under.clear();
    }
    let over = match (s.ready, s.shown == url) {
        (true, true) => wanted,
        (true, false) => pick(&s.shown),
        _ => None,
    };
    let under = if s.under.is_empty() { None } else { pick(&s.under) };
    // over an old cover the new one only needs to fade in, with nothing coming the old one fades out itself
    let faded = Faded { under: under.map(|id| (id, if over.is_some() { 1.0 } else { 1.0 - t })), over: over.map(|id| (id, t)) };
    if t < 1.0 || (s.shown != url && animate) {
        ui.keep_moving();
    }
    *ui.memory::<Swap>(me) = s;
    faded
}
