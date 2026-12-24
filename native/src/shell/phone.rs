// the iphone's frame, the page full screen with the mini player card and the tab pill floating over its foot like the android app

use super::phone_player::MINI_DISC;
use super::{moth, Metrics, Shell, Tab};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, font, GLASS_BLUR, GLASS_SATURATION, GLASS_TINT, SURFACE, TEXT, TEXT_SECONDARY};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{col, div, icon, id, id_at, image, row, text, Curve, El, Ui};
use crate::widgets::bounce;

// the tab pill and the mini player card above it, and the room around them
pub(super) const NAV_H: f32 = 60.0;
pub(super) const MINI_H: f32 = 58.0;
const GAP: f32 = 8.0;
const SIDE: f32 = 14.0;

// how far pages keep their words from the screen's edges
pub(super) const GUTTER: f32 = 20.0;

// home, search, library and local, then the mochy tab, which opens settings the way the phone's own mochy tab does
const TABS: [(&str, &str); 5] = [
    ("home", "homeFilled"),
    ("search", "searchFilled"),
    ("library", "libraryFilled"),
    ("folder", "folderFilled"),
    ("hummoth", "hummoth"),
];

// the parts of the screen the notch, the status bar and the home bar keep for themselves, in points
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

// where the floating mini player and tabs begin, so pages can scroll their last row clear of them
pub(super) fn foot_top(shell: &Shell, m: &Metrics) -> f32 {
    let nav = nav_rect(m);
    if shell.current.is_some() {
        nav.y - GAP - MINI_H
    } else {
        nav.y
    }
}

// the pill sits just above the home bar, and on a phone without one it keeps a small gap from the edge
fn nav_rect(m: &Metrics) -> Rect {
    let below = (m.safe_bottom - 8.0).max(12.0);
    Rect::new(SIDE, m.height - below - NAV_H, m.width - SIDE * 2.0, NAV_H)
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, m: &Metrics) {
    let nav = nav_rect(m);
    let shown = ui.flag(id("mini-shown"), shell.current.is_some(), 0.35);
    if shown > 0.001 {
        let rect = Rect::new(nav.x, nav.y - GAP - MINI_H, nav.w, MINI_H);
        let card = mini(shell, ui, scene.scale()).opacity(shown).offset(0.0, 14.0 * (1.0 - shown));
        ui.render(scene, text_system, card, rect);
        if let Some(r) = ui.rect(id("mini-body")) {
            shell.pill_rect = Some(r);
        }
    }
    let pill = tabs(shell, ui, nav.w);
    ui.render(scene, text_system, pill, nav);
}

pub(super) fn clicks(shell: &mut Shell, ui: &mut Ui) {
    for (i, tab) in [Tab::Home, Tab::Search, Tab::Library, Tab::Local].into_iter().enumerate() {
        if ui.clicked(id_at("phone-tab", i)) {
            go_to(shell, ui, tab);
        }
    }
    if ui.clicked(id_at("phone-tab", 4)) {
        if !shell.settings_ui.open {
            shell.open_settings(None, None);
        }
        shell.settings_ui.phone_page = false;
    }
    if ui.clicked(id_at("sp-place", 0)) {
        shell.show_dj();
    }
    if ui.clicked(id_at("sp-place", 1)) {
        shell.show_together();
    }
    // the other two are pages, so settings steps aside for them
    if ui.clicked(id_at("sp-place", 2)) {
        go_to(shell, ui, Tab::Stats);
        shell.show_stats();
    }
    if ui.clicked(id_at("sp-place", 3)) {
        go_to(shell, ui, Tab::Downloads);
        shell.show_downloads();
    }
    if ui.clicked(id("mini-body")) && shell.current.is_some() {
        shell.full_open = true;
    }
    if ui.clicked(id("mini-play")) {
        shell.toggle_play();
    }
    if ui.clicked(id("mini-next")) {
        shell.next();
    }
}

// a tab tap puts settings away, and tapping the tab already showing goes back to its top page like on ios
fn go_to(shell: &mut Shell, ui: &mut Ui, tab: Tab) {
    let again = shell.tab == tab && !shell.settings_ui.open;
    if shell.settings_ui.open {
        shell.settings_ui.close(&shell.backend);
        ui.blur();
    }
    shell.tab = tab;
    shell.close_route();
    shell.close_artist();
    if again && tab == Tab::Search {
        shell.search.category = None;
        shell.focus_search = true;
    }
    if again && tab == Tab::Local {
        shell.local.selected_album = None;
        shell.local.selected_artist = None;
        shell.local.menu_open = false;
    }
    if tab == Tab::Local {
        shell.backend.local_tracks();
    }
}

// the song playing with its cover, play and skip, and a thin line along the foot for how far in it is
fn mini<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32) -> El<'a> {
    let song = shell.current.clone();
    let (title, artist) = song.as_ref().map(|s| (s.title.clone(), s.artist_names())).unwrap_or_default();
    let cover = song.as_ref().and_then(|s| shell.covers(scale).get(&s.thumbnail, 40.0, 40.0));
    // the moth's player wears its cover round, and takes this one up with it as it opens
    let round = moth::on(shell);
    let (side, corner) = if round { (MINI_DISC, MINI_DISC * 0.5) } else { (40.0, crate::theme::cover_corner(10.0)) };
    let art = match cover {
        _ if round && ui.anim(id("full-player"), if shell.full_open { 1.0 } else { 0.0 }, 0.5, Curve::Ios) > 0.001 => div().size(side, side),
        Some(c) => image(c).size(side, side).radius(corner),
        None => row().size(side, side).radius(corner).center().no_shrink().bg(SURFACE).child(icon("music", 16.0, TEXT_SECONDARY)),
    };
    // while the song is still arriving the cover dims and breathes instead of showing a spinner
    let breath = ui.flag(id("mini-buffering"), shell.buffering(), 0.3);
    let pulse = 0.5 + 0.5 * (ui.time() * 4.0).sin();
    let art = div()
        .id(id("mini-art"))
        .size(side, side)
        .no_shrink()
        .radius(corner)
        .clip()
        .child(art)
        .child(div().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).bg(Color::BLACK.with_alpha(breath * (0.3 + 0.25 * pulse))));
    let look = shell.look.unwrap_or(crate::look::PLAIN);
    let duration = shell.duration();
    let progress = if duration > 0.0 { (shell.position() / duration) as f32 } else { 0.0 };

    let play_id = id("mini-play");
    let next_id = id("mini-next");
    let play_scale = bounce(ui, play_id, 1.0, 0.86);
    let next_scale = bounce(ui, next_id, 1.0, 0.86);
    let went_on = ui.clicked(next_id);
    let play = row().id(play_id).size(42.0, 42.0).center().no_shrink().scale(play_scale).child(play_glyph(ui, play_id, shell.playing(), (16.0, 18.0), Color::WHITE));
    let next = row().id(next_id).size(42.0, 42.0).center().no_shrink().scale(next_scale).child(skip_glyph(ui, next_id, false, went_on, (20.0, 14.0), Color::WHITE));

    let line = div()
        .absolute(None, Some(16.0), Some(0.0), Some(16.0))
        .h(2.0)
        .radius(1.0)
        .bg(Color::WHITE.with_alpha(0.12))
        .clip()
        .child(div().absolute(Some(0.0), None, Some(0.0), Some(0.0)).w_pct(progress.clamp(0.0, 1.0)).bg(look.figure));

    let me = id("mini-body");
    let press = bounce(ui, me, 1.0, 0.98);
    row()
        .id(me)
        .w_full()
        .h(MINI_H)
        .gap(11.0)
        .pad(9.0, 6.0, 9.0, 9.0)
        .radius(18.0)
        .align_center()
        .glass(GLASS_BLUR, GLASS_SATURATION)
        .bg(GLASS_TINT)
        .stroke(0.75, Color::WHITE.with_alpha(0.06))
        .shadow(10.0, 28.0, Color::BLACK.with_alpha(0.42))
        .clip()
        .scale(press)
        .child(art)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(title, bold(13.5, TEXT).lines(1)))
                .child(text(artist, font(12.0, TEXT_SECONDARY).lines(1))),
        )
        .child(play)
        .child(next)
        .child(line)
}

// four tabs in one glass pill, with a lighter pill sliding under the one that's open
fn tabs<'a>(shell: &Shell, ui: &mut Ui, width: f32) -> El<'a> {
    const PAD: f32 = 6.0;
    let open = if shell.settings_ui.open {
        4
    } else {
        match shell.tab {
            Tab::Home => 0,
            Tab::Search => 1,
            Tab::Library | Tab::Downloads | Tab::Stats => 2,
            Tab::Local => 3,
        }
    };
    let slot = (width - PAD * 2.0) / TABS.len() as f32;
    let at = ui.anim(id("phone-tab-at"), open as f32, 0.42, Curve::Ios);
    // the marker stretches thin on its way to another tab and plumps up again as it lands
    let hurry = (open as f32 - at).abs().min(1.0);
    let (wide, thin) = (hurry * slot * 0.35, hurry * 9.0);
    let look = shell.look.unwrap_or(crate::look::PLAIN);
    let lit = div()
        .absolute(Some(PAD + thin), None, Some(PAD + thin), Some(PAD + at * slot + slot * 0.5 - 27.0 - wide * 0.5))
        .w(54.0 + wide)
        .radius((NAV_H - PAD * 2.0) * 0.5 - thin)
        .bg(look.figure);
    let mut pill = row()
        .w_full()
        .h(NAV_H)
        .p(PAD)
        .radius(NAV_H * 0.5)
        .glass(GLASS_BLUR, GLASS_SATURATION)
        .bg(GLASS_TINT)
        .stroke(0.75, Color::WHITE.with_alpha(0.06))
        .shadow(12.0, 32.0, Color::BLACK.with_alpha(0.48))
        .child(lit);
    for (i, (rest, filled)) in TABS.into_iter().enumerate() {
        let me = id_at("phone-tab", i);
        let press = bounce(ui, me, 1.0, 0.86);
        let on = i == open;
        let glyph = if on { filled } else { rest };
        pill = pill.child(row().id(me).w(slot).h_full().center().scale(press).child(icon(glyph, 22.0, if on { look.on } else { Color::WHITE.with_alpha(0.66) })));
    }
    pill
}
