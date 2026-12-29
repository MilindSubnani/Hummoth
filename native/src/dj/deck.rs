// one side of a mix, a song run through the moves' filters, echo, room and turntable tricks (the phone's CrossmixTransitionAudioProcessor.kt), and a speed change that keeps the pitch

use super::moves::{Deck, Knobs};
use std::f32::consts::PI;

const BLOCK: usize = 32;
const HISTORY_SECS: usize = 8;
// where the two songs together are held, so near full that one loud song by itself isn't turned down as a mix begins
const CEILING: f32 = 0.97;
const KNEE: f32 = 0.95;
// so a dying echo never turns into numbers the processor is slow with
const TINY: f32 = 1e-20;

// a filter that stays steady while it sweeps
#[derive(Clone, Copy, Default)]
struct Filter {
    a: [f32; 3],
    k: f32,
    ic: [f32; 2],
}

impl Filter {
    fn tune(&mut self, hz: f32, q: f32, rate: f32) {
        let g = (PI * hz.clamp(10.0, rate * 0.45) / rate).tan();
        self.k = 1.0 / q.clamp(0.3, 8.0);
        let a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a = [a1, g * a1, g * g * a1];
    }

    // low, band and high
    fn run(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic[1];
        let v1 = self.a[0] * self.ic[0] + self.a[1] * v3;
        let v2 = self.ic[1] + self.a[1] * self.ic[0] + self.a[2] * v3;
        self.ic = [2.0 * v1 - self.ic[0] + TINY, 2.0 * v2 - self.ic[1] + TINY];
        (v2, v1 * self.k, x - self.k * v1 - v2)
    }
}

#[derive(Default)]
struct Line {
    held: Vec<f32>,
    at: usize,
    store: f32,
}

impl Line {
    fn new(frames: f32) -> Self {
        Self { held: vec![0.0; (frames as usize).max(1)], at: 0, store: 0.0 }
    }

    fn step(&mut self, value: f32) {
        self.held[self.at] = value;
        self.at = (self.at + 1) % self.held.len();
    }

    fn comb(&mut self, input: f32, again: f32) -> f32 {
        let out = self.held[self.at];
        self.store = out * 0.7 + self.store * 0.3 + TINY;
        self.step(input + self.store * again);
        out
    }

    fn pass(&mut self, input: f32) -> f32 {
        let held = self.held[self.at];
        self.step(input + held * 0.5 + TINY);
        held - input
    }
}

// freeverb, eight combs and four allpasses a side
struct Room {
    combs: [Vec<Line>; 2],
    passes: [Vec<Line>; 2],
    ringing: f32,
}

impl Room {
    fn new(rate: f32) -> Self {
        let lines = |tuning: &[f32], spread: f32| tuning.iter().map(|t| Line::new((t + spread) * rate / 44_100.0)).collect();
        const COMBS: [f32; 8] = [1116.0, 1188.0, 1277.0, 1356.0, 1422.0, 1491.0, 1557.0, 1617.0];
        const PASSES: [f32; 4] = [556.0, 441.0, 341.0, 225.0];
        Self { combs: [lines(&COMBS, 0.0), lines(&COMBS, 23.0)], passes: [lines(&PASSES, 0.0), lines(&PASSES, 23.0)], ringing: 0.0 }
    }

    fn run(&mut self, l: f32, r: f32, size: f32) -> [f32; 2] {
        let (input, again) = ((l + r) * 0.015, 0.7 + 0.28 * size.clamp(0.0, 1.0));
        let out = std::array::from_fn(|side| {
            let sum: f32 = self.combs[side].iter_mut().map(|c| c.comb(input, again)).sum();
            self.passes[side].iter_mut().fold(sum, |x, p| p.pass(x)) * 2.6
        });
        self.ringing = self.ringing * 0.999 + (out[0].abs() + out[1].abs()) * 0.001;
        out
    }
}

pub struct Side {
    rate: f32,
    history: Vec<[f32; 2]>,
    written: u64,
    head: f64,
    deck: Deck,
    // where a jump in the record left off, and what's left of the step it made
    left: [f32; 2],
    step: [f32; 2],
    phase: f64,
    low_cut: [Filter; 2],
    high_cut: [Filter; 2],
    low_band: [Filter; 2],
    high_band: [Filter; 2],
    bass_cut: [[Filter; 2]; 2],
    bass_mix: f32,
    hiss: Filter,
    seed: u32,
    echo: Vec<[f32; 2]>,
    echo_at: usize,
    echo_tone: [f32; 2],
    echo_low: [f32; 2],
    room: Room,
    // gliding toward each block's knobs: gain, low, mid, echo, reverb, width, noise, pan, high, centre
    now: Option<[f32; 10]>,
    pub peak: f32,
    duck: f32,
}

impl Side {
    pub fn new(rate: u32) -> Self {
        let r = rate as f32;
        Self {
            rate: r,
            history: vec![[0.0; 2]; (rate as usize * HISTORY_SECS).next_power_of_two()],
            written: 0,
            head: 0.0,
            deck: Deck::Live,
            left: [0.0; 2],
            step: [0.0; 2],
            phase: 0.0,
            low_cut: Default::default(),
            high_cut: Default::default(),
            low_band: Default::default(),
            high_band: Default::default(),
            bass_cut: Default::default(),
            bass_mix: 0.0,
            hiss: Filter::default(),
            seed: 0x2545_f491,
            echo: vec![[0.0; 2]; (r * 2.5) as usize],
            echo_at: 0,
            echo_tone: [0.0; 2],
            echo_low: [0.0; 2],
            room: Room::new(r),
            now: None,
            peak: 0.0,
            duck: 1.0,
        }
    }

    // nothing left ringing, so stepping out of the mix cuts nothing off
    pub fn quiet(&self) -> bool {
        self.room.ringing < 1e-5 && self.echo_tone.iter().all(|v| v.abs() < 1e-5)
    }

    fn heard(&self, at: f64) -> [f32; 2] {
        // four points, clean even as the speed swings through zero
        let base = at.floor();
        let f = (at - base) as f32;
        let mask = self.history.len() as i64 - 1;
        let p: [[f32; 2]; 4] = std::array::from_fn(|i| self.history[((base as i64 - 1 + i as i64) & mask) as usize]);
        std::array::from_fn(|c| {
            let c1 = 0.5 * (p[2][c] - p[0][c]);
            let c2 = p[0][c] - 2.5 * p[1][c] + 2.0 * p[2][c] - 0.5 * p[3][c];
            let c3 = 0.5 * (p[3][c] - p[0][c]) + 1.5 * (p[1][c] - p[2][c]);
            ((c3 * f + c2) * f + c1) * f + p[1][c]
        })
    }

    // the knobs come from the beat each block starts on, partner is the other song's recent peak, and dry (0 to 1) steps back out of the mix
    pub fn run(&mut self, sound: &mut [f32], beat: f32, beat_frames: f32, partner: f32, dry: f32, mut knobs: impl FnMut(f32) -> Knobs) {
        for (i, block) in sound.chunks_mut(BLOCK * 2).enumerate() {
            let at = beat + (i * BLOCK) as f32 / beat_frames;
            let k = knobs(at);
            self.block(block, at, beat_frames, partner, dry, &k);
        }
    }

    fn block(&mut self, sound: &mut [f32], beat: f32, beat_frames: f32, partner: f32, dry: f32, k: &Knobs) {
        let rate = self.rate;
        let goal = [k.gain, k.low, k.mid, k.echo, k.reverb, k.width, k.noise, k.pan, k.high, k.centre];
        let mut now = self.now.unwrap_or(goal);
        let glide = 4.0 * 2.0 / sound.len() as f32;
        let hz = 20.0 * 10f32.powf(k.bass_cut.clamp(0.0, 1.0));
        for side in 0..2 {
            // these always run, wide open when they're not wanted, since one that starts from nothing clicks
            self.low_cut[side].tune(k.low_cut, k.resonance, rate);
            self.high_cut[side].tune(k.high_cut, k.resonance, rate);
            self.low_band[side].tune(220.0, 0.6, rate);
            self.high_band[side].tune(2600.0, 0.6, rate);
            // two stages, so the kick that's handed away is really gone
            self.bass_cut[side][0].tune(hz, 0.5412, rate);
            self.bass_cut[side][1].tune(hz, 1.3066, rate);
        }
        if k.noise > 0.0 || now[6] > 1e-4 {
            self.hiss.tune(k.noise_hz, 1.6, rate);
        }
        let same = matches!((self.deck, k.deck), (Deck::Live, Deck::Live) | (Deck::SpinBack(_), Deck::SpinBack(_)) | (Deck::TapeStop(_), Deck::TapeStop(_))) || matches!((self.deck, k.deck), (Deck::Loop(_, a), Deck::Loop(_, b)) | (Deck::Hold(_, a), Deck::Hold(_, b)) if a == b);
        if !same {
            self.head = self.written as f64 - 1.0;
        }
        self.deck = k.deck;
        // a loop starts at the beat it's marked on, in what has just gone by
        let loop_now = if let Deck::Loop(length, mark) = k.deck {
            let began = self.written as f64 - f64::from((beat - mark).max(0.0) * beat_frames);
            Some((began, f64::from(length * beat_frames).max(64.0)))
        } else {
            None
        };
        // whole frames, so every time round is the very same sound
        let hold_frames = if let Deck::Hold(length, mark) = k.deck { Some((f64::from(length * beat_frames).round() as u64, f64::from(mark))) } else { None };
        let echo_frames = ((k.echo_beats * beat_frames) as usize).clamp(32, self.echo.len() - 2);
        // fed so the repeats settle at the song's own level
        let echo_in = (1.0 - k.echo_again * k.echo_again).sqrt();
        let tone = 0.08 + 0.85 * k.echo_tone;
        let (attack, release) = (1.0 - (-1.0 / (0.001 * rate)).exp(), 1.0 - (-1.0 / (0.15 * rate)).exp());
        let bass_step = if k.bass_cut > 0.001 { 1.0 } else { -1.0 } / (0.03 * rate);

        let mut jumped = !same;
        let settle = (-1.0 / (0.0015 * rate)).exp();
        for (n, frame) in sound.chunks_exact_mut(2).enumerate() {
            let first_ever = n == 0 && self.now.is_none();
            let plain = [frame[0], frame[1]];
            let mask = self.history.len() as u64 - 1;
            self.history[(self.written & mask) as usize] = plain;
            let live = self.written as f64;
            self.written += 1;
            // the loop is written over the song in what has gone by, so it can go round for longer than is kept
            let mut round = None;
            if let Some((length, mark)) = hold_frames.filter(|(length, _)| (64..mask / 2).contains(length)) {
                let past = (f64::from(beat) - mark) * f64::from(beat_frames) + n as f64;
                let back = self.history[((self.written - 1).wrapping_sub(length) & mask) as usize];
                let seam = 0.006 * f64::from(rate);
                let left = length as f64 - past;
                if left <= 0.0 {
                    round = Some(back);
                } else if left < seam {
                    // the end of the first time round leans into what came before its beginning, so the seam can't be heard
                    let t = (1.0 - left / seam) as f32;
                    round = Some(std::array::from_fn(|c| plain[c] + (back[c] - plain[c]) * t));
                }
                if let Some(again) = round {
                    self.history[((self.written - 1) & mask) as usize] = again;
                }
            }
            for (value, to) in now.iter_mut().zip(goal) {
                *value += (to - *value) * glide;
            }
            let mut x = match self.deck {
                Deck::Live => plain,
                Deck::Hold(..) => round.unwrap_or(plain),
                Deck::Loop(..) => {
                    let (began, length) = loop_now.unwrap_or((live, 64.0));
                    let phase = (live - began).rem_euclid(length);
                    jumped |= phase < self.phase;
                    self.phase = phase;
                    self.heard(began + phase)
                }
                Deck::SpinBack(t) => {
                    self.head -= 3.2 * f64::from(1.0 - t).powi(2) + 0.02;
                    self.heard(self.head)
                }
                Deck::TapeStop(t) => {
                    self.head += (1.0 - f64::from(t).powf(1.5)).max(0.0);
                    self.heard(self.head)
                }
            };
            // the needle jumping leaves a step in the sound, which is let out over a few milliseconds so it can't click
            if std::mem::take(&mut jumped) && !first_ever {
                self.step = std::array::from_fn(|side| self.left[side] - x[side]);
            }
            x = std::array::from_fn(|side| x[side] + self.step[side]);
            self.step = self.step.map(|v| v * settle);
            self.left = x;
            self.bass_mix = (self.bass_mix + bass_step).clamp(0.0, 1.0);
            let bands: [[f32; 3]; 2] = std::array::from_fn(|side| {
                let v = x[side];
                if first_ever {
                    self.high_cut[side].ic[1] = v;
                    self.low_band[side].ic[1] = v;
                }
                let (low, high) = (self.low_band[side].run(v).0, self.high_band[side].run(v).2);
                [low, v - low - high, high]
            });
            let middle = (bands[0][1] + bands[1][1]) * 0.5 * now[9];
            for side in 0..2 {
                let v = &mut x[side];
                let [low, body, high] = bands[side];
                *v = low * now[1] + (body - middle) * now[2] + high * now[8];
                *v = self.low_cut[side].run(*v).2;
                *v = self.high_cut[side].run(*v).0;
                let first = self.bass_cut[side][0].run(*v).2;
                let cut = self.bass_cut[side][1].run(first).2;
                *v += (cut - *v) * self.bass_mix;
            }
            let mut out = x.map(|v| v * now[0]);

            let read = (self.echo_at + self.echo.len() - echo_frames) % self.echo.len();
            let mut kept = [0.0; 2];
            for side in 0..2 {
                self.echo_tone[side] += tone * (self.echo[read][side] - self.echo_tone[side]);
                self.echo_low[side] += 0.004 * (self.echo_tone[side] - self.echo_low[side]);
                let wet = self.echo_tone[side] - self.echo_low[side];
                kept[side] = x[side] * now[3] * echo_in + wet * k.echo_again + TINY;
                out[side] += wet;
            }
            self.echo[self.echo_at] = kept;
            self.echo_at = (self.echo_at + 1) % self.echo.len();
            if now[4] > 5e-4 || self.room.ringing > 1e-6 {
                let wet = self.room.run(x[0] * now[4], x[1] * now[4], k.reverb_size);
                out = [out[0] + wet[0], out[1] + wet[1]];
            }
            if now[6] > 1e-4 {
                self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = self.hiss.run((self.seed >> 9) as f32 / 4_194_304.0 - 1.0).1 * now[6];
                out = out.map(|v| v + hiss);
            }
            let (mid, wide) = ((out[0] + out[1]) * 0.5, (out[0] - out[1]) * 0.5 * now[5]);
            let angle = (now[7] + 1.0) * PI / 4.0;
            let (left, right) = if now[7].abs() > 1e-3 { (angle.cos() * 2f32.sqrt(), angle.sin() * 2f32.sqrt()) } else { (1.0, 1.0) };
            out = [(mid + wide) * left, (mid - wide) * right];

            // both songs together stay under the ceiling, echoes and all
            let level = out[0].abs().max(out[1].abs());
            self.peak += (level - self.peak) * if level > self.peak { attack } else { release };
            let both = (self.peak * self.peak + partner * partner).sqrt();
            let want = if both > CEILING { CEILING / both } else { 1.0 };
            self.duck += (want - self.duck) * if want < self.duck { attack } else { release };
            for side in 0..2 {
                let v = limit(out[side] * self.duck);
                let v = v + (plain[side] - v) * dry;
                frame[side] = if v.is_finite() { v } else { 0.0 };
            }
        }
        self.now = Some(now);
    }
}

// as it is until just under full, then a soft knee, so tails that add up never crackle
pub fn limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    let over = (a - KNEE) / (1.0 - KNEE);
    (KNEE + (1.0 - KNEE) * over / (1.0 + over)).copysign(x)
}

// plays a song faster or slower without its pitch following, or moves the pitch on purpose
// the song runs untouched and only now and then skips or repeats a few milliseconds where it matches itself, so there's far less to hear than in one rebuilt from small pieces
// each frame is W values wide, stereo first, and whatever comes after it moves with it
#[derive(Default)]
pub struct Stretch<const W: usize> {
    held: Vec<f32>,
    // where it's playing from, and where it should be by now, in held frames
    tail: usize,
    want: f64,
    since: usize,
    ended: bool,
    // frames waiting to be read at another pitch, and how far into them it is
    pitched: Vec<f32>,
    at: f64,
}

impl<const W: usize> Stretch<W> {
    pub fn is_empty(&self) -> bool {
        self.held.len() / W <= self.tail && self.pitched.is_empty()
    }

    // exactly this many frames, less only at the end of the song
    pub fn pull(&mut self, frames: usize, speed: f32, pitch: f32, rate: u32, mut more: impl FnMut() -> Option<Vec<f32>>) -> Vec<f32> {
        if (pitch - 1.0).abs() < 1e-5 {
            // what was waiting goes first, so going back to the song's own pitch skips nothing
            let mut out = self.pitched.split_off(self.pitched.len().min(self.at.round() as usize * W));
            (self.pitched, self.at) = (Vec::new(), 0.0);
            let left = frames.saturating_sub(out.len() / W);
            self.run(&mut out, left, speed, rate, &mut more);
            if out.len() > frames * W {
                self.pitched = out.split_off(frames * W);
            }
            return out;
        }
        if self.pitched.is_empty() {
            self.at = 1.0;
            let mut first = Vec::new();
            self.run(&mut first, 1, speed / pitch, rate, &mut more);
            self.pitched = first.repeat(2);
        }
        let need = (self.at + frames as f64 * f64::from(pitch)) as usize + 3;
        let short = need.saturating_sub(self.pitched.len() / W);
        let mut waiting = std::mem::take(&mut self.pitched);
        self.run(&mut waiting, short, speed / pitch, rate, &mut more);
        let have = waiting.len() / W;
        let mut out = Vec::with_capacity(frames * W);
        while out.len() < frames * W && self.at as usize + 2 < have && self.at >= 1.0 {
            let (i, f) = (self.at as usize, self.at.fract() as f32);
            for side in 0..W {
                let p: [f32; 4] = std::array::from_fn(|n| waiting[(i + n - 1) * W + side]);
                let c1 = 0.5 * (p[2] - p[0]);
                let c2 = p[0] - 2.5 * p[1] + 2.0 * p[2] - 0.5 * p[3];
                let c3 = 0.5 * (p[3] - p[0]) + 1.5 * (p[1] - p[2]);
                out.push(((c3 * f + c2) * f + c1) * f + p[1]);
            }
            self.at += f64::from(pitch);
        }
        if self.ended && out.len() < frames * W {
            return out;
        }
        let gone = (self.at as usize).saturating_sub(1).min(have);
        waiting.drain(..gone * W);
        self.at -= gone as f64;
        self.pitched = waiting;
        out
    }

    // adds frames at a speed, at the pitch they have
    fn run(&mut self, out: &mut Vec<f32>, frames: usize, speed: f32, rate: u32, more: &mut impl FnMut() -> Option<Vec<f32>>) {
        let (blend, reach) = (rate as usize * 12 / 1000, rate as usize / 125);
        let off = (speed - 1.0).abs();
        // about five thousandths of a second drift by between two joins
        let every = ((0.005 / off.max(1e-6)).clamp(0.02, 0.12) * rate as f32) as usize;
        let goal = out.len() + frames * W;
        while out.len() < goal {
            let steady = off < 1e-4;
            let join = !steady && self.since >= every;
            let room = (goal - out.len()) / W;
            let need = if join { self.tail.max(self.want as usize + reach) + blend + 1 } else { self.tail + room };
            while self.held.len() / W < need && !self.ended {
                match more() {
                    Some(sound) => self.held.extend_from_slice(&sound),
                    None => self.ended = true,
                }
            }
            let have = self.held.len() / W;
            if have <= self.tail {
                break;
            }
            if join && have >= need {
                let from = self.lined_up(blend, reach);
                // laid over what plays next, which is then taken from the new place
                let old = self.held[self.tail * W..(self.tail + blend) * W].to_vec();
                for (i, (b, a)) in self.held[from * W..].iter_mut().zip(old).enumerate() {
                    *b = a + (*b - a) * (i / W) as f32 / blend as f32;
                }
                self.tail = from;
                self.since = 0;
                continue;
            }
            let take = (have - self.tail).min(room).min(if steady || join { usize::MAX } else { every - self.since });
            out.extend_from_slice(&self.held[self.tail * W..(self.tail + take) * W]);
            self.tail += take;
            if steady {
                (self.want, self.since) = (self.tail as f64, 0);
            } else {
                self.want += f64::from(speed) * take as f64;
                self.since += take;
            }
            let done = self.tail.min((self.want as usize).saturating_sub(reach));
            if done > rate as usize {
                self.held.drain(..done * W);
                self.tail -= done;
                self.want -= done as f64;
            }
        }
    }

    // the start near where the song should be that carries on most like the last piece would have, coarsely first and then to the frame
    fn lined_up(&self, hop: usize, reach: usize) -> usize {
        let want = self.want as usize;
        let mono = |i: usize| self.held[i * W] + self.held[i * W + 1];
        let alike = |from: usize| {
            let (mut both, mut own) = (0.0f32, 1e-6f32);
            for i in (0..hop).step_by(4) {
                let (a, b) = (mono(self.tail + i), mono(from + i));
                both += a * b;
                own += b * b;
            }
            // a close call goes to the one nearest where the beat should be
            both / own.sqrt() * (1.0 - 0.15 * from.abs_diff(want) as f32 / reach as f32)
        };
        let best = |range: std::ops::RangeInclusive<usize>, step: usize| range.step_by(step).map(|i| (i, alike(i))).fold((want, f32::MIN), |a, b| if b.1 > a.1 { b } else { a }).0;
        let near = best(want.saturating_sub(reach)..=want + reach, 6);
        best(near.saturating_sub(5)..=(near + 5).min(want + reach), 1)
    }
}

// a gentle nudge to a song's bass and treble, so a dull one and a bright one sit together
pub struct Tone {
    low: [Filter; 2],
    high: [Filter; 2],
    gains: (f32, f32),
}

impl Tone {
    pub fn new(rate: u32, low_db: f32, high_db: f32) -> Self {
        let tuned = |hz: f32| {
            let mut f = Filter::default();
            f.tune(hz, 0.707, rate as f32);
            [f; 2]
        };
        let gain = |db: f32| 10f32.powf(db.clamp(-3.0, 3.0) / 20.0) - 1.0;
        Self { low: tuned(140.0), high: tuned(5000.0), gains: (gain(low_db), gain(high_db)) }
    }

    pub fn run(&mut self, sound: &mut [f32]) {
        for frame in sound.chunks_exact_mut(2) {
            for (side, v) in frame.iter_mut().enumerate() {
                *v += self.low[side].run(*v).0 * self.gains.0 + self.high[side].run(*v).2 * self.gains.1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dj::moves::{Knobs, Move, PICKED};

    const RATE: u32 = 48_000;

    fn stereo(mono: Vec<f32>) -> Vec<f32> {
        mono.into_iter().flat_map(|v| [v, v]).collect()
    }

    #[test]
    fn stretching_keeps_the_pitch_and_the_beat() {
        // a tone with a click every half second
        let song: Vec<f32> = stereo((0..RATE as usize * 12).map(|i| {
            let t = i as f32 / RATE as f32;
            0.3 * (2.0 * PI * 220.0 * t).sin() + if i % (RATE as usize / 2) < 96 { 0.6 } else { 0.0 }
        }).collect());
        for (speed, pitch) in [(1.06f32, 1.0f32), (0.94, 1.0), (1.0, 1.0595), (0.97, 0.9439)] {
            let mut stretch = Stretch::<2>::default();
            let mut chunks = song.chunks(1777 * 2).map(<[f32]>::to_vec);
            let mut out = Vec::new();
            while out.len() < RATE as usize * 2 * 9 {
                out.extend(stretch.pull(512, speed, pitch, RATE, || chunks.next()));
            }
            // still 220 hz, counted by the times it crosses zero away from the clicks
            let left: Vec<f32> = out.iter().step_by(2).copied().collect();
            let crossings = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / (left.len() as f32 / RATE as f32);
            assert!((crossings - 220.0 * pitch).abs() < 4.0, "{speed} {pitch}: {crossings}");
            // the clicks come sooner or later by exactly the speed
            let clicks: Vec<usize> = (1..left.len()).filter(|i| (left[*i] - left[i - 1]).abs() > 0.1).collect();
            let firsts: Vec<usize> = clicks.iter().enumerate().filter(|(n, c)| *n == 0 || **c - clicks[n - 1] > 8000).map(|(_, c)| *c).collect();
            for (n, at) in firsts.iter().enumerate().skip(1) {
                let should = n as f32 * 0.5 / speed;
                assert!((*at as f32 / RATE as f32 - should).abs() < 0.012, "{speed} click {n}: {} {should}", *at as f32 / RATE as f32);
            }
            assert!(firsts.len() > 15);
        }
        // at its own speed nothing is touched at all
        let mut plain = Stretch::<2>::default();
        let mut chunks = song.chunks(999 * 2).map(<[f32]>::to_vec);
        assert_eq!(plain.pull(20_000, 1.0, 1.0, RATE, || chunks.next()), song[..40_000]);
    }

    // for holding this against other ways to do it: every sound in a folder at a speed and back again
    #[test]
    #[ignore = "needs a folder of 48 khz stereo sounds in MOCHY_STRETCH"]
    fn there_and_back() {
        let folder = std::env::var("MOCHY_STRETCH").unwrap();
        for file in std::fs::read_dir(&folder).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "in")) {
            let song: Vec<f32> = std::fs::read(&file).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
            for speed in [0.94f32, 0.97, 1.03, 1.06] {
                let go = |song: &[f32], speed: f32| {
                    let mut stretch = Stretch::<2>::default();
                    let mut chunks = song.chunks(1777 * 2).map(<[f32]>::to_vec);
                    let mut out = Vec::new();
                    loop {
                        let more = stretch.pull(512, speed, 1.0, RATE, || chunks.next());
                        if more.is_empty() { break out }
                        out.extend(more);
                    }
                };
                let once = go(&song, speed);
                let back = go(&once, 1.0 / speed);
                for (name, sound) in [("once", once), ("back", back)] {
                    std::fs::write(file.with_extension(format!("{speed}.{name}")), sound.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
                }
            }
        }
    }

    #[test]
    fn a_held_loop_goes_round_on_the_beat_without_a_seam() {
        let beat = RATE as f32 * 0.5;
        // two tones that don't fit the loop, louder as time goes on so each moment can be told from the next
        let song: Vec<f32> = stereo((0..RATE as usize * 30).map(|i| { let t = i as f32 / RATE as f32; (0.1 + 0.01 * t) * (2.0 * PI * 223.7 * t).sin() }).collect());
        let mut side = Side::new(RATE);
        let mut out = song.clone();
        for (i, chunk) in out.chunks_mut(1024).enumerate() {
            side.run(chunk, (i * 512) as f32 / beat, beat, 0.0, 0.0, |b| Knobs { deck: if b >= 8.0 { Deck::Hold(8.0, 8.0) } else { Deck::Live }, ..Knobs::default() });
        }
        let turn = RATE as usize * 4;
        let level = |from: usize| out[from * 2..(from + RATE as usize) * 2].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        // the third and fifth times round are the first again, long after what was kept has been written over
        for n in [2, 3, 5] {
            assert!((level(turn * n + 1000) - level(turn + 1000)).abs() < 0.002, "turn {n}");
        }
        let jump = (turn * 2..out.len()).step_by(2).map(|i| (out[i] - out[i - 2]).abs()).fold(0.0f32, f32::max);
        assert!(jump < 0.012, "{jump}");
    }

    #[test]
    fn the_singer_steps_back_and_the_band_stays() {
        let mut side = Side::new(RATE);
        // one voice in the middle, one instrument only on the left
        let mut out: Vec<f32> = (0..RATE as usize).flat_map(|i| { let t = i as f32 / RATE as f32; let (v, g) = (0.2 * (2.0 * PI * 700.0 * t).sin(), 0.2 * (2.0 * PI * 990.0 * t).sin()); [v + g, v] }).collect();
        for chunk in out.chunks_mut(1024) {
            side.run(chunk, 0.0, 24_000.0, 0.0, 0.0, |_| Knobs { centre: 1.0, ..Knobs::default() });
        }
        let of = |hz: f32, side: usize| { let (mut a, mut b) = (0.0, 0.0); for i in 24_000..48_000 { let w = 2.0 * PI * hz * i as f32 / RATE as f32; a += out[i * 2 + side] * w.sin(); b += out[i * 2 + side] * w.cos(); } a.hypot(b) / 12_000.0 };
        assert!(of(700.0, 0) < 0.04 && of(990.0, 0) > 0.07, "{} {}", of(700.0, 0), of(990.0, 0));
    }

    #[test]
    fn no_move_clips_clicks_or_blows_up() {
        let beat = RATE as f32 * 0.48;
        for mv in PICKED.into_iter().chain([Move::BuildUp]) {
            let length = mv.lengths()[0] as f32;
            let swap = mv.swap(mv.lengths()[0]) as f32;
            for incoming in [false, true] {
                let mut side = Side::new(RATE);
                let frames = ((length + mv.tail() as f32 + 9.0) * beat) as usize;
                let song: Vec<f32> = stereo((0..frames).map(|i| 0.55 * (2.0 * PI * 330.0 * i as f32 / RATE as f32).sin()).collect());
                let mut out = song.clone();
                for (i, chunk) in out.chunks_mut(1024).enumerate() {
                    side.run(chunk, (i * 512) as f32 / beat, beat, 0.0, 0.0, |b| mv.knobs(incoming, b, length, swap, false));
                }
                let top = out.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                assert!(top <= 1.0 && out.iter().all(|v| v.is_finite()), "{mv:?} {incoming} {top}");
                // a step this big between two samples would be heard as a click (the tone itself moves 0.024 at most), the noise of a riser aside
                if !matches!(mv, Move::RiserBuild | Move::Downlifter | Move::BuildUp) {
                    let jump = out.iter().step_by(2).zip(out.iter().step_by(2).skip(1)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                    assert!(jump < 0.13, "{mv:?} incoming {incoming} jumps {jump}");
                }
                let last = &out[out.len() - 4800..];
                let level = last.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                if incoming || mv == Move::BuildUp {
                    assert!((level - 0.55).abs() < 0.06, "{mv:?} settles at {level}");
                } else {
                    assert!(level < 0.03, "{mv:?} still sounds, {level}");
                }
            }
        }
    }
}
