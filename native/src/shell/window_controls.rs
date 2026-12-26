// windows and linux draw their own minimise, maximise and close as three thin marks at the top right

use super::Shell;
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{LIFT, TEXT, TEXT_SECONDARY};
use crate::ui::{icon, id, row, Curve, Id, Ui};
use crate::widgets::{bounce, hover};

const BUTTON: f32 = 42.0;
const TALL: f32 = 36.0;
const RIGHT: f32 = 6.0;
const TOP: f32 = 4.0;
const WIDE: f32 = BUTTON * 3.0;
const CLOSE_RED: Color = Color::hex(0xe5484d);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowRequest {
    Minimize,
    ToggleMaximize,
    ToggleFullscreen,
    ExitFullscreen,
    Close,
    // quits even when closing only hides to the tray, for the tray's quit, profile switches and updates
    Quit,
    // the tray icon shows or hides the window
    #[cfg(any(target_os = "linux", windows))]
    Show,
    #[cfg(any(target_os = "linux", windows))]
    Hide,
}

fn shown(shell: &Shell) -> bool {
    !shell.mac && !shell.phone && !crate::system::MOBILE
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if !shown(shell) {
        return;
    }
    if ui.clicked(id("win-min")) {
        shell.window_request = Some(WindowRequest::Minimize);
    }
    if ui.clicked(id("win-max")) {
        shell.window_request = Some(WindowRequest::ToggleMaximize);
    }
    if ui.clicked(id("win-close")) {
        shell.window_request = Some(WindowRequest::Close);
    }
}

pub(super) fn draw(shell: &Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32) {
    if !shown(shell) {
        return;
    }
    let near = ui.input.pointer.is_some_and(|(x, y)| x > w - WIDE - RIGHT - 40.0 && y < TOP + TALL + 36.0);
    let target_alpha = if shell.full_open && !near { 0.34 } else { 1.0 };
    let alpha = ui.anim(id("win-controls-alpha"), target_alpha, 0.24, Curve::Ios);
    let max_glyph = if shell.maximized || shell.fullscreen { "winRestore" } else { "winMax" };
    let bar = row()
        .opacity(alpha)
        .child(button(ui, id("win-min"), "winMin", false))
        .child(button(ui, id("win-max"), max_glyph, false))
        .child(button(ui, id("win-close"), "winClose", true));
    ui.render(scene, text_system, bar, Rect::new(w - WIDE - RIGHT, TOP, WIDE, TALL));
}

fn button<'a>(ui: &mut Ui, me: Id, glyph: &'static str, close: bool) -> crate::ui::El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.88);
    let bg = if close { CLOSE_RED.with_alpha(0.92 * lit) } else { LIFT.with_alpha(LIFT.a * lit) };
    row()
        .id(me)
        .size(BUTTON, TALL)
        .radius(10.0)
        .center()
        .bg(bg)
        .scale(press)
        .child(icon(glyph, 12.0, TEXT_SECONDARY.lerp(TEXT, lit)))
}
