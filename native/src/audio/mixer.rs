// the studio mixer: buses with effects on them, described here and run by mochy's c++ engine in dsp/fx

use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::os::raw::c_char;
use std::sync::OnceLock;

extern "C" {
    fn hm_mix_begin();
    fn hm_mix_bus(id: i32, song_in: bool, focus: i32, sends: u32, master: bool);
    #[allow(clippy::too_many_arguments)]
    fn hm_mix_slot(bus: i32, uid: u64, kind: *const c_char, source: *const c_char, vars: *const c_char, revision: u32, values: *const f32, count: i32);
    fn hm_mix_commit(enabled: bool);
    fn hm_mix_bus_control(id: i32, gain_db: f32, pan: f32, mute: bool, solo: bool);
    fn hm_mix_send(from: i32, to: i32, level: f32);
    fn hm_mix_params(uid: u64, values: *const f32, count: i32);
    fn hm_mix_bypass(uid: u64, bypassed: bool);
    fn hm_mix_metering(on: bool);
    fn hm_mix_peaks(out: *mut f32);
    fn hm_mix_problem(uid: u64, out: *mut c_char, room: i32) -> i32;
    fn hm_mix_check_script(source: *const c_char, out: *mut c_char, room: i32) -> i32;
    fn hm_mix_builtins(out: *mut c_char, room: i32) -> i32;
}

// the master comes after the sixteen buses, as in dsp/fx/model.h
pub const MASTER: usize = 16;
pub const SCRIPT: &str = "mochy.liveprog";
// what part of the song a bus works on, by the engine's numbers
pub const FOCUSES: [(&str, i32); 5] = [("Everything", 0), ("Middle", 1), ("Sides", 2), ("Left", 3), ("Right", 4)];

#[derive(Clone, Debug, Deserialize)]
pub struct Knob {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub unit: String,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    // linear, by octave, whole numbers, a choice, or a switch
    #[serde(default)]
    pub scale: u8,
    #[serde(default)]
    pub choices: String,
}

impl Knob {
    pub fn choices(&self) -> Vec<&str> {
        self.choices.split('|').filter(|c| !c.is_empty()).collect()
    }

    pub fn clamp(&self, value: f32) -> f32 {
        let v = if value.is_finite() { value.clamp(self.min, self.max) } else { self.def };
        if self.scale >= 2 { v.round() } else { v }
    }

    fn by_octave(&self) -> bool {
        self.scale == 1 && self.min > 0.0
    }

    pub fn to_travel(&self, value: f32) -> f32 {
        let t = if self.by_octave() { (value / self.min).ln() / (self.max / self.min).ln() } else { (value - self.min) / (self.max - self.min) };
        t.clamp(0.0, 1.0)
    }

    pub fn at_travel(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        self.clamp(if self.by_octave() { self.min * (t * (self.max / self.min).ln()).exp() } else { self.min + t * (self.max - self.min) })
    }

    pub fn label(&self, value: f32) -> String {
        match self.scale {
            4 => crate::i18n::tr_str(if value > 0.5 { "On" } else { "Off" }).to_string(),
            3 => self.choices().get((value - self.min).round() as usize).map_or_else(String::new, |c| c.to_string()),
            _ if value.abs() >= 100.0 || self.scale == 2 => format!("{value:.0} {}", self.unit),
            _ if value.abs() >= 10.0 => format!("{value:.1} {}", self.unit),
            _ => format!("{value:.2} {}", self.unit),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct KindPreset {
    pub name: String,
    pub values: Vec<f32>,
}

// an effect the mixer can put on a bus
#[derive(Clone, Debug, Deserialize)]
pub struct Kind {
    pub key: String,
    pub name: String,
    #[serde(rename = "params")]
    pub knobs: Vec<Knob>,
    #[serde(default)]
    pub presets: Vec<KindPreset>,
}

// the effects that come with the engine, in its own words
pub fn kinds() -> &'static [Kind] {
    static KINDS: OnceLock<Vec<Kind>> = OnceLock::new();
    KINDS.get_or_init(|| serde_json::from_str(&read(|out, room| unsafe { hm_mix_builtins(out, room) })).unwrap_or_default())
}

fn read(ask: impl Fn(*mut c_char, i32) -> i32) -> String {
    let size = ask(std::ptr::null_mut(), 0).max(0) as usize;
    let mut bytes = vec![0u8; size];
    let got = ask(bytes.as_mut_ptr().cast(), size as i32).max(0) as usize;
    bytes.truncate(got);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn c(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Slot {
    pub uid: u64,
    pub kind: String,
    pub values: Vec<f32>,
    pub bypass: bool,
    // a custom effect's own code and name
    pub script: Option<String>,
    pub name: Option<String>,
    // goes up when a script without a live @slider part has to start over with its new knobs
    pub revision: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bus {
    pub id: usize,
    pub name: String,
    pub song_in: bool,
    pub focus: i32,
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    // how much of it goes on to the master
    pub send: f32,
    pub slots: Vec<Slot>,
}

impl Default for Bus {
    fn default() -> Self {
        Self { id: 0, name: String::new(), song_in: true, focus: 0, gain_db: 0.0, pan: 0.0, mute: false, solo: false, send: 1.0, slots: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mixer {
    pub enabled: bool,
    pub buses: Vec<Bus>,
    pub master: Bus,
    pub next_uid: u64,
}

impl Default for Mixer {
    fn default() -> Self {
        Self { enabled: false, buses: vec![Bus::default()], master: Bus { id: MASTER, song_in: false, ..Bus::default() }, next_uid: 1 }
    }
}

impl Mixer {
    pub fn all(&self) -> impl Iterator<Item = &Bus> {
        self.buses.iter().chain(std::iter::once(&self.master))
    }

    pub fn bus_mut(&mut self, id: usize) -> Option<&mut Bus> {
        if id == MASTER { Some(&mut self.master) } else { self.buses.iter_mut().find(|b| b.id == id) }
    }

    // the free place for another bus, none when all sixteen are taken
    pub fn free_bus(&self) -> Option<usize> {
        (0..MASTER).find(|id| self.buses.iter().all(|b| b.id != *id))
    }

    pub fn add_slot(&mut self, bus: usize, kind: &str, values: Vec<f32>, script: Option<(String, String)>) -> u64 {
        let uid = self.next_uid.max(1);
        self.next_uid = uid + 1;
        let (script, name) = script.map_or((None, None), |(name, source)| (Some(source), Some(name)));
        if let Some(bus) = self.bus_mut(bus) {
            bus.slots.push(Slot { uid, kind: kind.into(), values, script, name, ..Slot::default() });
        }
        uid
    }

    // what makes the engine build the mix again, as opposed to knobs and faders it follows live
    fn shape(&self) -> impl PartialEq + '_ {
        let bus = |b: &Bus| (b.id, b.song_in, b.focus, b.slots.iter().map(|s| (s.uid, s.kind.clone(), s.revision)).collect::<Vec<_>>());
        (self.enabled, self.buses.iter().map(bus).collect::<Vec<_>>(), bus(&self.master))
    }

    // hands the mix to the engine, all of it when its shape changed and only the knobs when it didn't
    pub fn apply(&self, last: Option<&Mixer>) {
        if last == Some(self) || (last.is_none() && !self.enabled) {
            return;
        }
        if last.is_none_or(|last| last.shape() != self.shape()) {
            unsafe { hm_mix_begin() };
            for bus in self.all() {
                let master = bus.id == MASTER;
                unsafe { hm_mix_bus(bus.id as i32, bus.song_in, bus.focus, if master { 0 } else { 1 << MASTER }, master) };
                for slot in &bus.slots {
                    let source = slot.script.as_deref().unwrap_or_default();
                    let vars: String = if slot.script.is_some() { script_knobs(source).iter().map(|k| format!("{}\n", k.id)).collect() } else { String::new() };
                    let (kind, source, vars) = (c(&slot.kind), c(source), c(&vars));
                    unsafe { hm_mix_slot(bus.id as i32, slot.uid, kind.as_ptr(), source.as_ptr(), vars.as_ptr(), slot.revision, slot.values.as_ptr(), slot.values.len() as i32) };
                }
            }
            unsafe { hm_mix_commit(self.enabled) };
        }
        for bus in self.all() {
            unsafe {
                hm_mix_bus_control(bus.id as i32, bus.gain_db.clamp(-60.0, 12.0), bus.pan.clamp(-1.0, 1.0), bus.mute, bus.solo);
                if bus.id != MASTER {
                    hm_mix_send(bus.id as i32, MASTER as i32, bus.send);
                }
            }
            for slot in &bus.slots {
                unsafe {
                    hm_mix_params(slot.uid, slot.values.as_ptr(), slot.values.len() as i32);
                    hm_mix_bypass(slot.uid, slot.bypass);
                }
            }
        }
    }
}

pub fn metering(on: bool) {
    unsafe { hm_mix_metering(on) };
}

// left and right peaks for every bus, the master last, then whether it clipped
pub fn peaks() -> [f32; (MASTER + 1) * 2 + 1] {
    let mut out = [0.0; (MASTER + 1) * 2 + 1];
    unsafe { hm_mix_peaks(out.as_mut_ptr()) };
    out
}

// why an effect isn't running, empty when it is
pub fn problem(uid: u64) -> String {
    read(|out, room| unsafe { hm_mix_problem(uid, out, room) })
}

// what's wrong with a custom effect's code, empty when it builds
pub fn check_script(source: &str) -> String {
    let source = c(source);
    read(|out, room| unsafe { hm_mix_check_script(source.as_ptr(), out, room) })
}

fn number(text: &str) -> Option<f32> {
    text.trim().parse().ok().filter(|v: &f32| v.is_finite())
}

fn word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

// one knob line, in jamesdsp's "dB:-8<-30,15,1>Volume" or jsfx's "slider1:gain=0<-24,24,0.1{A,B}>Gain" form
fn knob(line: &str) -> Option<Knob> {
    let (key, rest) = line.split_once(':')?;
    let (start, rest) = rest.split_once('<')?;
    let (range, name) = rest.split_once('>')?;
    let (variable, def) = start.split_once('=').unwrap_or((key, start));
    let (variable, def) = (variable.trim(), number(def)?);
    let (range, choices) = range.split_once('{').map_or((range, ""), |(range, choices)| (range, choices.trim_end().trim_end_matches('}')));
    let mut range = range.split(',').map(str::trim).filter(|part| !part.is_empty());
    let (min, max) = (number(range.next()?)?, number(range.next()?)?);
    let step = range.next().and_then(number);
    if !word(key.trim()) || !word(variable) || max <= min {
        return None;
    }
    let choices = choices.split(',').map(str::trim).filter(|c| !c.is_empty()).collect::<Vec<_>>().join("|");
    let scale = if !choices.is_empty() { 3 } else if step.is_some_and(|s| s >= 1.0 && s.fract() == 0.0) { 2 } else { 0 };
    // jsfx hides a slider whose name starts with a dash, though it still sets its variable
    let name = name.trim().trim_start_matches('-').trim();
    Some(Knob { id: variable.into(), name: if name.is_empty() { variable.into() } else { name.into() }, unit: String::new(), min, max, def: def.clamp(min, max), scale, choices })
}

// the knobs a script declares above its first @section
pub fn script_knobs(source: &str) -> Vec<Knob> {
    let mut knobs: Vec<Knob> = Vec::new();
    for found in source.lines().take_while(|line| !line.trim_start().starts_with('@')).filter_map(knob) {
        if knobs.iter().all(|k| k.id != found.id) {
            knobs.push(found);
        }
    }
    knobs
}

// whether a script follows its knobs while it runs, one that doesn't is started over when they move
pub fn script_is_live(source: &str) -> bool {
    source.lines().any(|line| line.trim_start().starts_with("@slider"))
}

pub fn script_name(source: &str) -> Option<String> {
    source.lines().find_map(|line| line.trim_start().strip_prefix("desc:")).map(|name| name.trim().to_string()).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIETER: &str = "desc: Quieter\ngain:0.5<0,1,0.01>Level\nslider2:mode=1<0,1,1{Soft,Hard}>-Mode\nbad:1<5,2>No\n@sample\nspl0 *= gain; spl1 *= gain;\n";

    #[test]
    fn a_scripts_knobs_are_read_in_both_styles() {
        let knobs = script_knobs(&format!("{QUIETER}late:1<0,2>Too late\n"));
        assert_eq!(knobs.iter().map(|k| (k.id.as_str(), k.name.as_str(), k.def)).collect::<Vec<_>>(), [("gain", "Level", 0.5), ("mode", "Mode", 1.0)]);
        assert_eq!(knobs[1].choices(), ["Soft", "Hard"]);
        assert_eq!(script_name(QUIETER).as_deref(), Some("Quieter"));
        assert!(!script_is_live(QUIETER));
    }

    #[test]
    fn a_knob_by_octave_goes_there_and_back() {
        let knob = Knob { id: "f".into(), name: "F".into(), unit: "Hz".into(), min: 20.0, max: 20_000.0, def: 1000.0, scale: 1, choices: String::new() };
        assert!((knob.at_travel(0.5) - 632.4).abs() < 1.0);
        assert!((knob.at_travel(knob.to_travel(440.0)) - 440.0).abs() < 0.1);
    }

    #[test]
    fn broken_code_says_what_is_wrong() {
        assert_eq!(check_script(QUIETER), "");
        assert!(!check_script("@sample\nspl0 = (;\n").is_empty());
    }

    // the engine's mix is one for the whole app, so everything about it is checked in one go
    #[test]
    fn effects_and_scripts_change_the_sound() {
        assert!(kinds().len() > 5 && kinds().iter().all(|k| !k.name.is_empty()));
        // the engine keeps an effect's knobs by its uid, so each needs one of its own
        for (kind, next_uid) in kinds().iter().zip(10..) {
            let mut mix = Mixer { enabled: true, next_uid, ..Mixer::default() };
            mix.add_slot(0, &kind.key, kind.knobs.iter().map(|k| k.def).collect(), None);
            let out = play(&mix);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() < 8.0), "{}", kind.key);
        }
        let mut mix = Mixer { enabled: true, ..Mixer::default() };
        mix.add_slot(0, SCRIPT, vec![0.5, 1.0], Some(("Quieter".into(), QUIETER.into())));
        let level = |out: &[f32]| out[out.len() / 2..].iter().map(|s| s * s).sum::<f32>().sqrt();
        let (quiet, plain) = (level(&play(&mix)), level(&play(&Mixer { enabled: true, ..Mixer::default() })));
        assert!((quiet / plain - 0.5).abs() < 0.05, "{quiet} {plain}");
        Mixer::default().apply(Some(&mix));
    }

    fn play(mix: &Mixer) -> Vec<f32> {
        let control = crate::audio::fx::FxControl::default();
        control.set(Default::default());
        let mut effects = crate::audio::fx::Effects::new(48_000);
        mix.apply(None);
        // the engine builds a new mix on its own thread
        std::thread::sleep(std::time::Duration::from_millis(150));
        let mut out: Vec<f32> = (0..48_000).flat_map(|i| [(i as f32 * 0.06).sin() * 0.4; 2]).collect();
        out.chunks_mut(960).for_each(|block| effects.process(&control, block, 2));
        out
    }
}
