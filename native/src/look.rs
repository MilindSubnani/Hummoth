// the colours the whole app wears while a song plays, picked from its cover and always far enough apart to read

use crate::gfx::Color;
use crate::theme::{ACCENT, ACCENT_INK};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    // the page, the cards on it, the moth, its second colour, words, and words on the moth's colour
    pub ground: Color,
    pub deep: Color,
    pub figure: Color,
    pub second: Color,
    pub ink: Color,
    pub on: Color,
    // on a computer the cards are the pages, so the darker colour goes around them instead
    pub desk: bool,
}

// what it wears with nothing playing, or a cover that has no colour in it
pub const HOUSE: Look = Look {
    ground: Color::hex(0x4a1238),
    deep: Color::hex(0x2e0823),
    figure: Color::hex(0xff7a59),
    second: Color::hex(0xffc2a1),
    ink: Color::hex(0xfff0e6),
    on: Color::hex(0x2e0823),
    desk: false,
};

// the plain black and white the app wears when song colours are off, or a theme brings its own
pub const PLAIN: Look = Look {
    ground: Color::BLACK,
    deep: Color::hex(0x141416),
    figure: Color::WHITE,
    second: Color::hex(0xb4b4bc),
    ink: Color::WHITE,
    on: Color::BLACK,
    desk: false,
};

const HUES: usize = 36;
// a cover with less colour than this is black and white
const GREY: f32 = 0.022;
// a cover this light gets a light page, and yellow gets one sooner since a dark yellow is only mud
const LIGHT: f32 = 0.70;
const LIGHT_YELLOW: f32 = 0.52;

impl Look {
    pub fn from_cover(width: u32, height: u32, rgba: &[u8]) -> Look {
        let step = (width.max(height) / 96).max(1) as usize;
        let mut hues = [0f32; HUES];
        let (mut light, mut colour, mut n) = (0f32, 0f32, 0f32);
        for y in (0..height as usize).step_by(step) {
            for x in (0..width as usize).step_by(step) {
                let i = (y * width as usize + x) * 4;
                let Some(p) = rgba.get(i..i + 3) else { continue };
                let (l, c, h) = to_lch(Color::rgba(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, 1.0));
                hues[(h / 360.0 * HUES as f32) as usize % HUES] += c;
                light += l;
                colour += c;
                n += 1.0;
            }
        }
        if n == 0.0 || colour / n < GREY {
            return HOUSE;
        }
        // each hue counts its neighbours too, so one colour split over two slots still wins
        let near = |i: usize| hues[i] + 0.6 * (hues[(i + 1) % HUES] + hues[(i + HUES - 1) % HUES]);
        let best = |from: &mut dyn Iterator<Item = usize>| from.max_by(|&a, &b| near(a).total_cmp(&near(b)));
        let main = best(&mut (0..HUES)).unwrap_or(0);
        let apart = |i: usize| (i + HUES - main) % HUES;
        let other = best(&mut (0..HUES).filter(|&i| (5..=HUES - 5).contains(&apart(i)))).filter(|&i| near(i) > near(main) * 0.14);
        let degrees = |i: usize| (i as f32 + 0.5) * 360.0 / HUES as f32;
        let hue = degrees(main);
        let figure = other.map_or(hue + 45.0, degrees);
        let limit = if (75.0..125.0).contains(&hue) { LIGHT_YELLOW } else { LIGHT };
        Self::of(hue, figure, (colour / n * 1.4).clamp(0.05, 0.11), light / n > limit)
    }

    fn of(hue: f32, figure: f32, colour: f32, light: bool) -> Look {
        if light {
            Look {
                ground: lch(0.85, colour * 1.4, hue),
                deep: lch(0.785, colour * 1.4, hue),
                figure: lch(0.42, 0.16, figure),
                second: lch(0.95, 0.06, figure + 30.0),
                ink: lch(0.22, 0.05, hue),
                on: lch(0.96, 0.03, hue),
                desk: false,
            }
        } else {
            Look {
                ground: lch(0.32, colour, hue),
                deep: lch(0.23, colour * 0.8, hue),
                figure: lch(0.79, 0.15, figure),
                second: lch(0.88, 0.08, figure + 30.0),
                ink: lch(0.96, 0.02, hue),
                on: lch(0.23, colour * 0.8, hue),
                desk: false,
            }
        }
    }

    pub fn lerp(self, to: Look, t: f32) -> Look {
        Look {
            ground: self.ground.lerp(to.ground, t),
            deep: self.deep.lerp(to.deep, t),
            figure: self.figure.lerp(to.figure, t),
            second: self.second.lerp(to.second, t),
            // words change over at once and early, as the new page reaches them first, and fading them from light to dark would lose them in the page
            ink: if t < 0.25 { self.ink } else { to.ink },
            on: if t < 0.25 { self.on } else { to.on },
            desk: to.desk,
        }
    }

    // every screen is written in black, greys and white, and this turns those into the song's colours, leaving real colours as they are
    pub fn paint(&self, c: Color) -> Color {
        let (hi, lo) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let own = [self.ground, self.deep, self.figure, self.second, self.ink, self.on];
        if hi - lo > 0.09 || c.a <= 0.0 || own.iter().any(|k| (k.r, k.g, k.b) == (c.r, c.g, c.b)) {
            return c;
        }
        // the main buttons wear the song's bright colour
        let is = |k: Color| (k.r, k.g, k.b) == (c.r, c.g, c.b);
        if is(ACCENT) {
            return self.figure.with_alpha(c.a);
        }
        if is(ACCENT_INK) {
            return self.on.with_alpha(c.a);
        }
        let v = (c.r + c.g + c.b) / 3.0;
        let (page, card) = if self.desk { (self.deep, self.ground) } else { (self.ground, self.deep) };
        const CARD: f32 = 0.064;
        let mut out = if v < CARD {
            // shade over a picture has to darken it, only solid black is the page itself
            let page = if c.a < 0.98 { self.deep } else { page };
            page.lerp(card, v / CARD)
        } else {
            card.lerp(self.ink, ((v - CARD) / (1.0 - CARD)))
        };
        // frosted panels had what was behind them blurred, and nothing blurs now, so they're solid
        out.a = if (0.045..0.09).contains(&v) && c.a >= 0.6 { 1.0 } else { c.a };
        out
    }
}

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn gamma(v: f32) -> f32 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

// oklch, where the same lightness looks as light in every hue
fn to_lch(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171884 * g + 0.6299787 * b).cbrt();
    let a = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
    let b = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;
    (0.21045426 * l + 0.7936178 * m - 0.004072047 * s, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
}

// back to the screen's colours, giving up colour until it's one a screen can show
fn lch(l: f32, mut c: f32, h: f32) -> Color {
    let (sin, cos) = h.to_radians().sin_cos();
    loop {
        let (a, b) = (c * cos, c * sin);
        let x = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
        let y = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
        let z = (l - 0.08948418 * a - 1.2914856 * b).powi(3);
        let rgb = [4.0767417 * x - 3.3077116 * y + 0.23096994 * z, -1.268438 * x + 2.6097574 * y - 0.34131938 * z, -0.0041960863 * x - 0.7034186 * y + 1.7076147 * z];
        if c < 0.004 || rgb.iter().all(|v| (-0.001..=1.001).contains(v)) {
            let [r, g, b] = rgb.map(|v| gamma(v.clamp(0.0, 1.0)));
            return Color::rgba(r, g, b, 1.0);
        }
        c *= 0.94;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let lum = |c: Color| 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
        let (a, b) = (lum(a) + 0.05, lum(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_hue_stays_readable() {
        for h in (0..360).step_by(10) {
            for f in (0..360).step_by(30) {
                for (colour, light) in [(0.05, false), (0.13, false), (0.05, true), (0.13, true)] {
                    let k = Look::of(h as f32, f as f32, colour, light);
                    for (a, b, least) in [(k.ink, k.ground, 7.0), (k.ink, k.deep, 7.0), (k.figure, k.ground, 3.0), (k.on, k.figure, 4.5)] {
                        assert!(contrast(a, b) >= least, "hue {h} figure {f} light {light}: {:.2} under {least}", contrast(a, b));
                    }
                    // the quiet words are white at 68 percent
                    let quiet = k.ground.lerp(k.paint(Color::WHITE.with_alpha(0.68)).with_alpha(1.0), 0.68);
                    assert!(contrast(quiet, k.ground) >= 4.5, "quiet words at hue {h} light {light}: {:.2}", contrast(quiet, k.ground));
                }
            }
        }
    }

    #[test]
    fn a_cover_gives_its_own_colour_and_a_grey_one_gives_the_house_look() {
        let solid = |r: u8, g: u8, b: u8| [r, g, b, 255].repeat(400);
        let blue = Look::from_cover(20, 20, &solid(30, 50, 200)).ground;
        assert!(blue.b > blue.r * 1.4 && blue.b > blue.g * 1.4, "{blue:?}");
        assert_eq!(Look::from_cover(20, 20, &solid(120, 120, 120)), HOUSE);
        assert_eq!(Look::from_cover(0, 0, &[]), HOUSE);
        let yellow = Look::from_cover(20, 20, &solid(250, 210, 40));
        assert!(yellow.ink.r < 0.3 && yellow.ground.r > 0.7, "{yellow:?}");
    }

    #[test]
    fn greys_turn_into_the_song_and_real_colours_stay() {
        let red = Color::hex(0xff4040);
        assert_eq!(HOUSE.paint(red), red);
        assert_eq!(HOUSE.paint(Color::BLACK), HOUSE.ground);
        assert_eq!(HOUSE.paint(Color::WHITE.with_alpha(0.5)).a, 0.5);
        assert_eq!(HOUSE.paint(Color::hex(0x101012).with_alpha(0.8)).a, 1.0);
    }
}
