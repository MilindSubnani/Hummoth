// a word from the app: a small light pill that drops in at the top, gone after a few seconds or a tap

use super::Shell;
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, TEXT};
use crate::ui::{id, row, text_raw, Ui};
use crate::widgets::bounce;

// long enough to read a sentence twice
const SHOWN_FOR: f32 = 6.0;

impl Shell {
    // toasts are the app's own words, so their formatted lines read in the app's language too
    pub(crate) fn toast(&mut self, message: String) {
        self.toast = Some((crate::i18n::tr(message.into()).into_owned(), None));
    }

    // one for a snapshot
    pub fn say(&mut self, words: &str) {
        self.toast(words.into());
    }
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, whole: Rect, top: f32, now: f32) {
    if ui.clicked(id("toast-close")) {
        shell.toast = None;
    }
    // the clock starts the first frame it's seen, so a message raised between frames still gets its full time
    if let Some((message, shown)) = &mut shell.toast {
        let since = *shown.get_or_insert(now);
        shell.toast_shown.clone_from(message);
        if now - since > SHOWN_FOR {
            shell.toast = None;
        }
    }
    let on = ui.flag(id("toast"), shell.toast.is_some(), 0.36);
    if on < 0.001 {
        return;
    }
    let look = super::moth::colours(scene);
    let me = id("toast-close");
    let press = bounce(ui, me, 1.0, 0.96);
    let pill = row()
        .id(me)
        .pad(13.0, 22.0, 13.0, 22.0)
        .radius(24.0)
        .max_w(480.0)
        .bg(TEXT)
        .shadow(14.0, 40.0, Color::BLACK.with_alpha(0.45))
        .opacity(on)
        .scale(press)
        .offset(0.0, -24.0 * (1.0 - on))
        .child(text_raw(shell.toast_shown.clone(), bold(15.0, look.deep).lines(3)).min_w(0.0));
    let bar = row().w_full().justify_center().align_start().px(24.0).child(pill);
    // the pill's words are dark, and the song's colours would lighten them again
    ui.render(scene, text_system, bar, Rect::new(whole.x, whole.y + top, whole.w, 90.0));
}
