// the best bits: parts of songs worth hearing again, kept while they play and played one after another from the library

use super::settings_prefs::{pref_value, set_pref};
use super::sheet::{centred, panel, scrim, PAD, WIDTH};
use super::{lyrics, moth, Shell};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, font, title, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, paint, row, text, text_raw, Ui};
use crate::widgets::go;
use mochy_core::library::AppSettings;
use mochy_core::youtube::models::SongItem;
use serde::{Deserialize, Serialize};
use serde_json::json;

// how long a bit is to begin with, and the least and the most it can be
const FIRST: f64 = 14.0;
const SHORTEST: f64 = 4.0;
const LONGEST: f64 = 60.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Bit {
    pub song: SongItem,
    pub from: f64,
    pub to: f64,
}

impl Bit {
    pub fn span(&self) -> String {
        format!("{} – {}", super::player::clock(self.from), super::player::clock(self.to))
    }
}

pub(super) fn read(settings: &AppSettings) -> Vec<Bit> {
    pref_value(settings, &["bits"])
}

#[derive(Default)]
pub(crate) struct BitsUi {
    // the bits being played through, in the queue's order
    run: Vec<Bit>,
    open: bool,
    draft: Option<Bit>,
    // the part of the song the range is picked on, and which end the finger has
    shown: (f64, f64),
    held: Option<bool>,
}

impl BitsUi {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    // where the bit playing now ends
    pub fn end(&self, index: usize) -> Option<f64> {
        self.run.get(index).map(|b| b.to)
    }
}

// what's offered first: from the start of the line being sung, or a little back when there are no words
fn first_guess(line: Option<f64>, at: f64, duration: f64) -> (f64, f64) {
    let from = line.filter(|l| at - l < 12.0).unwrap_or(at - 6.0).clamp(0.0, (duration - SHORTEST).max(0.0));
    (from, (from + FIRST).min(duration))
}

impl Shell {
    pub(super) fn open_bit(&mut self) {
        let Some(song) = self.current.clone() else { return };
        let (at, duration) = (self.position(), self.duration());
        if duration <= SHORTEST {
            return;
        }
        // the words may run a little early or late, so the difference comes off again
        let late = self.lyrics_clock() - at;
        let line = lyrics::sung_since(self.shown_lyrics(), at + late).map(|l| l - late);
        let (from, to) = first_guess(line, at, duration);
        let left = (from - 24.0).max(0.0);
        self.bits_ui.shown = (left, (left + 68.0).min(duration));
        self.bits_ui.draft = Some(Bit { song, from, to });
        self.bits_ui.held = None;
        self.bits_ui.open = true;
    }

    fn save_bits(&mut self) {
        set_pref(&mut self.settings, &["bits"], json!(self.bits));
        self.backend.update_settings(self.settings.clone());
    }

    pub(super) fn forget_bit(&mut self, at: usize) {
        if at < self.bits.len() {
            let gone = self.bits.remove(at);
            self.save_bits();
            self.toast(format!("Let go of the bit from {}.", gone.song.title));
        }
    }

    // plays every bit from this one on, each only as long as it lasts
    pub(super) fn play_bits(&mut self, at: usize) {
        let Some(first) = self.bits.get(at).cloned() else { return };
        if self.shuffle {
            self.set_shuffle(false);
        }
        self.start_run(self.bits.clone(), at, first);
    }

    fn start_run(&mut self, run: Vec<Bit>, at: usize, first: Bit) {
        self.play.seek_on_load = Some((first.song.id.clone(), first.from));
        self.play_list(run.iter().map(|b| b.song.clone()).collect(), at);
        self.bits_ui.run = run;
        self.land(first.from);
    }

    // a song that was already loaded starts at once, so it's moved to its bit here
    fn land(&mut self, from: f64) {
        if self.player.has_song() {
            self.play.seek_on_load = None;
            self.seek_here(from);
        }
    }

    pub(super) fn tick_bits(&mut self) {
        if self.bits_ui.run.is_empty() {
            return;
        }
        let run = &self.bits_ui.run;
        let same = run.len() == self.queue.len() && run.get(self.index).zip(self.current.as_ref()).is_some_and(|(b, s)| b.song.id == s.id);
        if !same || self.dj.on() {
            self.bits_ui.run.clear();
            return;
        }
        if self.play.seek_on_load.is_some() || !self.player.has_song() || self.player.position() < run[self.index].to {
            return;
        }
        match run.get(self.index + 1).cloned() {
            Some(next) => {
                self.play.seek_on_load = Some((next.song.id.clone(), next.from));
                self.play_index(self.index + 1);
                self.land(next.from);
            }
            None => {
                self.player.set_paused(true);
                self.bits_ui.run.clear();
            }
        }
    }
}

// the sheet for choosing where a bit starts and ends
pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let open = ui.flag(id("bit-sheet"), shell.bits_ui.open, if shell.bits_ui.open { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("bit-scrim")) {
        shell.bits_ui.open = false;
    }
    let Some(mut bit) = shell.bits_ui.draft.clone() else { return };
    let (start, end) = shell.bits_ui.shown;
    let range = id("bit-range");
    if ui.dragging(range) {
        if let (Some(r), Some((x, _))) = (ui.rect(range), ui.input.pointer) {
            let at = start + (end - start) * f64::from(((x - r.x - 12.0) / (r.w - 24.0)).clamp(0.0, 1.0));
            let late = *shell.bits_ui.held.get_or_insert((at - bit.to).abs() < (at - bit.from).abs());
            if late {
                bit.to = at.clamp(bit.from + SHORTEST, bit.from + LONGEST);
            } else {
                bit.from = at.clamp((bit.to - LONGEST).max(0.0), bit.to - SHORTEST);
            }
        }
    } else {
        shell.bits_ui.held = None;
    }
    if ui.clicked(id("bit-hear")) {
        shell.start_run(vec![bit.clone()], 0, bit.clone());
    }
    if ui.clicked(id("bit-keep")) {
        shell.bits_ui.open = false;
        shell.bits.insert(0, bit.clone());
        shell.save_bits();
        shell.toast("Kept. It's in your library, under Best bits.".into());
    }
    shell.bits_ui.draft = Some(bit.clone());

    scrim(ui, scene, text_system, id("bit-scrim"), open, w, h);
    let rect = centred(shell, ui, w, h, WIDTH, 356.0);
    let place = |at: f64| ((at - start) / (end - start).max(0.1)) as f32;
    let (from, to, now) = (place(bit.from), place(bit.to), place(shell.position()));
    let line = paint(move |p, r| {
        let look = moth::colours(p.scene);
        let at = |u: f32| r.x + 12.0 + (r.w - 24.0) * u;
        let y = r.y + r.h * 0.5;
        p.scene.fill(Rect::from_edges(at(0.0), y - 0.5, at(1.0), y + 0.5), 0.0, LINE);
        p.scene.fill(Rect::from_edges(at(from), r.y + 14.0, at(to), r.bottom() - 14.0), 10.0, look.figure.with_alpha(0.16));
        p.scene.fill(Rect::from_edges(at(from), y - 1.5, at(to), y + 1.5), 1.5, look.figure);
        if (0.0..=1.0).contains(&now) {
            p.scene.fill(Rect::new(at(now) - 1.0, r.y + 20.0, 2.0, r.h - 40.0), 1.0, look.ink.with_alpha(0.7));
        }
        for end in [from, to] {
            let knob = Rect::new(at(end) - 11.0, y - 11.0, 22.0, 22.0);
            p.scene.soft(knob.translate(0.0, 4.0), 11.0, 7.0, Color::BLACK.with_alpha(0.45));
            p.scene.fill(knob, 11.0, look.ink);
        }
    });
    let body = col().w_full()
        .child(text("The best bit", title(19.0, TEXT)))
        .child(text_raw(bit.song.title.clone(), font(15.5, TEXT_SECONDARY).lines(1)).margin(4.0, 0.0, 14.0, 0.0))
        .child(div().id(range).w_full().h(92.0).child(line.absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))))
        .child(row().w_full().justify_between().child(text(super::player::clock(bit.from), bold(16.0, TEXT))).child(text(format!("{} {}", (bit.to - bit.from).round() as i32, crate::i18n::tr_str("seconds")), font(15.0, TEXT_SECONDARY))).child(text(super::player::clock(bit.to), bold(16.0, TEXT))))
        .child(row().w_full().gap(10.0).margin(22.0, 0.0, 0.0, 0.0).child(go(ui, id("bit-keep"), "Keep it", true).px(0.0).grow(1.0)).child(go(ui, id("bit-hear"), "Hear it", false).px(0.0).grow(1.0)));
    let sheet = panel(shell, id("bit-panel"), open, rect, PAD).child(body);
    ui.render(scene, text_system, sheet, rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bit_starts_with_its_line_and_stays_in_the_song() {
        assert_eq!(first_guess(Some(40.0), 44.0, 200.0), (40.0, 54.0));
        // a line sung long ago isn't what was just heard
        assert_eq!(first_guess(Some(10.0), 44.0, 200.0), (38.0, 52.0));
        assert_eq!(first_guess(None, 2.0, 200.0).0, 0.0);
        let (from, to) = first_guess(None, 199.0, 200.0);
        assert!(from < to && to <= 200.0);
    }
}
