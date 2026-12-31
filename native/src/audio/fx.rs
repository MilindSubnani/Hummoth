// the effects after the equalizer: the mixer and the 3d room run mochy's c++ engine in dsp, reverb and 8d are small enough to live here

use crate::dj::deck::limit;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

extern "C" {
    fn hm_mixer_new(rate: i32) -> *mut c_void;
    fn hm_mixer_free(engine: *mut c_void);
    fn hm_mixer_process(engine: *mut c_void, io: *mut f32, frames: i32) -> bool;
    fn hm_mixer_reset(engine: *mut c_void);
    fn hm_room_load(data: *const u8, size: usize) -> bool;
    fn hm_room_new(rate: i32) -> *mut c_void;
    fn hm_room_free(engine: *mut c_void);
    #[cfg(test)]
    fn hm_room_param_count() -> i32;
    fn hm_room_params(engine: *mut c_void, values: *const f32, count: i32);
    fn hm_room_process(engine: *mut c_void, io: *mut f32, frames: i32) -> bool;
    fn hm_room_clear(engine: *mut c_void);
}

// a room to sing in, every value 0 to 1 except the two in real units
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reverb {
    pub enabled: bool,
    pub preset: String,
    pub mix: f32,
    pub room_size: f32,
    pub damping: f32,
    pub wet: f32,
    pub width: f32,
    pub pre_delay_ms: f32,
    pub low_cut_hz: f32,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::preset("room")
    }
}

// id, name, mix, room size, damping, wet, width, pre-delay, low cut
#[allow(clippy::type_complexity)]
pub const REVERBS: [(&str, &str, [f32; 7]); 8] = [
    ("room", "Room", [0.5, 0.55, 0.45, 0.6, 1.0, 12.0, 180.0]),
    ("studio", "Studio", [0.4, 0.3, 0.65, 0.45, 0.8, 5.0, 250.0]),
    ("bathroom", "Bathroom", [0.5, 0.42, 0.05, 0.7, 0.6, 2.0, 120.0]),
    ("plate", "Plate", [0.45, 0.65, 0.1, 0.55, 1.0, 0.0, 300.0]),
    ("hall", "Hall", [0.5, 0.78, 0.35, 0.6, 1.0, 25.0, 150.0]),
    ("cathedral", "Cathedral", [0.55, 0.95, 0.2, 0.7, 1.0, 40.0, 120.0]),
    ("stadium", "Stadium", [0.6, 0.9, 0.5, 0.65, 1.0, 60.0, 200.0]),
    ("dream", "Dreamy", [0.7, 0.93, 0.6, 0.85, 1.0, 30.0, 300.0]),
];

impl Reverb {
    pub fn preset(id: &str) -> Self {
        let (id, _, v) = REVERBS.iter().find(|p| p.0 == id).unwrap_or(&REVERBS[0]);
        Self { enabled: false, preset: id.to_string(), mix: v[0], room_size: v[1], damping: v[2], wet: v[3], width: v[4], pre_delay_ms: v[5], low_cut_hz: v[6] }
    }
}

// the song circling your head
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EightD {
    pub enabled: bool,
    pub speed: f32,
    pub depth: f32,
}

impl Default for EightD {
    fn default() -> Self {
        Self { enabled: false, speed: 0.15, depth: 0.85 }
    }
}

// one part of the song in the room, x and z run -1 to 1 from wall to wall with z ahead of you, y is 0 at the floor and 1 at the ceiling
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub level_db: f32,
    pub muted: bool,
}

// in the c++ engine's order
pub const PARTS: [&str; 6] = ["Vocals", "Middle", "Left", "Right", "Echoes", "Bass"];
// each kind can be in the engine's room four times, and here each is in once
const COPIES: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Room {
    pub enabled: bool,
    pub preset: String,
    pub parts: Vec<Placed>,
    // where you are, in the same terms as a part
    pub listener: [f32; 3],
    // 0 a small studio, 1 a concert hall
    pub size: f32,
    // soft, wood or concrete
    pub walls: usize,
    pub amount: f32,
    pub width: f32,
    pub level_db: f32,
    // played on speakers, where sound made for two ears doesn't work
    pub speakers: bool,
}

pub struct RoomPreset {
    pub id: &'static str,
    pub name: &'static str,
    parts: [[f32; 3]; 6],
    listener: [f32; 3],
    size: f32,
    walls: usize,
    amount: f32,
    width: f32,
}

pub const ROOMS: [RoomPreset; 6] = [
    RoomPreset { id: "studio", name: "Studio", parts: [[0.0, 0.42, 0.45], [0.0, 0.4, 0.52], [-0.62, 0.4, 0.42], [0.62, 0.4, 0.42], [0.0, 0.75, -0.7], [0.0, 0.06, 0.55]], listener: [0.0, 0.39, -0.2], size: 0.18, walls: 1, amount: 0.35, width: 0.6 },
    RoomPreset { id: "living", name: "Living room", parts: [[0.0, 0.38, 0.6], [0.0, 0.3, 0.7], [-0.8, 0.36, 0.6], [0.8, 0.36, 0.6], [0.0, 0.6, -0.85], [-0.85, 0.05, 0.85]], listener: [0.0, 0.35, -0.15], size: 0.3, walls: 0, amount: 0.45, width: 0.9 },
    RoomPreset { id: "front_row", name: "Front row", parts: [[0.0, 0.3, 0.55], [0.0, 0.25, 0.75], [-0.45, 0.28, 0.6], [0.45, 0.28, 0.6], [0.0, 0.6, -0.8], [0.6, 0.04, 0.7]], listener: [0.0, 0.21, -0.3], size: 0.6, walls: 1, amount: 0.55, width: 1.0 },
    RoomPreset { id: "on_stage", name: "On stage", parts: [[0.0, 0.3, 0.25], [0.0, 0.25, -0.45], [-0.7, 0.28, 0.05], [0.7, 0.28, 0.05], [0.0, 0.5, 0.9], [0.0, 0.04, -0.5]], listener: [0.0, 0.27, 0.0], size: 0.45, walls: 1, amount: 0.4, width: 1.0 },
    RoomPreset { id: "around", name: "All around", parts: [[0.0, 0.38, 0.5], [0.0, 0.9, 0.1], [-0.75, 0.38, -0.35], [0.75, 0.38, -0.35], [0.0, 0.85, -0.6], [0.0, 0.05, 0.6]], listener: [0.0, 0.35, 0.0], size: 0.3, walls: 0, amount: 0.4, width: 0.8 },
    RoomPreset { id: "hall", name: "Concert hall", parts: [[0.0, 0.2, 0.55], [0.0, 0.18, 0.7], [-0.4, 0.2, 0.6], [0.4, 0.2, 0.6], [0.0, 0.6, -0.2], [0.0, 0.02, 0.6]], listener: [0.0, 0.15, -0.35], size: 0.9, walls: 2, amount: 0.7, width: 1.0 },
];

impl Default for Room {
    fn default() -> Self {
        Self::preset("studio")
    }
}

impl Room {
    pub fn preset(id: &str) -> Self {
        let p = ROOMS.iter().find(|p| p.id == id).unwrap_or(&ROOMS[0]);
        let parts = p.parts.iter().map(|at| Placed { x: at[0], y: at[1], z: at[2], ..Placed::default() }).collect();
        Self { enabled: false, preset: p.id.into(), parts, listener: p.listener, size: p.size, walls: p.walls, amount: p.amount, width: p.width, level_db: 0.0, speakers: false }
    }

    // the numbers the engine reads, in the order of dsp/stage/engine.h
    fn params(&self) -> Vec<f32> {
        let width = 3.5 * (22.0f32 / 3.5).powf(self.size.clamp(0.0, 1.0));
        let (depth, height) = (width * 1.3, 2.6 + 6.4 * self.size.clamp(0.0, 1.0).powf(1.5));
        let (absorption, damping) = [(0.45, 0.7), (0.22, 0.45), (0.08, 0.15)][self.walls.min(2)];
        let at = |p: [f32; 3]| [p[0].clamp(-1.0, 1.0) * width / 2.0, p[1].clamp(0.0, 1.0) * height, p[2].clamp(-1.0, 1.0) * depth / 2.0];
        let gain = |db: f32| 10f32.powf(db.clamp(-40.0, 12.0) / 20.0);
        let me = at(self.listener);
        let mut values = vec![1.0, if self.speakers { 1.0 } else { 0.0 }, width, depth, height, absorption, damping, self.amount.clamp(0.0, 1.0), me[0], me[1], me[2], 0.0, gain(self.level_db)];
        for part in 0..PARTS.len() {
            let placed = self.parts.get(part).cloned().unwrap_or_default();
            for copy in 0..COPIES {
                let spot = at([placed.x, placed.y, placed.z]);
                let loud = if copy > 0 || placed.muted || part >= self.parts.len() { 0.0 } else { gain(placed.level_db) };
                values.extend([spot[0], spot[1], spot[2], loud, self.width.clamp(0.0, 1.0)]);
            }
        }
        values
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FxSettings {
    pub reverb: Reverb,
    pub eight_d: EightD,
    pub room: Room,
    // how far apart left and right are, 0 as the song was made, -1 both the same, 1 twice as far
    pub spread: f32,
    // how much louder than full it plays, 0 for not at all and 1 for twice as loud a signal
    pub louder: f32,
}

// the ui writes settings, and the speaker's callback picks them up the way the equalizer does
#[derive(Default)]
pub struct FxControl {
    version: AtomicU32,
    settings: Mutex<(FxSettings, Vec<f32>)>,
}

impl FxControl {
    pub fn set(&self, settings: FxSettings) {
        if settings.room.enabled {
            // the ears' measurements are read once, the first time the room is wanted
            static EARS: std::sync::Once = std::sync::Once::new();
            EARS.call_once(|| {
                let data = include_bytes!("../../dsp/stage/hrtf.bin");
                unsafe { hm_room_load(data.as_ptr(), data.len()) };
            });
        }
        let params = settings.room.params();
        if let Ok(mut held) = self.settings.lock() {
            if held.0 != settings || held.1.is_empty() {
                *held = (settings, params);
                self.version.fetch_add(1, Ordering::Release);
            }
        }
    }
}

struct Comb {
    line: Vec<f32>,
    at: usize,
    store: f32,
}

impl Comb {
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.line[self.at];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.line[self.at] = input + self.store * feedback;
        self.at = (self.at + 1) % self.line.len();
        out
    }
}

struct Allpass {
    line: Vec<f32>,
    at: usize,
}

impl Allpass {
    fn process(&mut self, input: f32) -> f32 {
        let held = self.line[self.at];
        self.line[self.at] = input + held * 0.5;
        self.at = (self.at + 1) % self.line.len();
        held - input
    }
}

// a freeverb style room, eight damped combs into four allpasses a side, with a pre-delay and a low cut going in so the bass stays dry
struct ReverbUnit {
    rate: f32,
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    delay: Vec<f32>,
    delay_at: usize,
    cut: (f32, f32),
    // glide toward the settings so nothing clicks: how far on, the wet's two mixes, and the blend
    amount: f32,
    now: [f32; 3],
    empty: bool,
}

impl ReverbUnit {
    fn new(rate: f32) -> Self {
        // jezar's tunings, in samples at 44.1 khz, the right side a little longer for width
        let k = rate / 44_100.0;
        let size = |n: usize, side: usize| (((n + side * 23) as f32 * k).round() as usize).max(1);
        let combs = |side| [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617].map(|n| Comb { line: vec![0.0; size(n, side)], at: 0, store: 0.0 }).into_iter().collect();
        let allpasses = |side| [556, 441, 341, 225].map(|n| Allpass { line: vec![0.0; size(n, side)], at: 0 }).into_iter().collect();
        Self { rate, combs: [combs(0), combs(1)], allpasses: [allpasses(0), allpasses(1)], delay: vec![0.0; (rate * 0.15) as usize + 2], delay_at: 0, cut: (0.0, 0.0), amount: 0.0, now: [0.0; 3], empty: true }
    }

    fn clear(&mut self) {
        for side in 0..2 {
            for comb in &mut self.combs[side] {
                comb.line.fill(0.0);
                comb.store = 0.0;
            }
            self.allpasses[side].iter_mut().for_each(|a| a.line.fill(0.0));
        }
        self.delay.fill(0.0);
        self.cut = (0.0, 0.0);
        self.empty = true;
    }

    fn process(&mut self, p: &Reverb, stereo: &mut [f32]) {
        let target = if p.enabled { 1.0 } else { 0.0 };
        if target == 0.0 && self.amount == 0.0 {
            if !self.empty {
                self.clear();
            }
            return;
        }
        self.empty = false;
        let feedback = p.room_size.clamp(0.0, 1.0) * 0.28 + 0.7;
        let damp = p.damping.clamp(0.0, 1.0) * 0.4;
        let behind = ((p.pre_delay_ms.clamp(0.0, 150.0) / 1000.0 * self.rate) as usize).min(self.delay.len() - 1);
        let cut = (-std::f32::consts::TAU * p.low_cut_hz.clamp(10.0, 2000.0) / self.rate).exp();
        let (width, wet) = (p.width.clamp(0.0, 1.0), p.wet.clamp(0.0, 1.0) * 3.0);
        let targets = [wet * (width / 2.0 + 0.5), wet * (1.0 - width) / 2.0, p.mix.clamp(0.0, 1.0)];
        let step = 1.0 / (stereo.len() / 2).max(1) as f32;
        let glide: Vec<f32> = targets.iter().zip(self.now).map(|(to, from)| (to - from) * step).collect();
        let toggle = 1.0 / (self.rate * 0.15);
        for frame in stereo.chunks_exact_mut(2) {
            self.amount = if target > self.amount { (self.amount + toggle).min(target) } else { (self.amount - toggle).max(target) };
            for (now, glide) in self.now.iter_mut().zip(&glide) {
                *now += glide;
            }
            self.delay[self.delay_at] = (frame[0] + frame[1]) * 0.015;
            let delayed = self.delay[(self.delay_at + self.delay.len() - behind) % self.delay.len()];
            self.delay_at = (self.delay_at + 1) % self.delay.len();
            self.cut.0 = cut * (self.cut.0 + delayed - self.cut.1);
            self.cut.1 = delayed;
            // the tiny offset keeps a dying tail from turning into denormals, which are slow
            let input = self.cut.0 + 1e-18;
            let mut side = [0.0f32; 2];
            for (i, out) in side.iter_mut().enumerate() {
                *out = self.combs[i].iter_mut().map(|c| c.process(input, feedback, damp)).sum();
                *out = self.allpasses[i].iter_mut().fold(*out, |x, a| a.process(x));
            }
            let blend = self.amount * self.now[2];
            frame[0] += (side[0] * self.now[0] + side[1] * self.now[1]) * blend;
            frame[1] += (side[1] * self.now[0] + side[0] * self.now[1]) * blend;
        }
        self.now = targets;
    }
}

// everything after the equalizer, living in the speaker's callback and only ever used there
pub struct Effects {
    rate: f32,
    seen: u32,
    settings: FxSettings,
    room_params: Vec<f32>,
    mixer: *mut c_void,
    room: *mut c_void,
    // how much longer the room runs after it's switched off, so it can fade back to the plain song
    room_left: usize,
    reverb: ReverbUnit,
    phase: f64,
    circling: f32,
    spread: f32,
    louder: Louder,
    // the song as plain stereo, whatever shape the speaker wants it in
    stereo: Vec<f32>,
}

// the engines are only touched from the callback that owns this
unsafe impl Send for Effects {}

impl Effects {
    pub fn new(rate: u32) -> Self {
        let (mixer, room) = unsafe { (hm_mixer_new(rate as i32), hm_room_new(rate as i32)) };
        Self { rate: rate as f32, seen: u32::MAX, settings: FxSettings::default(), room_params: Vec::new(), mixer, room, room_left: 0, reverb: ReverbUnit::new(rate as f32), phase: 0.0, circling: 0.0, spread: 0.0, louder: Louder::new(rate as f32), stereo: Vec::with_capacity(16_384) }
    }

    fn refresh(&mut self, control: &FxControl) {
        let version = control.version.load(Ordering::Acquire);
        if version == self.seen {
            return;
        }
        let Ok(held) = control.settings.try_lock() else { return };
        self.seen = version;
        if held.1.is_empty() {
            return;
        }
        if self.settings.room.enabled && !held.0.room.enabled {
            self.room_left = (self.rate * 0.5) as usize;
        }
        self.settings.clone_from(&held.0);
        self.room_params.clone_from(&held.1);
        if !self.settings.room.enabled {
            self.room_params[0] = 0.0;
        }
        unsafe { hm_room_params(self.room, self.room_params.as_ptr(), self.room_params.len() as i32) };
    }

    // a seek or a new song picked by hand: tails belong to music that isn't playing any more
    pub fn reset(&mut self) {
        self.reverb.clear();
        unsafe {
            hm_mixer_reset(self.mixer);
            hm_room_clear(self.room);
        }
    }

    pub fn process(&mut self, control: &FxControl, buffer: &mut [f32], channels: usize) {
        self.refresh(control);
        let frames = buffer.len() / channels.max(1);
        if frames == 0 {
            return;
        }
        self.stereo.clear();
        for frame in buffer.chunks_exact(channels) {
            self.stereo.extend([frame[0], *frame.get(1).unwrap_or(&frame[0])]);
        }
        let mut changed = unsafe { hm_mixer_process(self.mixer, self.stereo.as_mut_ptr(), frames as i32) };
        changed |= self.widen();
        changed |= self.circle();
        if self.settings.reverb.enabled || self.reverb.amount > 0.0 {
            changed = true;
        }
        self.reverb.process(&self.settings.reverb, &mut self.stereo);
        if self.settings.room.enabled || self.room_left > 0 {
            self.room_left = self.room_left.saturating_sub(frames);
            unsafe { hm_room_process(self.room, self.stereo.as_mut_ptr(), frames as i32) };
            changed = true;
        }
        changed |= self.louder.process(1.0 + self.settings.louder.clamp(0.0, 1.0), &mut self.stereo);
        if !changed {
            return;
        }
        for (frame, out) in buffer.chunks_exact_mut(channels).zip(self.stereo.chunks_exact(2)) {
            if channels == 1 {
                frame[0] = (out[0] + out[1]) * 0.5;
            } else {
                frame[..2].copy_from_slice(out);
            }
        }
    }

    // what differs between left and right turned up or down, and what they share left alone
    fn widen(&mut self) -> bool {
        let to = self.settings.spread.clamp(-1.0, 1.0);
        if to == 0.0 && self.spread == 0.0 {
            return false;
        }
        let step = 1.0 / (self.rate * 0.05);
        for frame in self.stereo.chunks_exact_mut(2) {
            self.spread += (to - self.spread).clamp(-step, step);
            let (mid, side) = ((frame[0] + frame[1]) * 0.5, (frame[0] - frame[1]) * 0.5 * (1.0 + self.spread));
            (frame[0], frame[1]) = (limit(mid + side), limit(mid - side));
        }
        true
    }

    // the song panned slowly from one ear to the other and back
    fn circle(&mut self) -> bool {
        let EightD { enabled, speed, depth } = self.settings.eight_d;
        let target = if enabled { 1.0 } else { 0.0 };
        if self.circling == 0.0 && !enabled {
            return false;
        }
        let step = 1.0 / (self.rate * 0.01);
        let turn = std::f64::consts::TAU * f64::from(speed.clamp(0.05, 0.5)) / f64::from(self.rate);
        for frame in self.stereo.chunks_exact_mut(2) {
            self.circling = if target > self.circling { (self.circling + step).min(1.0) } else { (self.circling - step).max(0.0) };
            let pan = self.phase.sin() as f32 * depth.clamp(0.0, 1.0);
            let (right, left) = ((pan + 1.0) * std::f32::consts::FRAC_PI_4).sin_cos();
            frame[0] += (frame[0] * left - frame[0]) * self.circling;
            frame[1] += (frame[1] * right - frame[1]) * self.circling;
            self.phase = (self.phase + turn) % std::f64::consts::TAU;
        }
        true
    }
}

// how far ahead it looks for a peak, and the loudest it lets through
const AHEAD_SECS: f32 = 0.005;
const CEILING: f32 = 0.97;

// louder than full without a crackle: it sees every peak coming and has eased the sound down by the time it's there, both sides alike so nothing moves
struct Louder {
    gain: f32,
    // how much of the sound goes through it, so it comes and goes without a click
    on: f32,
    ahead: usize,
    rate: f32,
    held: VecDeque<[f32; 2]>,
    // the least each coming moment allows, least first
    least: VecDeque<(u64, f32)>,
    // what was allowed over the last moments, and their sum, which is the slope down to a peak
    eased: VecDeque<f32>,
    sum: f64,
    let_go: f32,
    n: u64,
}

impl Louder {
    fn new(rate: f32) -> Self {
        let ahead = (rate * AHEAD_SECS) as usize;
        let room = ahead + 2;
        let mut new = Self { gain: 1.0, on: 0.0, ahead, rate, held: VecDeque::with_capacity(room), least: VecDeque::with_capacity(room), eased: VecDeque::with_capacity(room), sum: 0.0, let_go: 1.0, n: 0 };
        new.rest();
        new
    }

    fn rest(&mut self) {
        self.held.clear();
        self.held.resize(self.ahead, [0.0; 2]);
        self.least.clear();
        self.eased.clear();
        self.eased.resize(self.ahead + 1, 1.0);
        (self.sum, self.let_go, self.n) = ((self.ahead + 1) as f64, 1.0, 0);
    }

    fn process(&mut self, to: f32, stereo: &mut [f32]) -> bool {
        if to <= 1.0 && self.on == 0.0 {
            return false;
        }
        let (step, back) = (1.0 / (self.rate * 0.04), 1.0 - (-1.0 / (self.rate * 0.16)).exp());
        for frame in stereo.chunks_exact_mut(2) {
            self.gain += (to - self.gain).clamp(-step, step);
            let wanted = if to > 1.0 || self.gain > 1.0 { 1.0 } else { 0.0 };
            self.on = (self.on + (wanted - self.on).clamp(-step, step)).clamp(0.0, 1.0);
            let loud = [frame[0] * self.gain, frame[1] * self.gain];
            let allowed = (CEILING / loud[0].abs().max(loud[1].abs()).max(1e-6)).min(1.0);
            while self.least.back().is_some_and(|l| l.1 >= allowed) {
                self.least.pop_back();
            }
            self.least.push_back((self.n, allowed));
            while self.least.front().is_some_and(|l| l.0 + self.ahead as u64 + 1 <= self.n) {
                self.least.pop_front();
            }
            let least = self.least.front().map_or(1.0, |l| l.1);
            self.let_go = if least < self.let_go { least } else { self.let_go + (least - self.let_go) * back };
            self.sum += f64::from(self.let_go) - f64::from(self.eased.pop_front().unwrap_or(1.0));
            self.eased.push_back(self.let_go);
            self.held.push_back(loud);
            let out = self.held.pop_front().unwrap_or_default();
            let down = (self.sum / (self.ahead + 1) as f64) as f32;
            for side in 0..2 {
                frame[side] += ((out[side] * down).clamp(-1.0, 1.0) - frame[side]) * self.on;
            }
            self.n += 1;
        }
        if self.on == 0.0 {
            self.rest();
        }
        true
    }
}

impl Drop for Effects {
    fn drop(&mut self) {
        unsafe {
            hm_mixer_free(self.mixer);
            hm_room_free(self.room);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|i| [(i as f32 * 0.06).sin() * 0.4; 2]).collect()
    }

    fn run(settings: FxSettings, input: &[f32], channels: usize) -> Vec<f32> {
        let control = FxControl::default();
        control.set(settings);
        let mut effects = Effects::new(48_000);
        let mut out = input.to_vec();
        for block in out.chunks_mut(480 * channels) {
            effects.process(&control, block, channels);
        }
        out
    }

    #[test]
    fn the_room_takes_as_many_numbers_as_the_engine_reads() {
        assert_eq!(Room::default().params().len(), unsafe { hm_room_param_count() } as usize);
    }

    #[test]
    fn with_everything_off_the_song_comes_through_untouched() {
        let song = tone(4800);
        assert_eq!(run(FxSettings::default(), &song, 2), song);
    }

    #[test]
    fn reverb_rings_on_after_the_sound_stops() {
        let mut song = tone(9600);
        song.resize(48_000, 0.0);
        let mut settings = FxSettings::default();
        settings.reverb.enabled = true;
        let out = run(settings, &song, 2);
        assert!(out[20_000..24_000].iter().any(|s| s.abs() > 1e-4));
        assert!(out.iter().all(|s| s.is_finite() && s.abs() < 1.5));
    }

    #[test]
    fn a_vocal_moved_to_the_left_is_louder_in_the_left_ear() {
        let song = tone(48_000);
        let mut settings = FxSettings::default();
        settings.room.enabled = true;
        for part in &mut settings.room.parts {
            (part.x, part.z) = (-0.9, 0.0);
        }
        settings.room.listener = [0.5, 0.4, 0.0];
        let out = run(settings, &song, 2);
        let level = |side: usize| out[48_000..].chunks(2).map(|f| f[side] * f[side]).sum::<f32>();
        assert!(level(0) > level(1) * 1.5, "{} {}", level(0), level(1));
    }

    #[test]
    fn louder_than_full_stays_clean() {
        // hits near full over something quiet, as in a loud song
        let song: Vec<f32> = (0..48_000 * 4).flat_map(|i| {
            let t = i as f32 / 48_000.0;
            let hit = 0.75 * (-(t % 0.5) * 18.0).exp() * (std::f32::consts::TAU * 70.0 * (t % 0.5)).sin();
            let v = 0.22 * (std::f32::consts::TAU * 440.0 * t).sin() + hit;
            [v, v * 0.8]
        }).collect();
        let out = run(FxSettings { louder: 1.0, ..FxSettings::default() }, &song, 2);
        let rms = |s: &[f32]| (s[48_000..].iter().map(|v| v * v).sum::<f32>() / (s.len() - 48_000) as f32).sqrt();
        let peak = out.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(peak <= CEILING + 1e-3, "{peak}");
        assert!(rms(&out) > rms(&song) * 1.45, "{} against {}", rms(&out), rms(&song));
        // next to nothing of it is new sound: each side follows the song with only its loudness moved, slowly
        let late = (48_000.0 * AHEAD_SECS) as usize;
        let gains: Vec<f32> = (48_000..48_000 * 3).filter(|i| song[(i - late) * 2].abs() > 0.05).map(|i| out[i * 2] / song[(i - late) * 2]).collect();
        assert!(gains.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.05).count() < gains.len() / 200, "its loudness jumps");
        // a quiet song is exactly twice as loud, and one left alone is untouched
        let quiet: Vec<f32> = song.iter().map(|v| v * 0.3).collect();
        let twice = run(FxSettings { louder: 1.0, ..FxSettings::default() }, &quiet, 2);
        assert!((48_000..96_000).all(|i| (twice[i * 2] - quiet[(i - late) * 2] * 2.0).abs() < 1e-4));
        assert_eq!(run(FxSettings::default(), &song, 2), song);
    }

    #[test]
    fn the_width_turns_what_differs_and_leaves_what_is_shared() {
        let song: Vec<f32> = (0..96_000).flat_map(|i| { let t = i as f32 / 48_000.0; let (mid, side) = (0.2 * (t * 2000.0).sin(), 0.1 * (t * 5000.0).sin()); [mid + side, mid - side] }).collect();
        for (spread, wanted) in [(-1.0, 0.0), (0.5, 1.5), (1.0, 2.0)] {
            let out = run(FxSettings { spread, ..FxSettings::default() }, &song, 2);
            let of = |s: &[f32], way: f32| s[48_000..].chunks(2).map(|f| (f[0] + f[1] * way).powi(2)).sum::<f32>().sqrt();
            assert!((of(&out, -1.0) / of(&song, -1.0) - wanted).abs() < 0.02 && (of(&out, 1.0) / of(&song, 1.0) - 1.0).abs() < 0.02, "{spread}");
        }
        assert_eq!(run(FxSettings::default(), &song, 2), song);
    }

    #[test]
    fn eight_d_moves_the_song_from_side_to_side() {
        let song = tone(48_000 * 6);
        let out = run(FxSettings { eight_d: EightD { enabled: true, speed: 0.25, depth: 1.0 }, ..FxSettings::default() }, &song, 2);
        let louder_left: Vec<bool> = out.chunks(48_000).map(|c| c.chunks(2).map(|f| f[0].abs() - f[1].abs()).sum::<f32>() > 0.0).collect();
        assert!(louder_left.contains(&true) && louder_left.contains(&false));
    }
}
