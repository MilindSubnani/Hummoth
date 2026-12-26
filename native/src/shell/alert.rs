// a small centred card that says what happened and offers what to do next, for playback errors, updates and anything that shouldn't just be a toast

use super::sheet::{centred, fit, panel, PAD};
use super::Shell;
use crate::gfx::{Color, Scene, TextSystem};
use crate::theme::{font, title, ACCENT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, icon, id, id_at, row, text, Ui};
use crate::widgets::go;

const RED: Color = Color::hex(0xff8a80);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AlertAction {
    Retry,
    Skip,
    Dismiss,
    InstallUpdate,
    UpdateLater,
}

impl AlertAction {
    fn label(self) -> &'static str {
        match self {
            Self::Retry => "Try again",
            Self::Skip => "Next song",
            Self::Dismiss => "OK",
            Self::InstallUpdate => "Update now",
            Self::UpdateLater => "Later",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tone {
    Problem,
    News,
}

#[derive(Clone, Debug)]
pub(crate) struct Alert {
    pub title: String,
    pub message: String,
    pub tone: Tone,
    // the last one is the main button, filled with the song's colour
    pub actions: Vec<AlertAction>,
}

impl Alert {
    pub fn problem(title: impl Into<String>, message: impl Into<String>, actions: Vec<AlertAction>) -> Self {
        Self { title: title.into(), message: message.into(), tone: Tone::Problem, actions }
    }

    pub fn news(title: impl Into<String>, message: impl Into<String>, actions: Vec<AlertAction>) -> Self {
        Self { title: title.into(), message: message.into(), tone: Tone::News, actions }
    }
}

// which button was pressed this frame if any, and a click on the dim around the card counts as the first, gentle one
pub(super) fn clicked(shell: &Shell, ui: &Ui) -> Option<AlertAction> {
    let alert = shell.alert.as_ref()?;
    if ui.clicked(id("alert-scrim")) {
        let gentle = alert.actions.first().copied().filter(|a| *a == AlertAction::UpdateLater);
        return Some(gentle.unwrap_or(AlertAction::Dismiss));
    }
    alert.actions.iter().enumerate().find(|(i, _)| ui.clicked(id_at("alert-btn", *i))).map(|(_, a)| *a)
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let open = ui.flag(id("alert"), shell.alert.is_some(), if shell.alert.is_some() { 0.38 } else { 0.24 });
    if open < 0.001 {
        return;
    }
    // the card stays readable while it fades out, so it keeps the last words it showed
    if let Some(alert) = &shell.alert {
        shell.alert_shown = Some(alert.clone());
    }
    let Some(alert) = shell.alert_shown.clone() else { return };
    super::sheet::scrim(ui, scene, text_system, id("alert-scrim"), open, w, h);
    let problem = alert.tone == Tone::Problem;
    let glyph = icon(if problem { "info" } else { "sparkles" }, 34.0, if problem { RED } else { ACCENT });
    let count = alert.actions.len();
    let mut buttons = row().w_full().gap(10.0).margin(22.0, 0.0, 0.0, 0.0);
    for (i, action) in alert.actions.iter().enumerate() {
        buttons = buttons.child(go(ui, id_at("alert-btn", i), action.label(), i + 1 == count).w(0.0).grow(1.0));
    }
    let body = col()
        .id(id("alert-body"))
        .w_full()
        .no_shrink()
        .child(glyph)
        .child(text(crate::i18n::tr(alert.title.into()), title(22.0, TEXT)).margin(16.0, 0.0, 8.0, 0.0))
        .child(text(crate::i18n::tr(alert.message.into()), font(16.5, TEXT_SECONDARY)))
        .child(buttons);
    let tall = fit(ui, id("alert-body"), open, 220.0) + PAD * 2.0;
    let rect = centred(shell, ui, w, h, 420.0, tall);
    ui.render(scene, text_system, panel(shell, id("alert-card"), open, rect, PAD).child(body), rect);
}

impl Shell {
    // one for a snapshot
    pub fn show_alert_sample(&mut self) {
        self.alert = Some(Alert::problem("This song won't play", "YouTube Music didn't send it. It may be blocked where you are.", vec![AlertAction::Skip, AlertAction::Retry]));
    }
}
