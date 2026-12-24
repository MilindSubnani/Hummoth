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
pub const TEXT_SECONDARY: Color = Color::WHITE.with_alpha(0.68);
pub const TEXT_TERTIARY: Color = Color::WHITE.with_alpha(0.42);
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

// 3-pane bento shell measurements
pub const OUTER_GAP: f32 = 8.0;
pub const PANEL_RADIUS: f32 = 12.0;
pub const RAIL_W_COMPACT: f32 = 60.0;
pub const RAIL_W_EXPANDED: f32 = 216.0;
pub const BOTTOM_BAR_H: f32 = 68.0;
pub const RIGHT_PANE_W: f32 = 328.0;
pub const PAGE_PAD_X: f32 = 24.0;
pub const PAGE_PAD_TOP: f32 = 20.0;
pub const GUTTER: f32 = PAGE_PAD_X;

pub const RAIL_X: f32 = 10.0;
pub const RAIL_W: f32 = 52.0;
pub const CONTENT_X: f32 = 88.0;
pub const CONTENT_X_RAIL_HIDDEN: f32 = 52.0;

// the quick hover and colour fades
pub const HOVER: f32 = 0.16;

// size-aware tracking keeps small Vietnamese diacritics legible while keeping display titles tight
fn default_tracking(size: f32) -> f32 {
    if size <= 14.0 {
        0.0
    } else if size < 22.0 {
        -0.015
    } else {
        -0.035
    }
}

// body text is inter semibold, scaled with size-aware tracking
pub fn font(size: f32, color: Color) -> TextStyle {
    TextStyle::new(size, Weight::SemiBold, color).tracking(default_tracking(size))
}

pub fn bold(size: f32, color: Color) -> TextStyle {
    if size >= DISPLAY_FROM {
        // the headline font is wide, so it's set smaller to fill the same line
        return TextStyle::new(size * 0.8, Weight::Display, color).tracking(-0.03);
    }
    TextStyle::new(size, Weight::Bold, color).tracking(default_tracking(size))
}

// headlines and song names from this size up are set in the headline font
const DISPLAY_FROM: f32 = 20.0;
