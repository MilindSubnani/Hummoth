// sleep timer state and menu page rendered inside the shared anchored sheet panel

use super::settings::{action_pill, toggle_row};
use super::settings_prefs::{pref_bool, set_pref};
use super::sheet::{head, plain_head};
use super::{moth, Shell};
use crate::gfx::{Align, Rect};
use crate::theme::{font, title, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, paint, row, text, El, Painter, Ui};
use crate::widgets::{go, list_row, text_field, TextFieldOpts};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

// all the way round the dial
const ROUND: u32 = 120;
// the music goes quiet over this long before it stops
const FADE: f64 = 30.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mode {
    #[default]
    Off,
    Counting {
        end_at: Instant,
        total_secs: u64,
    },
    Paused {
        remaining_secs: f64,
        total_secs: u64,
    },
    EndOfSong,
}

pub(crate) struct SleepTimer {
    mode: Mode,
    idle_minutes: u32,
    // the volume before it began fading out, to go back to, and where the fade has it now
    full: Option<(f32, f32)>,
    // someone turned the volume while it faded, so it's left alone from there
    left_alone: bool,
    typing: bool,
    custom_h: String,
    custom_m: String,
    custom_s: String,
}

impl Default for SleepTimer {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            idle_minutes: 30,
            full: None,
            left_alone: false,
            typing: false,
            custom_h: String::new(),
            custom_m: "30".into(),
            custom_s: "00".into(),
        }
    }
}

impl SleepTimer {
    pub fn is_active(&self) -> bool {
        !matches!(self.mode, Mode::Off)
    }

    pub fn is_running(&self) -> bool {
        matches!(self.mode, Mode::Counting { .. })
    }

    pub fn is_end_of_song(&self) -> bool {
        matches!(self.mode, Mode::EndOfSong)
    }

    pub fn start_minutes(&mut self, minutes: u32) {
        self.start_seconds(minutes.max(1) as u64 * 60);
    }

    pub fn start_seconds(&mut self, secs: u64) {
        let secs = secs.max(1);
        self.left_alone = false;
        self.mode = Mode::Counting { end_at: Instant::now() + Duration::from_secs(secs), total_secs: secs };
    }

    pub fn start_end_of_song(&mut self) {
        self.mode = Mode::EndOfSong;
    }

    pub fn pause(&mut self) {
        if let Mode::Counting { end_at, total_secs } = self.mode {
            let rem = end_at.saturating_duration_since(Instant::now()).as_secs_f64();
            self.mode = Mode::Paused { remaining_secs: rem, total_secs };
        }
    }

    pub fn resume(&mut self) {
        if let Mode::Paused { remaining_secs, total_secs } = self.mode {
            let rem = remaining_secs.max(1.0);
            self.mode = Mode::Counting { end_at: Instant::now() + Duration::from_secs_f64(rem), total_secs };
        }
    }

    pub fn adjust_seconds(&mut self, delta: i64) {
        match self.mode {
            Mode::Counting { end_at, total_secs } => {
                let rem = end_at.saturating_duration_since(Instant::now()).as_secs_f64();
                let next = (rem + delta as f64).max(1.0);
                let total = total_secs.max(next.ceil() as u64);
                self.mode = Mode::Counting { end_at: Instant::now() + Duration::from_secs_f64(next), total_secs: total };
            }
            Mode::Paused { remaining_secs, total_secs } => {
                let next = (remaining_secs + delta as f64).max(1.0);
                let total = total_secs.max(next.ceil() as u64);
                self.mode = Mode::Paused { remaining_secs: next, total_secs: total };
            }
            Mode::Off | Mode::EndOfSong => {
                let mins = (self.idle_minutes as i64 + delta / 60).max(1) as u32;
                self.idle_minutes = mins;
            }
        }
    }

    pub fn clear(&mut self) {
        self.mode = Mode::Off;
    }

    // returns true once when a live countdown hits zero so playback pauses
    pub fn tick(&mut self) -> bool {
        if let Mode::Counting { end_at, .. } = self.mode {
            if Instant::now() >= end_at {
                self.mode = Mode::Off;
                return true;
            }
        }
        false
    }

    // returns true once when end of song mode is active as a track finishes
    pub fn take_end_of_song(&mut self) -> bool {
        if matches!(self.mode, Mode::EndOfSong) {
            self.mode = Mode::Off;
            true
        } else {
            false
        }
    }

    // short status shown on the player sheet row and the player corner while active
    pub fn badge(&self) -> Option<String> {
        match self.mode {
            Mode::Off => None,
            Mode::EndOfSong => Some("End of song".into()),
            Mode::Counting { end_at, .. } => {
                let secs = end_at.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64;
                Some(format_clock(secs, secs >= 3600))
            }
            Mode::Paused { remaining_secs, .. } => {
                let secs = remaining_secs.ceil() as u64;
                Some(format!("{} paused", format_clock(secs, secs >= 3600)))
            }
        }
    }

    // how loud the music still is while it fades out, nothing until then
    fn fading(&self) -> Option<f32> {
        let Mode::Counting { end_at, .. } = self.mode else { return None };
        let left = end_at.saturating_duration_since(Instant::now()).as_secs_f64();
        (left < FADE && !self.left_alone).then_some(((left / FADE) as f32).max(0.03))
    }

    // what the dial shows: seconds left, or the time it's set to
    fn shown_secs(&self) -> u64 {
        match self.mode {
            Mode::Off | Mode::EndOfSong => self.idle_minutes as u64 * 60,
            Mode::Counting { end_at, .. } => end_at.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64,
            Mode::Paused { remaining_secs, .. } => remaining_secs.ceil() as u64,
        }
    }

    // the dial turned to this many minutes
    fn set_minutes(&mut self, minutes: u32) {
        self.idle_minutes = minutes;
        if self.is_running() {
            self.start_minutes(minutes);
        } else if !self.is_end_of_song() {
            self.mode = Mode::Off;
        }
    }
}

const FINISH: [&str; 2] = ["playback", "sleepFinishesSong"];
const QUIETLY: [&str; 2] = ["playback", "sleepFadesOut"];

impl Shell {
    // counts the timer down, true once the music should stop now
    pub(super) fn tick_sleep(&mut self) -> bool {
        let finish = pref_bool(&self.settings, &FINISH, false);
        let quietly = !finish && self.steer.is_none() && pref_bool(&self.settings, &QUIETLY, true);
        match self.sleep_timer.fading().filter(|_| quietly) {
            Some(part) => {
                let now = self.player.volume();
                let timer = &mut self.sleep_timer;
                let (full, held) = *timer.full.get_or_insert((now, now));
                if (now - held).abs() > 0.002 {
                    timer.full = None;
                    timer.left_alone = true;
                } else if !timer.left_alone {
                    self.player.set_volume(full * part);
                    timer.full = Some((full, self.player.volume()));
                }
            }
            None if !self.sleep_timer.is_running() || !quietly => self.stop_fading(),
            None => {}
        }
        if !self.sleep_timer.tick() {
            return false;
        }
        if finish && self.steered().is_none() {
            self.sleep_timer.start_end_of_song();
            return false;
        }
        true
    }

    pub(super) fn stop_fading(&mut self) {
        if let Some((full, _)) = self.sleep_timer.full.take() {
            self.player.set_volume(full);
        }
    }
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("sheet-back")) {
        shell.sheet.step_back();
        return;
    }
    if ui.clicked(id("st-minus")) {
        shell.sleep_timer.adjust_seconds(-60);
    }
    if ui.clicked(id("st-plus")) {
        shell.sleep_timer.adjust_seconds(60);
    }
    if ui.clicked(id("st-main")) {
        match shell.sleep_timer.mode {
            Mode::Counting { .. } => shell.sleep_timer.pause(),
            Mode::Paused { .. } => shell.sleep_timer.resume(),
            Mode::Off | Mode::EndOfSong => {
                let mins = shell.sleep_timer.idle_minutes;
                shell.sleep_timer.start_minutes(mins);
                shell.sheet.close();
                shell.toast("Sleep well.".into());
            }
        }
    }
    if ui.clicked(id("st-eos")) {
        if shell.sleep_timer.is_end_of_song() {
            shell.sleep_timer.clear();
        } else {
            shell.sleep_timer.start_end_of_song();
        }
    }
    if ui.clicked(id("st-type")) {
        shell.sleep_timer.typing = !shell.sleep_timer.typing;
    }
    if ui.clicked(id("st-cancel")) && shell.sleep_timer.is_active() {
        shell.sleep_timer.clear();
        shell.sheet.close();
    }
}

pub(super) fn build<'a>(shell: &mut Shell, ui: &mut Ui, show_back: bool) -> (Vec<El<'a>>, f32) {
    let me = id("st-dial");
    if let (true, Some(r), Some((x, y))) = (ui.dragging(me) || ui.clicked(me), ui.rect(me), ui.input.pointer) {
        // straight up is nothing and it goes round with the clock, five minutes at a time
        let turn = (x - r.x - r.w * 0.5).atan2(r.y + r.h * 0.5 - y).rem_euclid(TAU) / TAU;
        shell.sleep_timer.set_minutes(((turn * 24.0).round() as u32 * 5).clamp(5, ROUND));
    }
    let by = ui.nudged(me);
    if by != 0.0 {
        let minutes = shell.sleep_timer.shown_secs() as f32 / 60.0 + 5.0 * by;
        shell.sleep_timer.set_minutes((minutes.max(5.0) as u32).min(ROUND));
    }
    let secs = shell.sleep_timer.shown_secs();
    let to_end = shell.sleep_timer.is_end_of_song();
    let running = shell.sleep_timer.is_running();
    let turn = ui.anim(id("st-turn"), (secs as f32 / 60.0 / ROUND as f32).min(1.0), if ui.dragging(me) { 0.12 } else { 0.4 }, crate::ui::Curve::Ios);
    let ends = chrono::Local::now() + chrono::Duration::seconds(secs as i64);
    let (number, under) = if to_end {
        ("1".to_string(), crate::i18n::tr_str("song, then it stops").to_string())
    } else if running && secs < 60 {
        (secs.to_string(), crate::i18n::tr_str("seconds left").to_string())
    } else {
        (secs.div_ceil(60).to_string(), crate::i18n::tr(format!("minutes, until {}", ends.format("%-I:%M %p")).into()).into_owned())
    };
    let dial = div().id(me).w_full().h(270.0).no_shrink().child(paint(move |p: &mut Painter<'_>, r: Rect| dial(p, r, turn, to_end, &number, &under)).absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));

    let active = shell.sleep_timer.is_active() && !to_end;
    let label = if running { "Pause the timer" } else if active { "Carry on" } else { "Start" };
    let steps = row().w_full().gap(10.0).justify_center().no_shrink()
        .child(action_pill(ui, id("st-minus"), "1 less", false, false))
        .child(action_pill(ui, id("st-plus"), "1 more", false, false))
        .child_if(shell.sleep_timer.is_active(), || action_pill(ui, id("st-cancel"), "Cancel timer", true, false));

    let (eos, _) = toggle_row(ui, id("st-eos"), None, "Stop after this song", to_end);
    let mut dirty = false;
    let mut switch = |shell: &mut Shell, ui: &mut Ui, me: &'static str, path: &[&str; 2], name: &'static str, usual: bool| {
        let on = pref_bool(&shell.settings, path, usual);
        let (el, flip) = toggle_row(ui, id(me), None, name, on);
        if flip {
            set_pref(&mut shell.settings, path, serde_json::json!(!on));
            dirty = true;
        }
        el
    };
    let finish = switch(shell, ui, "st-finish", &FINISH, "Finish the song first", false);
    let fade = switch(shell, ui, "st-fade", &QUIETLY, "Fade out slowly", true);
    if dirty {
        shell.backend.update_settings(shell.settings.clone());
    }

    let start = go(ui, id("st-main"), label, true).w_full().margin(4.0, 0.0, 0.0, 0.0);
    let mut body = vec![if show_back { head(ui, "Sleep timer") } else { plain_head("Sleep timer") }, dial, steps, start, eos, finish, fade];
    body.push(list_row(ui, id("st-type"), None, "Type an exact time", None, None));
    if shell.sleep_timer.typing {
        body.push(exact(shell, ui));
    }
    (body, 640.0)
}

fn dial(p: &mut Painter<'_>, r: Rect, turn: f32, to_end: bool, number: &str, under: &str) {
    let look = moth::colours(p.scene);
    let (cx, cy, reach) = (r.x + r.w * 0.5, r.y + r.h * 0.5, 116.0);
    let at = |a: f32, far: f32| (cx + (a - FRAC_PI_2).cos() * far, cy + (a - FRAC_PI_2).sin() * far);
    for k in 0..60 {
        let a = k as f32 / 60.0 * TAU;
        let long = k % 5 == 0;
        let on = !to_end && k as f32 / 60.0 < turn;
        p.scene.path(&[at(a, reach - if long { 15.0 } else { 9.0 }), at(a, reach)], if long { 2.0 } else { 1.2 }, if on { look.figure } else { look.ink.with_alpha(0.2) });
    }
    if !to_end {
        let (x, y) = at(turn * TAU, reach + 1.0);
        p.scene.fill(Rect::new(x - 12.0, y - 12.0, 24.0, 24.0), 12.0, look.ink);
    }
    let big = title(56.0, TEXT);
    let wide = p.text.measure(number, &big).0;
    p.scene.text(p.text, number, cx - wide * 0.5, cy - 48.0, &big);
    let small = font(15.0, TEXT_SECONDARY).align(Align::Center).wrap(190.0);
    p.scene.text(p.text, under, cx - 95.0, cy + 26.0, &small);
}

// hours, minutes and seconds, for a time the dial can't be turned to
fn exact<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let t = &mut shell.sleep_timer;
    let mut entered = false;
    let mut line = row().w_full().gap(14.0).align_end().no_shrink();
    for (key, name, typed, most) in [("st-h", "Hours", &mut t.custom_h, 99), ("st-m", "Minutes", &mut t.custom_m, 59), ("st-s", "Seconds", &mut t.custom_s, 59)] {
        let (field, _, done) = text_field(ui, id(key), typed, TextFieldOpts { placeholder: "0", max_len: 2, digits_only: true, ..TextFieldOpts::default() });
        clamp_digits(typed, most);
        entered |= done;
        line = line.child(col().w(0.0).grow(1.0).child(text(name, font(14.5, TEXT_SECONDARY))).child(field));
    }
    let all = parse_u64(&t.custom_h) * 3600 + parse_u64(&t.custom_m) * 60 + parse_u64(&t.custom_s);
    if all > 0 && (entered || ui.clicked(id("st-set-custom"))) {
        t.start_seconds(all);
        t.typing = false;
    }
    line.child(action_pill(ui, id("st-set-custom"), "Set", false, all > 0))
}

fn parse_u64(s: &str) -> u64 {
    s.trim().parse::<u64>().unwrap_or(0)
}

fn clamp_digits(s: &mut String, max: u64) {
    if let Ok(n) = s.parse::<u64>() {
        if n > max {
            *s = max.to_string();
        }
    }
}

fn format_clock(total_secs: u64, force_hours: bool) -> String {
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if force_hours || h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_timer_counts_pauses_and_clears() {
        let mut st = SleepTimer::default();
        assert!(!st.is_active());
        st.start_minutes(15);
        assert!(st.is_running());
        assert!(st.badge().is_some());
        st.pause();
        assert!(!st.is_running());
        assert!(st.is_active());
        st.resume();
        assert!(st.is_running());
        st.clear();
        assert!(!st.is_active());
    }

    #[test]
    fn it_only_goes_quiet_at_the_very_end() {
        let mut st = SleepTimer::default();
        st.start_seconds(120);
        assert!(st.fading().is_none());
        st.start_seconds(15);
        assert!(st.fading().is_some_and(|part| (0.4..=0.5).contains(&part)));
        st.pause();
        assert!(st.fading().is_none());
    }

    #[test]
    fn sleep_timer_end_of_song_triggers_once() {
        let mut st = SleepTimer::default();
        st.start_end_of_song();
        assert!(st.is_end_of_song());
        assert!(st.take_end_of_song());
        assert!(!st.is_active());
        assert!(!st.take_end_of_song());
    }
}
