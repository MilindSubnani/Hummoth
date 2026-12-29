// the iphone's frame, the page full screen with the playing song and the five pages along its foot

use super::now::MINI_DISC;
use super::{moth, rail, Metrics, Shell, Tab};
use crate::gfx::{Color, Fill, Rect, Scene, TextSystem};
use crate::theme::{bold, font, ACCENT, LINE, TEXT, TEXT_SECONDARY};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{col, div, icon, id, id_at, image, row, text, Curve, El, Ui};
use crate::widgets::bounce;

const TABS_H: f32 = 50.0;
pub(super) const MINI_H: f32 = 64.0;
const SIDE: f32 = 24.0;
// the page fades out over this much above it all
const FADE: f32 = 40.0;

// how far pages keep their words from the screen's edges
pub(super) const GUTTER: f32 = 24.0;

// the parts of the screen the notch, the status bar and the home bar keep for themselves, in points
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

// where the playing song and the tabs begin, so pages can scroll their last row clear of them
pub(super) fn foot_top(shell: &Shell, m: &Metrics) -> f32 {
    tabs_rect(m).y - if shows_song(shell) { MINI_H + 11.0 } else { 0.0 }
}

// the dj has the song on its own page, much bigger
fn shows_song(shell: &Shell) -> bool {
    shell.current.is_some() && !(shell.tab == Tab::Dj && shell.dj.on() && !shell.settings_ui.open)
}

fn tabs_rect(m: &Metrics) -> Rect {
    Rect::new(12.0, m.height - (m.safe_bottom - 10.0).max(12.0) - TABS_H, m.width - 24.0, TABS_H)
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, m: &Metrics) {
    let tabs_at = tabs_rect(m);
    let shown = ui.flag(id("mini-shown"), shows_song(shell), 0.35);
    let top = tabs_at.y - (MINI_H + 11.0) * shown;
    let look = moth::colours(scene);
    scene.fill(Rect::new(0.0, top - FADE, m.width, FADE), 0.0, Fill::Linear { from: (0.0, top - FADE), to: (0.0, top), start: look.deep.with_alpha(0.0), end: look.deep });
    scene.fill(Rect::from_edges(0.0, top, m.width, m.height), 0.0, look.deep);
    if shown > 0.001 {
        scene.push_opacity(shown);
        strip(shell, ui, scene, text_system, Rect::new(SIDE, top, m.width - SIDE * 2.0, MINI_H + 5.0));
        scene.pop_opacity();
        if let Some(r) = ui.rect(id("mini-body")) {
            shell.pill_rect = Some(r);
        }
    }
    tabs(shell, ui, scene, text_system, tabs_at);
}

pub(super) fn clicks(shell: &mut Shell, ui: &mut Ui) {
    for (i, tab) in [Tab::Home, Tab::Search, Tab::Dj, Tab::Library, Tab::Stats].into_iter().enumerate() {
        if ui.clicked(id_at("phone-tab", i)) {
            go_to(shell, ui, tab);
        }
    }
    if ui.clicked(id("mini-body")) && shell.current.is_some() {
        if shell.dj.on() {
            shell.show_dj();
        } else {
            shell.full_open = true;
        }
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
    if tab == Tab::Stats {
        shell.show_stats();
    }
}

// the playing song's own strip, which a window too narrow for the player beside its page wears too
pub(super) fn strip(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, at: Rect) {
    let mut el = mini(shell, ui, scene.scale());
    if shell.theme.active() {
        // an add-on may bring its own glass, tint and way in
        let url = shell.current.as_ref().map(|s| shell.backend.downloads.song_cover(s)).unwrap_or_default();
        let accent = super::module_theme::accent(shell, &url);
        let ground = Rect::new(at.x - 12.0, at.y, at.w + 24.0, at.h);
        if let Some(glass) = shell.theme.paint_glass(accent, true) {
            glass(scene, ground);
        }
        scene.fill(ground, 20.0, shell.theme.mini_tint(accent, Color::TRANSPARENT));
        let pose = shell.theme.entrance(true, super::settings_prefs::animations_enabled(&shell.settings));
        el = el.scale(pose.scale).opacity(pose.opacity).offset(pose.x, pose.y);
    }
    ui.render(scene, text_system, el, at);
}

// the song playing with its round cover, play and skip, over a thin line for how far in it is
fn mini<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32) -> El<'a> {
    let song = shell.current.clone();
    let (name, mut artist) = song.as_ref().map(|s| (s.title.clone(), s.artist_names())).unwrap_or_default();
    if shell.dj.on() {
        artist = shell.dj_says();
    }
    let url = song.as_ref().map(|s| shell.backend.downloads.song_cover(s)).unwrap_or_default();
    let cover = shell.covers(scale).get(&url, MINI_DISC, MINI_DISC);
    // the moth's player takes this very cover up with it as it opens
    let flying = moth::on(shell) && ui.anim(id("full-player"), if shell.full_open { 1.0 } else { 0.0 }, 0.5, Curve::Ios) > 0.001;
    let art = match cover {
        _ if flying => div().size(MINI_DISC, MINI_DISC),
        Some(c) => image(c).size(MINI_DISC, MINI_DISC).radius(MINI_DISC * 0.5),
        None => row().size(MINI_DISC, MINI_DISC).radius(MINI_DISC * 0.5).center().bg(crate::theme::SURFACE).child(icon("music", 18.0, TEXT_SECONDARY)),
    };
    // while the song is still arriving the cover dims and breathes instead of showing a spinner
    let breath = ui.flag(id("mini-buffering"), shell.buffering(), 0.3);
    let pulse = 0.5 + 0.5 * (ui.time() * 4.0).sin();
    let art = div()
        .id(id("mini-art"))
        .size(MINI_DISC, MINI_DISC)
        .no_shrink()
        .radius(MINI_DISC * 0.5)
        .clip()
        .child(art)
        .child(div().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).bg(Color::BLACK.with_alpha(breath * (0.3 + 0.25 * pulse))));
    let duration = shell.duration();
    let progress = if duration > 0.0 { (shell.position() / duration) as f32 } else { 0.0 };

    let (play, next, me) = (id("mini-play"), id("mini-next"), id("mini-body"));
    let (play_press, next_press, press) = (bounce(ui, play, 1.0, 0.86), bounce(ui, next, 1.0, 0.86), bounce(ui, me, 1.0, 0.98));
    let went_on = ui.clicked(next);
    let play_el = row().id(play).size(46.0, 46.0).center().no_shrink().scale(play_press).child(play_glyph(ui, play, shell.playing(), 23.0, TEXT));
    let next_el = row().id(next).size(46.0, 46.0).center().no_shrink().scale(next_press).margin(0.0, -8.0, 0.0, 0.0).child(skip_glyph(ui, next, false, went_on, 23.0, TEXT));
    let words = col().grow(1.0).min_w(0.0).child(text(name, bold(15.5, TEXT).lines(1))).child(crate::ui::text_raw(artist, font(14.0, TEXT_SECONDARY).lines(1)));
    let body = row().id(me).w_full().h(MINI_H).gap(13.0).scale(press).child(art).child(words).child(play_el).child(next_el);
    let line = div().w_full().h(1.5).no_shrink().bg(LINE).child(div().absolute(Some(0.0), None, Some(0.0), Some(0.0)).w_pct(progress.clamp(0.0, 1.0)).bg(ACCENT));
    col().w_full().child(body).child(line)
}

// the five pages, a light gliding along under the open one
fn tabs(shell: &Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, at: Rect) {
    let open = rail::place(shell);
    let slot = at.w / rail::PLACES.len() as f32;
    let spot = ui.anim(id("phone-tab-at"), open as f32, 0.42, Curve::Ios);
    let mut names = row().w_full().h_full();
    for (i, (_, glyph, _)) in rail::PLACES.into_iter().enumerate() {
        let me = id_at("phone-tab", i);
        let press = bounce(ui, me, 1.0, 0.84);
        let lit = ui.flag(crate::ui::sub(me, 3), i == open, 0.25);
        names = names.child(row().id(me).w(slot).h_full().center().scale(press).child(icon(glyph, 24.0, TEXT_SECONDARY.lerp(TEXT, lit))));
    }
    ui.render(scene, text_system, names, at);
    let look = moth::colours(scene);
    let (x, y) = (at.x + (spot + 0.5) * slot, at.bottom() - 2.0);
    scene.soft(Rect::new(x - 9.0, y - 9.0, 18.0, 18.0), 9.0, 11.0, look.figure.with_alpha(0.42));
    scene.fill(Rect::new(x - 2.5, y - 2.5, 5.0, 5.0), 2.5, look.figure);
}
