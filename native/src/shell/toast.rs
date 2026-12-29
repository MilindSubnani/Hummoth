// a word from the app: a small light pill that drops in at the top, gone after a few seconds or a tap

use super::Shell;
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, TEXT};
use crate::ui::{id, row, text, text_raw, Ui};
use mochy_core::youtube::models::SongItem;
use crate::widgets::bounce;

// what the word at the end of one does
#[derive(Clone, Debug)]
pub(crate) enum ToastAct {
    TakeOut(Vec<String>),
    PutBack(Box<SongItem>, usize),
    Playlists,
    // a playlist that was just made
    Playlist(String, String),
    UseDownloads,
}

// long enough to read a sentence twice
const SHOWN_FOR: f32 = 6.0;

impl Shell {
    // toasts are the app's own words, so their formatted lines read in the app's language too
    pub(crate) fn toast(&mut self, message: String) {
        crate::diag::log(&format!("said: {message}"));
        self.toast = Some((crate::i18n::tr(message.into()).into_owned(), None));
        self.toast_act = None;
    }

    // one with a word at its end to press
    pub(crate) fn toast_with(&mut self, message: String, word: &'static str, act: ToastAct) {
        self.toast(message);
        self.toast_act = Some((word, act));
    }

    fn toast_does(&mut self, act: ToastAct) {
        match act {
            ToastAct::TakeOut(ids) => {
                for id in ids {
                    self.dj_unwant(&id);
                    if let Some(at) = self.queue.iter().skip(self.index + 1).rposition(|s| s.id == id).map(|p| p + self.index + 1) {
                        self.remove_from_queue(at);
                    }
                }
            }
            ToastAct::PutBack(song, at) => self.queue.insert(at.clamp((self.index + 1).min(self.queue.len()), self.queue.len()), *song),
            ToastAct::Playlists => {
                self.full_open = false;
                self.close_route();
                self.close_artist();
                self.tab = super::Tab::Library;
            }
            ToastAct::Playlist(id, title) => {
                self.full_open = false;
                self.open(crate::pages::Opened { id: crate::backend::CollectionId::Playlist(id), title, cover: None }, None);
            }
            ToastAct::UseDownloads => self.play_from_here(),
        }
    }

    // the list of the album or playlist that's open, for snapshots
    pub fn rows_shown(&self) -> Option<crate::ui::Id> {
        self.route.as_ref().map(|r| r.opened.rows())
    }

    // the word that's showing, for a screen reader
    pub fn said(&self) -> String {
        self.toast.as_ref().map(|t| t.0.clone()).unwrap_or_default()
    }

    // one for a snapshot
    pub fn say(&mut self, words: &str) {
        self.toast(words.into());
    }
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, whole: Rect, top: f32, now: f32) {
    if ui.clicked(id("toast-act")) {
        shell.toast = None;
        if let Some((_, act)) = shell.toast_act.take() {
            shell.toast_does(act);
        }
    }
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
        .gap(14.0)
        .align_center()
        .child(text_raw(shell.toast_shown.clone(), bold(15.0, look.deep).lines(3)).min_w(0.0));
    let word = shell.toast_act.as_ref().map(|(word, _)| *word);
    let pill = pill.child_opt(word.map(|word| {
        let me = id("toast-act");
        let press = bounce(ui, me, 1.0, 0.94);
        row().id(me).h(34.0).px(15.0).radius(17.0).center().no_shrink().margin(-7.0, -13.0, -7.0, 0.0).scale(press).bg(look.deep).child(text(word, bold(14.5, TEXT).lines(1)))
    }));
    let bar = row().w_full().justify_center().align_start().px(24.0).child(pill);
    // the pill's words are dark, and the song's colours would lighten them again
    ui.render(scene, text_system, bar, Rect::new(whole.x, whole.y + top, whole.w, 90.0));
}
