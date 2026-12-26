// the colours the whole app wears while a song plays, picked from its cover and always far enough apart to read

use crate::gfx::Color;
use crate::theme::{ACCENT, ACCENT_INK};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    // the dark of the room, the light the song throws into it, its bright colour and the one beside it, words, and words on the bright colour
    pub deep: Color,
    pub ground: Color,
    pub figure: Color,
    pub second: Color,
    pub ink: Color,
    pub on: Color,
}

// what it wears with nothing playing, or a cover that has no colour in it
pub const HOUSE: Look = Look {
    deep: Color::hex(0x26091a),
    ground: Color::hex(0x5a1536),
    figure: Color::hex(0xff8a63),
    second: Color::hex(0xffd0b0),
    ink: Color::hex(0xfff3ea),
    on: Color::hex(0x26091a),
};

// the plain black and white the app wears when song colours are off, or a theme brings its own
pub const PLAIN: Look = Look {
    deep: Color::BLACK,
    ground: Color::hex(0x1c1c20),
    figure: Color::WHITE,
    second: Color::hex(0xb4b4bc),
    ink: Color::WHITE,
    on: Color::BLACK,
};

const HUES: usize = 36;
// a cover with less colour than this is black and white
const GREY: f32 = 0.022;

impl Look {
    pub fn from_cover(width: u32, height: u32, rgba: &[u8]) -> Look {
        let step = (width.max(height) / 96).max(1) as usize;
        let mut hues = [0f32; HUES];
        let (mut colour, mut n) = (0f32, 0f32);
        for y in (0..height as usize).step_by(step) {
            for x in (0..width as usize).step_by(step) {
                let i = (y * width as usize + x) * 4;
                let Some(p) = rgba.get(i..i + 3) else { continue };
                let (_, c, h) = to_lch(Color::rgba(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, 1.0));
                hues[(h / 360.0 * HUES as f32) as usize % HUES] += c;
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
        Self::of(hue, figure, (colour / n * 1.5).clamp(0.06, 0.13))
    }

    fn of(hue: f32, figure: f32, colour: f32) -> Look {
        // a dark yellow is only mud, so a yellow song sits in a burnt orange room and a lime one in a green one
        let room = match hue {
            h if (62.0..98.0).contains(&h) => 48.0,
            h if (98.0..128.0).contains(&h) => 140.0,
            h => h,
        };
        let deep = lch(0.2, colour * 0.5, room);
        Look { deep, ground: lch(0.38, colour, room), figure: lch(0.8, 0.14, figure), second: lch(0.89, 0.075, figure + 30.0), ink: lch(0.965, 0.015, room), on: deep }
    }

    pub fn lerp(self, to: Look, t: f32) -> Look {
        Look {
            deep: self.deep.lerp(to.deep, t),
            ground: self.ground.lerp(to.ground, t),
            figure: self.figure.lerp(to.figure, t),
            second: self.second.lerp(to.second, t),
            ink: self.ink.lerp(to.ink, t),
            on: self.on.lerp(to.on, t),
        }
    }

    // one more bright colour, on the other side of the figure from the second
    pub fn third(&self) -> Color {
        let (_, c, h) = to_lch(self.figure);
        if c < GREY { self.second.lerp(self.ground, 0.4) } else { lch(0.72, 0.17, h - 38.0) }
    }

    // sheets and cards, a step up from the dark towards the light
    pub fn panel(&self) -> Color {
        self.deep.lerp(self.ground, 0.55)
    }

    // every screen is written in black, greys and white, and this turns those into the song's colours, leaving real colours as they are
    pub fn paint(&self, c: Color) -> Color {
        let (hi, lo) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let is = |k: Color| (k.r, k.g, k.b) == (c.r, c.g, c.b);
        if hi - lo > 0.09 || c.a <= 0.0 || [self.deep, self.ground, self.figure, self.second, self.ink, self.on].into_iter().any(is) {
            return c;
        }
        // the main buttons wear the song's bright colour
        if is(ACCENT) {
            return self.figure.with_alpha(c.a);
        }
        if is(ACCENT_INK) {
            return self.on.with_alpha(c.a);
        }
        let v = (c.r + c.g + c.b) / 3.0;
        const CARD: f32 = 0.064;
        let mut out = if v < CARD { self.deep.lerp(self.panel(), v / CARD) } else { self.panel().lerp(self.ink, (v - CARD) / (1.0 - CARD)) };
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
        for h in (0..360).step_by(5) {
            for f in (0..360).step_by(30) {
                for colour in [0.06, 0.13] {
                    let k = Look::of(h as f32, f as f32, colour);
                    for (a, b, least) in [(k.ink, k.ground, 6.5), (k.ink, k.deep, 12.0), (k.figure, k.ground, 3.0), (k.figure, k.deep, 7.0), (k.on, k.figure, 7.0)] {
                        assert!(contrast(a, b) >= least, "hue {h} figure {f}: {:.2} under {least}", contrast(a, b));
                    }
                    let quiet = k.ground.lerp(k.paint(crate::theme::TEXT_SECONDARY).with_alpha(1.0), crate::theme::TEXT_SECONDARY.a);
                    assert!(contrast(quiet, k.ground) >= 4.5, "quiet words at hue {h}: {:.2}", contrast(quiet, k.ground));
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
        let yellow = Look::from_cover(20, 20, &solid(250, 210, 40)).ground;
        assert!(yellow.r > yellow.g * 1.5 && yellow.g > yellow.b, "burnt orange, not mud: {yellow:?}");
    }

    #[test]
    fn greys_turn_into_the_song_and_real_colours_stay() {
        let red = Color::hex(0xff4040);
        assert_eq!(HOUSE.paint(red), red);
        assert_eq!(HOUSE.paint(Color::BLACK), HOUSE.deep);
        assert_eq!(HOUSE.paint(Color::hex(0x101012)).with_alpha(1.0), HOUSE.paint(Color::hex(0x101012)));
        assert_eq!(HOUSE.paint(Color::WHITE.with_alpha(0.5)).a, 0.5);
        assert_eq!(HOUSE.paint(Color::hex(0x101012).with_alpha(0.8)).a, 1.0);
    }
}
