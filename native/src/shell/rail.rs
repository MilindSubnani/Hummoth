// the pages down the left side of a computer's window, five names with a light beside the open one

use super::{Shell, Tab};
use crate::gfx::{Rect, Scene, TextSystem};
use crate::theme::{bold, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, text, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover};

pub(super) const WIDTH: f32 = 104.0;
const ITEM_H: f32 = 76.0;
const GAP: f32 = 10.0;

// the pages everything else hangs off, the same five on a phone
pub(super) const PLACES: [(&str, &str, &str); 5] = [("nav-home", "home", "Home"), ("nav-search", "search", "Search"), ("nav-dj", "dj", "DJ"), ("nav-library", "library", "Library"), ("nav-stats", "profile", "You")];

// which of the five a page belongs to
pub(super) fn place(shell: &Shell) -> usize {
    match shell.tab {
        _ if shell.settings_ui.open => 4,
        Tab::Home => 0,
        Tab::Search => 1,
        Tab::Dj => 2,
        Tab::Library | Tab::Local | Tab::Downloads => 3,
        Tab::Stats => 4,
    }
}

// a theme may let a press be dragged onto another name
pub(super) fn dragged_destination(shell: &Shell, ui: &Ui) -> Option<Id> {
    if !shell.theme.nav_draggable() || shell.settings_ui.open || shell.full_open || !PLACES.iter().any(|(name, ..)| ui.released_from(id(name))) {
        return None;
    }
    let (x, y) = ui.input.pointer?;
    PLACES.into_iter().map(|(name, ..)| id(name)).find(|key| ui.rect(*key).is_some_and(|rect| rect.contains(x, y)))
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, rect: Rect) {
    let top = if shell.mac { 52.0 } else { 34.0 };
    let open = place(shell);
    let glide = if super::settings_prefs::animations_enabled(&shell.settings) { 0.42 } else { 0.0 };
    let at = ui.anim(id("rail-at"), open as f32, glide, Curve::Ios);
    if let Some(bar) = shell.theme.bar(rect, |i| rect.y + top + i * (ITEM_H + GAP), at, ITEM_H) {
        ui.render(scene, text_system, bar, rect);
    }
    let mut names = col().w_full().h_full().pad(top, 0.0, 0.0, 0.0).gap(GAP);
    for (i, (key, glyph, name)) in PLACES.into_iter().enumerate() {
        names = names.child(item(shell, ui, id(key), glyph, name, i == open));
    }
    ui.render(scene, text_system, names, rect);
    let look = super::moth::colours(scene);
    let y = rect.y + top + ITEM_H * 0.5 + at * (ITEM_H + GAP);
    scene.soft(Rect::new(rect.x + 4.0, y - 10.0, 20.0, 20.0), 10.0, 12.0, look.figure.with_alpha(0.4));
    scene.fill(Rect::new(rect.x + 11.5, y - 2.5, 5.0, 5.0), 2.5, look.figure);
    scene.fill(Rect::new(rect.right() - 1.0, rect.y, 1.0, rect.h), 0.0, LINE);
}

fn item<'a>(shell: &Shell, ui: &mut Ui, me: Id, glyph: &'static str, name: &'static str, on: bool) -> El<'a> {
    let lit = hover(ui, me).max(if on { 1.0 } else { 0.0 });
    let press = bounce(ui, me, 1.0, 0.93);
    let pose = shell.theme.nav_pose(ui, me, on, super::settings_prefs::animations_enabled(&shell.settings));
    let colour = TEXT_SECONDARY.lerp(TEXT, lit);
    col()
        .id(me)
        .w_full()
        .h(ITEM_H)
        .gap(6.0)
        .align_center()
        .justify_center()
        .no_shrink()
        .scale(press)
        .child(div().scale(pose.scale).offset(pose.x, pose.y).opacity(pose.opacity).child(icon(glyph, 23.0, colour)))
        .child(text(name, bold(14.0, colour).lines(1)))
}
