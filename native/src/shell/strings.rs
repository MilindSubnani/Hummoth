// sound strings: every part of the sound on a string of its own, moving with the song and pulled to the right for more and to the left for less
// one page for the whole app, so whatever plays goes through what's set here

use super::settings::{action_pill, page_title};
use super::settings_prefs::{animations_enabled, build_eq_settings, pref_f32, pref_value, set_pref};
use super::Shell;
use crate::audio::eq::{Band, BandKind, EqSettings};
use crate::audio::fx::{FxSettings, Reverb};
use crate::gfx::{Color, Rect};
use crate::i18n::tr_str;
use crate::theme::{bold, font, ACCENT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, paint, row, text, text_raw, El, Painter, Ui};
use crate::widgets::{heading, hover, line, page_top, slider};
use mochy_core::library::AppSettings;
use serde_json::json;
use std::time::{Duration, Instant};

const COUNT: usize = 11;
// each from -1 to 1 with 0 leaving the song as it is, and echo and the extra volume from 0
type Pulled = [f32; COUNT];
const BASS: usize = 0;
const MIDDLE: usize = 1;
const TREBLE: usize = 2;
const VOICE: usize = 3;
const DRUMS: usize = 4;
const MUSIC: usize = 5;
const PITCH: usize = 6;
const SPEED: usize = 7;
const WIDTH: usize = 8;
const ECHO: usize = 9;
const LOUDER: usize = 10;

struct Kind {
    name: &'static str,
    about: &'static str,
    // how many waves it moves in, more for higher sounds, and how fast
    waves: f32,
    fast: f32,
    // how far one step goes
    step: f32,
}

const fn kind(name: &'static str, about: &'static str, waves: f32, fast: f32, step: f32) -> Kind {
    Kind { name, about, waves, fast, step }
}

const KINDS: [Kind; COUNT] = [
    kind("Bass", "The deep sound you feel", 2.0, 9.0, 1.0 / 12.0),
    kind("Middle", "The body and warmth", 4.0, 13.0, 1.0 / 12.0),
    kind("Treble", "The bright, sharp sound", 9.0, 19.0, 1.0 / 12.0),
    kind("Voice", "The singer", 5.0, 14.0, 0.05),
    kind("Drums", "The beat", 3.0, 22.0, 0.05),
    kind("Music", "All the other instruments", 6.0, 12.0, 0.05),
    kind("Pitch", "Higher or lower, at the same speed", 4.0, 11.0, 1.0 / 6.0),
    kind("Speed", "Faster or slower, at the same pitch", 3.0, 16.0, 0.05),
    kind("Width", "Close to you, or wide around you", 2.0, 8.0, 0.05),
    kind("Echo", "From dry to a big hall", 5.0, 7.0, 0.05),
    kind("Extra volume", "Louder than full, and still clean. Go easy on your ears", 3.0, 15.0, 0.05),
];
const GROUPS: [(&str, std::ops::Range<usize>); 5] = [("Volume", 10..11), ("Tone", 0..3), ("Parts", 3..6), ("Song", 6..8), ("Space", 8..10)];
// db at the end of a string
const REACH_DB: f32 = 12.0;

#[derive(Default)]
pub(crate) struct Strings {
    // the name that's held, to hear only that part or the song without that change
    alone: Option<usize>,
    // when the page was last on the screen, the song being taken apart for as long as it is
    seen: Option<Instant>,
    tapped: Option<(usize, f32)>,
    // what was last handed to the player
    given: Option<(Pulled, Option<usize>, bool, bool)>,
    moving: [f32; COUNT],
}

pub(super) fn read(settings: &AppSettings) -> Pulled {
    let kept: Vec<f32> = pref_value(settings, &["audioLab", "strings"]);
    let mut all: Pulled = std::array::from_fn(|i| kept.get(i).copied().filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-1.0, 1.0));
    // speed is the one the player's menu has always had
    all[SPEED] = pref_f32(settings, &["playback", "speed"], 1.0).clamp(0.5, 2.0).log2();
    (all[ECHO], all[LOUDER]) = (all[ECHO].max(0.0), all[LOUDER].max(0.0));
    all
}

fn write(settings: &mut AppSettings, all: &Pulled) {
    set_pref(settings, &["audioLab", "strings"], json!(all));
    set_pref(settings, &["playback", "speed"], json!(speed(all)));
}

fn speed(all: &Pulled) -> f32 {
    (2f32.powf(all[SPEED]) * 20.0).round() / 20.0
}

fn semitones(all: &Pulled) -> f32 {
    (all[PITCH] * 6.0).round()
}

// how loud the voice, drums, bass and music are, the last two on one string
fn parts(all: &Pulled) -> [f32; 4] {
    // down goes faster than up, since half as loud already sounds like a lot
    let gain = |v: f32| if v < 0.0 { (1.0 + v).powf(1.6) } else { 1.0 + v };
    [gain(all[VOICE]), gain(all[DRUMS]), gain(all[MUSIC]), gain(all[MUSIC])]
}

pub(super) fn bands(settings: &AppSettings) -> Vec<Band> {
    let all = read(settings);
    let ways = [(BASS, BandKind::LowShelf, 140.0, 0.71), (MIDDLE, BandKind::Peak, 900.0, 0.55), (TREBLE, BandKind::HighShelf, 4500.0, 0.71)];
    ways.into_iter().filter(|w| all[w.0] != 0.0).map(|(i, kind, freq, q)| Band { kind, freq, gain_db: all[i] * REACH_DB, q, enabled: true }).collect()
}

// everything but one tone turned far down
fn only(mut eq: EqSettings, tone: usize) -> EqSettings {
    let cut = |kind, freq| Band { kind, freq, gain_db: -24.0, q: 0.71, enabled: true };
    let (low, high) = (BandKind::LowShelf, BandKind::HighShelf);
    let cuts = match tone {
        BASS => vec![cut(high, 200.0), cut(high, 260.0)],
        MIDDLE => vec![cut(low, 320.0), cut(high, 2600.0), cut(high, 3200.0)],
        _ => vec![cut(low, 3800.0), cut(low, 4600.0)],
    };
    if !eq.enabled {
        eq = EqSettings { enabled: true, preamp_db: 0.0, bands: Vec::new() };
    }
    eq.bands.extend(cuts);
    eq
}

fn fx(mut fx: FxSettings, all: &Pulled) -> FxSettings {
    (fx.spread, fx.louder) = (all[WIDTH], all[LOUDER]);
    let e = all[ECHO];
    if e > 0.0 {
        fx.reverb = Reverb { enabled: true, preset: "custom".into(), mix: 0.12 + 0.48 * e, room_size: 0.5 + 0.43 * e, damping: 0.35, wet: 0.62, width: 1.0, pre_delay_ms: 10.0 + 25.0 * e, low_cut_hz: 180.0 };
    }
    fx
}

impl Shell {
    // hands the strings to the player whenever something about them changed, and before anything is heard
    pub(super) fn give_strings(&mut self, again: bool) {
        let mut all = read(&self.settings);
        let (dj, following, alone) = (self.dj.on(), self.together.following(), self.strings.alone);
        let given = Some((all, alone, dj, following));
        if self.strings.given == given && !again {
            return;
        }
        self.strings.given = given;
        // holding the name of one that isn't a part of the sound plays the song without it
        if let Some(i) = alone.filter(|i| *i >= PITCH) {
            all[i] = 0.0;
        }
        let eq = build_eq_settings(&self.settings);
        self.player.set_eq(match alone {
            Some(tone) if tone <= TREBLE => only(eq, tone),
            _ => eq,
        });
        self.player.set_fx(self.seated(fx(super::sound::fx_settings(&self.settings), &all)));
        let heard = match alone {
            Some(VOICE) => [true, false, false, false],
            Some(DRUMS) => [false, true, false, false],
            Some(MUSIC) => [false, false, true, true],
            _ => [true; 4],
        };
        // one that's turned off can still be heard by itself
        let loud = if (VOICE..=MUSIC).any(|i| alone == Some(i)) { [1.0; 4] } else { parts(&all) };
        self.player.touch().level(loud, heard);
        // the dj bends songs to each other, and a room's host sets the pace for everyone
        let rate = if dj { 1.0 } else { speed(&all) };
        if !following {
            self.player.set_playback_rate(rate);
        }
        // the speaker reads the song faster or slower, so its pitch is moved back by as much
        self.player.set_tune(if dj { 1.0 } else { 2f32.powf(semitones(&all) / 12.0) / if following { 1.0 } else { rate } });
    }

    // the voice, drums and music can only be turned once the song has been taken apart
    pub(super) fn strings_want_parts(&self) -> bool {
        self.strings_open() && self.playing() || read(&self.settings)[VOICE..=MUSIC].iter().any(|v| *v != 0.0)
    }

    pub(super) fn strings_open(&self) -> bool {
        self.strings.seen.is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    }

    pub(super) fn set_strings(&mut self, all: &Pulled) {
        write(&mut self.settings, all);
        self.backend.update_settings(self.settings.clone());
        self.give_strings(false);
    }

    pub fn open_strings_sample(&mut self) {
        write(&mut self.settings, &[0.5, 0.0, 0.25, 0.3, 0.0, -0.4, 0.0, 0.1375, 0.35, 0.2, 0.3]);
        self.strings.moving = [0.8, 0.5, 0.6, 0.7, 0.9, 0.5, 0.4, 0.5, 0.4, 0.5, 0.6];
    }
}

// runs whether anything is drawn or not
pub(super) fn tick(shell: &mut Shell) {
    if !shell.strings_open() {
        shell.strings.alone = None;
    }
    shell.give_strings(false);
}

fn said(i: usize, all: &Pulled) -> String {
    let v = all[i];
    match i {
        SPEED => format!("{}×", speed(all)),
        PITCH => format!("{:+.0}", semitones(all)).replace("+0", "0").replace("-0", "0"),
        ECHO => format!("{:.0}%", v * 100.0),
        LOUDER => format!("{:.0}%", 100.0 + v * 100.0),
        i if i <= TREBLE => format!("{:+.0}", v * REACH_DB).replace("+0", "0").replace("-0", "0"),
        VOICE | DRUMS | MUSIC if v <= -0.999 => tr_str("Off").to_string(),
        _ => format!("{:+.0}%", v * 100.0).replace("+0%", "0%").replace("-0%", "0%"),
    }
}

// how strongly each string moves with the song
fn moved(shell: &Shell) -> Pulled {
    if !shell.playing() {
        return [0.0; COUNT];
    }
    let [low, mid, high, all] = shell.player.theme_audio();
    let [voice, drums, bass, rest] = shell.player.touch().loud();
    [low, mid, high * 1.6, voice, drums, bass.max(rest), all * 0.7, all * 0.7, all * 0.6, all * 0.6, all * 0.9].map(|v| v.clamp(0.0, 1.0))
}

pub(super) fn page<'a>(shell: &mut Shell, ui: &mut Ui, back: crate::ui::Id) -> El<'a> {
    let mut all = read(&shell.settings);
    let was = all;
    shell.strings.seen = Some(Instant::now());
    // a mouse holds one from the moment it's down, and a finger once it has rested, so the page can still be scrolled by a name
    let was_held = shell.strings.alone.filter(|_| ui.input.touching);
    shell.strings.alone = (0..COUNT).find(|i| { let name = id_at("string-name", *i); ui.dragging(name) || ui.context_clicked(name) || was_held == Some(*i) });
    let still = !animations_enabled(&shell.settings);
    let to = moved(shell);
    let ease = 1.0 - (-ui.dt() * 14.0).exp();
    if shell.player.has_song() {
        for (now, to) in shell.strings.moving.iter_mut().zip(to) {
            *now += (to - *now) * ease;
        }
    }
    if !still && shell.strings.moving.iter().any(|m| *m > 0.01) {
        ui.keep_moving();
    }
    let reset = id("strings-reset");
    if ui.clicked(reset) {
        all = [0.0; COUNT];
    }
    let reset = action_pill(ui, reset, "Reset all", false, false);
    let mut out = col().w_full()
        .child(page_top(ui, back, vec![reset]))
        .child(page_title("Sound strings"))
        .child(text("Slide right for more and left for less. Hold a name to hear only that part.", font(16.0, TEXT_SECONDARY).line_height(1.4)));
    let apart = shell.player.taken_apart();
    for (group, range) in GROUPS {
        let note = match group {
            "Parts" if shell.playing() && !apart => "Getting this song ready…",
            "Song" if shell.dj.on() => "These wait until the DJ is done.",
            _ => "",
        };
        out = out.child(row().w_full().margin(28.0, 0.0, 2.0, 0.0).justify_between().align_center().child(heading(group)).child(text(note, font(14.0, TEXT_SECONDARY).lines(1))));
        for i in range {
            let el = string(shell, ui, i, &mut all, still);
            out = out.child(el);
        }
    }
    if all != was {
        shell.set_strings(&all);
    }
    out
}

fn string<'a>(shell: &mut Shell, ui: &mut Ui, i: usize, all: &mut Pulled, still: bool) -> El<'a> {
    let k = &KINDS[i];
    let (me, name) = (id_at("string", i), id_at("string-name", i));
    let least = if i >= ECHO { 0.0 } else { -1.0 };
    let (_, pulled) = slider(ui, me, all[i], least, 1.0, if i == SPEED { 0.0 } else { k.step });
    if let Some(v) = pulled {
        // the middle holds on a little, so the song's own sound is easy to find again
        all[i] = if v.abs() < 0.045 { 0.0 } else { v };
        if i == SPEED {
            all[i] = speed(all).log2();
        }
    }
    if ui.clicked(me) {
        let now = ui.time();
        if shell.strings.tapped.take_if(|(which, at)| *which == i && now - *at < 0.4).is_some() {
            all[i] = 0.0;
        } else {
            shell.strings.tapped = Some((i, now));
        }
    }
    let (value, words) = (all[i], said(i, all));
    let (held, alone) = (ui.dragging(me), shell.strings.alone == Some(i));
    let grown = ui.flag(crate::ui::sub(me, 3), held, 0.18);
    let lit = ui.flag(crate::ui::sub(name, 3), alone, 0.18).max(hover(ui, name) * 0.35);
    let set = ui.flag(crate::ui::sub(me, 4), value != 0.0, 0.2);
    let (shake, time) = (if still { 0.0 } else { shell.strings.moving[i] }, ui.time());
    let start = (0.0 - least) / (1.0 - least);
    let at = (value - least) / (1.0 - least);
    let label = col().id(name).says(format!("{}: {}", tr_str(k.name), tr_str("hold to hear only this"))).grow(1.0).w(0.0).pad(12.0, 0.0, 2.0, 0.0).child(text(k.name, bold(17.0, TEXT.lerp(ACCENT, lit)))).child(text(k.about, font(14.0, TEXT_SECONDARY)));
    let head = row().w_full().align_center().child(label).child(text_raw(words.clone(), bold(16.0, TEXT_SECONDARY.lerp(ACCENT, set))).no_shrink());
    let pull = div().id(me).says(format!("{}, {words}", tr_str(k.name))).w_full().h(52.0).no_shrink()
        .child(paint(move |p: &mut Painter<'_>, r: Rect| draw(p, r, k, (start, at), (shake, time), grown)).absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    col().w_full().no_shrink().child(head).child(pull).child(line())
}

fn draw(p: &mut Painter<'_>, r: Rect, k: &Kind, (start, at): (f32, f32), (shake, time): (f32, f32), grown: f32) {
    let (from, to, y) = (r.x + 12.0, r.right() - 12.0, r.y + r.h * 0.5);
    let x_of = |u: f32| from + (to - from) * u;
    // it's held at both ends and where the bead sits, and swings in between
    let swing = |u: f32| {
        let pinned = (std::f32::consts::PI * u).sin() * ((u - at).abs() * 9.0).min(1.0);
        y + pinned * shake * 13.0 * (std::f32::consts::PI * k.waves * u).sin() * (time * k.fast).sin()
    };
    let line_of = |a: f32, b: f32| -> Vec<(f32, f32)> { (0..=48).map(|n| a + (b - a) * n as f32 / 48.0).map(|u| (x_of(u), swing(u))).collect() };
    p.scene.fill(Rect::new(x_of(start) - 1.0, y - 11.0, 2.0, 22.0), 1.0, LINE.with_alpha(0.35));
    let look = super::moth::colours(p.scene);
    let (a, b) = (start.min(at), start.max(at));
    p.scene.path(&line_of(0.0, 1.0), 1.6, look.ink.with_alpha(0.32));
    if b - a > 0.002 {
        p.scene.path(&line_of(a, b), 3.0, look.figure);
    }
    let knob = 11.0 + 2.5 * grown;
    let bead = Rect::new(x_of(at) - knob, y - knob, knob * 2.0, knob * 2.0);
    p.scene.soft(bead.translate(0.0, 4.0), knob, 7.0, Color::BLACK.with_alpha(0.45));
    p.scene.fill(bead, knob, TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_string_does_its_own_thing_and_nothing_at_rest() {
        let mut s = AppSettings::default();
        assert!(read(&s) == [0.0; COUNT] && bands(&s).is_empty() && !build_eq_settings(&s).enabled);
        assert!(parts(&[0.0; COUNT]) == [1.0; 4] && fx(FxSettings::default(), &[0.0; COUNT]) == FxSettings::default());
        let mut all = [0.0; COUNT];
        (all[BASS], all[TREBLE], all[SPEED], all[PITCH], all[VOICE], all[ECHO]) = (0.5, -0.5, speed(&{ let mut a = [0.0; COUNT]; a[SPEED] = 0.32; a }).log2(), 0.5, -1.0, 0.4);
        write(&mut s, &all);
        let back = read(&s);
        assert!(back.iter().zip(&all).all(|(a, b)| (a - b).abs() < 1e-4), "{back:?}");
        assert!(speed(&back) == 1.25 && semitones(&back) == 3.0 && parts(&back) == [0.0, 1.0, 1.0, 1.0]);
        // bass up and treble down, and never louder than the song could go
        let eq = build_eq_settings(&s);
        let at = |eq: &EqSettings, hz| crate::audio::eq::curve_db(eq, hz, 48_000.0);
        assert!(at(&eq, 40.0) - at(&eq, 900.0) > 4.5 && at(&eq, 900.0) - at(&eq, 12_000.0) > 4.5);
        assert!([30.0, 100.0, 1000.0, 10_000.0].iter().all(|hz| at(&eq, *hz) < 0.3));
        assert!(fx(FxSettings::default(), &back).reverb.enabled && said(LOUDER, &back) == "100%");
        // one alone is far louder than the others
        for (tone, own) in [(BASS, 60.0), (MIDDLE, 1000.0), (TREBLE, 11_000.0)] {
            let eq = only(build_eq_settings(&AppSettings::default()), tone);
            assert!([60.0, 1000.0, 11_000.0].iter().filter(|hz| **hz != own).all(|hz| at(&eq, own) - at(&eq, *hz) > 18.0), "{}", KINDS[tone].name);
        }
        // what a broken file says is put right
        set_pref(&mut s, &["audioLab", "strings"], json!([9.0, "x"]));
        assert_eq!(read(&s)[..3], [0.0; 3]);
        assert_eq!((said(BASS, &[0.0; COUNT]), said(SPEED, &back), said(VOICE, &back), said(PITCH, &back)), ("0".into(), "1.25×".into(), "Off".into(), "+3".into()));
    }
}
