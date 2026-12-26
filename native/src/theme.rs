// the app's colours and measurements in one place, so every screen uses the same numbers

// the whole palette is here even where nothing native uses a colour yet
#![allow(dead_code)]

use crate::gfx::{Color, TextStyle, Weight};

pub const BG: Color = Color::BLACK;
pub const PANEL: Color = Color::hex(0x101012);
pub const SURFACE: Color = Color::hex(0x18181b);
pub const SURFACE_HOVER: Color = Color::hex(0x222226);
pub const PILL_ACTIVE: Color = Color::hex(0x2e2e32);
pub const SWITCH_ON: Color = PILL_ACTIVE;
pub const BORDER_SUBTLE: Color = Color::WHITE.with_alpha(0.06);
pub const BORDER_GLASS: Color = Color::WHITE.with_alpha(0.08);
pub const TEXT: Color = Color::WHITE;
pub const TEXT_SECONDARY: Color = Color::WHITE.with_alpha(0.76);
pub const TEXT_TERTIARY: Color = Color::WHITE.with_alpha(0.62);
pub const ACCENT: Color = Color::hex(0xe4e4e7);
pub const ACCENT_INK: Color = Color::hex(0x09090b);

// restrained frosted glassmorphism: 18px blur with 1.2 saturation
pub const GLASS_BLUR: f32 = 18.0;
pub const GLASS_SATURATION: f32 = 1.2;
pub const GLASS_TINT: Color = Color::rgba(16.0 / 255.0, 16.0 / 255.0, 18.0 / 255.0, 0.80);

// how round covers are, as a share of how they were drawn, which the cover rounding setting moves
static COVER_ROUNDING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

// 14 is the setting's middle, where every cover keeps the corners it was designed with
pub fn set_cover_rounding(setting: f32) {
    COVER_ROUNDING.store((setting / 14.0).clamp(0.0, 2.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn cover_corner(designed: f32) -> f32 {
    designed * f32::from_bits(COVER_ROUNDING.load(std::sync::atomic::Ordering::Relaxed))
}

// how far a computer's pages keep their words from their sides
pub const PAGE_PAD_X: f32 = 36.0;

// the quick hover and colour fades
pub const HOVER: f32 = 0.16;

// the thin line rows, fields and pages are drawn with in place of boxes
pub const LINE: Color = Color::WHITE.with_alpha(0.16);
// a round button's or a quiet button's fill
pub const LIFT: Color = Color::WHITE.with_alpha(0.09);

// figtree is drawn smaller than the sizes the screens were written for, and nothing is ever smaller than 14
fn legible(size: f32) -> f32 {
    (size * 1.06).max(14.0)
}

pub fn font(size: f32, color: Color) -> TextStyle {
    TextStyle::new(legible(size), Weight::Body, color).tracking(0.0).line_height(1.35)
}

pub fn bold(size: f32, color: Color) -> TextStyle {
    if size >= DISPLAY_FROM {
        // the headline font is wide, so it's set smaller to fill the same line
        return title(size * 0.84, color);
    }
    TextStyle::new(legible(size), Weight::Strong, color).tracking(0.0).line_height(1.35)
}

// page titles, song names and big numbers, wide and thin
pub fn title(size: f32, color: Color) -> TextStyle {
    TextStyle::new(size, if size >= 21.0 { Weight::Light } else { Weight::Heading }, color).tracking(-0.035).line_height(1.16)
}

// headlines and song names from this size up are set in the headline font
const DISPLAY_FROM: f32 = 20.0;
