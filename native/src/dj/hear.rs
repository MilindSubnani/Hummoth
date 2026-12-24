// listens to a whole song the way a dj would before playing it, its beat, bars, sections, key, voice and energy (the phone's CrossmixAnalysis.kt)

use super::bars;
use realfft::{num_complex::Complex32, RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const RATE: u32 = 22_050;
const FRAME: usize = 1024;
const HOP: usize = 256;
const BINS: usize = FRAME / 2 + 1;
pub(super) const FPS: f32 = RATE as f32 / HOP as f32;
// flux peaks when a hit is about 3/4 along the analysis window, not at its centre
const ONSET_LAG: f32 = FRAME as f32 * 0.27;
// loudness above which a second counts as music, on the 24 db scale of energy
const AUDIBLE: f32 = 0.35;
const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    pub length_ms: f64,
    pub bpm: Option<f32>,
    // how sure the tempo is, nothing is beat-matched to it below 0.35
    pub sure: f32,
    pub beats: Vec<f64>,
    // the beats that start a bar, then the bars that start a section
    pub bars: Vec<usize>,
    pub sections: Vec<usize>,
    // the root note from C, and whether it's minor
    pub key: Option<(u8, bool)>,
    pub key_sure: f32,
    pub starts_ms: f64,
    pub ends_ms: f64,
    // one value per second, all 0 to 1
    pub energy: Vec<f32>,
    pub bass: Vec<f32>,
    pub vocal: Vec<f32>,
    // the song as a whole, 0 to 1
    pub drive: f32,
    pub dance: f32,
    pub bass_weight: f32,
    pub brightness: f32,
    // how loud its louder parts are, and the loudest second that energy counts down from, in db
    pub loud_db: f32,
    pub peak_db: f32,
}

// a stretch of steady beats, beat n falls at first + n * period
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub first: f64,
    pub period: f64,
}

impl Grid {
    pub fn snap(&self, ms: f64) -> f64 {
        self.first + ((ms - self.first) / self.period).round() * self.period
    }
}

impl Heard {
    pub fn steady(&self) -> bool {
        self.bpm.is_some() && self.sure >= 0.35 && self.beats.len() >= 16
    }

    pub fn bar_starts(&self) -> Vec<f64> {
        self.bars.iter().map(|b| self.beats[*b]).collect()
    }

    // how big a phrase a bar starts (8, 4, 2 or 1 bars), counted from the sections either side
    pub fn phrase(&self, bar: usize) -> usize {
        let level = |bars: usize| [8, 4, 2].into_iter().find(|n| bars % n == 0).unwrap_or(1);
        let before = self.sections.iter().rev().find(|s| **s <= bar).copied().unwrap_or(0);
        let after = self.sections.iter().find(|s| **s > bar);
        level(bar - before).max(after.map_or(0, |a| level(a - bar)))
    }

    pub fn energy_around(&self, ms: f64, window: f64) -> f32 {
        average(&self.energy, ms, window)
    }

    // how loud it really is around a moment, in db
    pub fn level_around(&self, ms: f64, window: f64) -> f32 {
        self.peak_db - 24.0 * (1.0 - self.energy_around(ms, window))
    }

    pub fn bass_around(&self, ms: f64, window: f64) -> f32 {
        average(&self.bass, ms, window)
    }

    // seconds of real music between two moments, where a fading tail costs nothing to leave out
    pub fn audible_secs(&self, from: f64, to: f64) -> f32 {
        let at = |ms: f64| ((ms / 1000.0).max(0.0) as usize).min(self.energy.len());
        self.energy[at(from)..at(to).max(at(from))].iter().filter(|e| **e >= AUDIBLE).count() as f32
    }

    // a line through the beats near a moment, far steadier than any one of them, so two songs lock together
    pub fn grid(&self, ms: f64) -> Option<Grid> {
        const SPAN: usize = 12;
        if self.beats.len() < 4 {
            return None;
        }
        let near = (0..self.beats.len()).min_by(|a, b| (self.beats[*a] - ms).abs().total_cmp(&(self.beats[*b] - ms).abs()))?;
        let near = &self.beats[near.saturating_sub(SPAN)..(near + SPAN + 1).min(self.beats.len())];
        let n = near.len() as f64;
        let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
        for (i, y) in near.iter().enumerate() {
            let x = i as f64;
            (sx, sy, sxx, sxy) = (sx + x, sy + y, sxx + x * x, sxy + x * y);
        }
        let under = n * sxx - sx * sx;
        if near.len() < 4 || under == 0.0 {
            return None;
        }
        let period = (n * sxy - sx * sy) / under;
        (period > 200.0 && period < 1500.0).then(|| Grid { first: (sy - period * sx) / n, period })
    }

    pub fn key_name(&self) -> Option<String> {
        self.key.map(|(root, minor)| format!("{}{}", NOTES[root as usize % 12], if minor { "m" } else { "" }))
    }
}

fn average(values: &[f32], ms: f64, window: f64) -> f32 {
    if values.is_empty() {
        return 0.5;
    }
    let at = |ms: f64| ((ms / 1000.0).max(0.0) as usize).min(values.len() - 1);
    let (from, to) = (at(ms - window / 2.0), at(ms + window / 2.0));
    values[from..=to.max(from)].iter().sum::<f32>() / (to.max(from) - from + 1) as f32
}

// steps apart on the wheel djs mix by, 0 the same key, 1 a neighbour or the relative major or minor, 3 and up clash
pub fn key_steps(a: (u8, bool), b: (u8, bool)) -> u32 {
    let place = |(root, minor): (u8, bool)| (u32::from(if minor { root + 3 } else { root }) % 12 * 7) % 12;
    let apart = place(a).abs_diff(place(b));
    let ring = apart.min(12 - apart);
    if a.1 == b.1 { ring } else { ring + 1 }
}

const BAND_WEIGHTS: [f32; 4] = [1.0, 0.8, 0.55, 0.2];

pub struct Listener {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    held: Vec<f32>,
    total: u64,
    real: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    last: Vec<f32>,
    band_of: Vec<usize>,
    band_bins: [f32; 4],
    pitch_of: Vec<Option<usize>>,
    chroma: [f32; 12],
    flux: Vec<f32>,
    lead: Vec<f32>,
    share: Vec<f32>,
    tonal: Vec<f32>,
    frames: bars::Frames,
}

impl Default for Listener {
    fn default() -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(FRAME);
        let hz = |bin: usize| bin as f32 * RATE as f32 / FRAME as f32;
        let band_of: Vec<usize> = (0..BINS).map(|b| [160.0, 600.0, 3000.0].iter().position(|edge| hz(b) < *edge).unwrap_or(3)).collect();
        let mut band_bins = [0.0; 4];
        band_of.iter().skip(1).for_each(|b| band_bins[*b] += 1.0);
        let pitch_of = (0..BINS).map(|b| (55.0..=5000.0).contains(&hz(b)).then(|| ((69.0 + 12.0 * (hz(b) / 440.0).log2()).round() as i32).rem_euclid(12) as usize)).collect();
        Self {
            window: (0..FRAME).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (FRAME - 1) as f32).cos()).collect(),
            held: Vec::new(),
            total: 0,
            real: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            last: vec![0.0; BINS],
            band_of,
            band_bins,
            pitch_of,
            chroma: [0.0; 12],
            flux: Vec::new(),
            lead: Vec::new(),
            share: Vec::new(),
            tonal: Vec::new(),
            frames: bars::Frames::default(),
            fft,
        }
    }
}

impl Listener {
    // mono at RATE
    pub fn feed(&mut self, samples: &[f32]) {
        self.total += samples.len() as u64;
        self.held.extend_from_slice(samples);
        let mut at = 0;
        while self.held.len() - at >= FRAME {
            self.frame(at);
            at += HOP;
        }
        self.held.drain(..at);
    }

    fn frame(&mut self, at: usize) {
        let mut power_in = 0.0f64;
        for (i, slot) in self.real.iter_mut().enumerate() {
            let v = self.held[at + i];
            power_in += f64::from(v * v);
            *slot = v * self.window[i];
        }
        // only fails on wrong lengths, and these are the planner's own
        let _ = self.fft.process_with_scratch(&mut self.real, &mut self.spectrum, &mut self.scratch);
        let bin_of = |hz: f32| (hz * FRAME as f32 / RATE as f32).round() as usize;
        let (low_to, voice, harmony_from) = (bin_of(150.0), bin_of(1000.0)..=bin_of(4000.0), bin_of(300.0));
        let mut rise = [0.0f32; 4];
        let mut chroma = [0.0f32; 12];
        let (mut low, mut total, mut weighted, mut voiced, mut voiced_log) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for bin in 1..BINS {
            let power = self.spectrum[bin].norm_sqr();
            let magnitude = power.sqrt();
            // squashed, so a quiet hi-hat still shows next to a loud pad
            let squashed = (1.0 + 1000.0 * magnitude).ln();
            rise[self.band_of[bin]] += (squashed - self.last[bin]).max(0.0);
            self.last[bin] = squashed;
            total += power;
            weighted += power * bin as f32;
            if bin <= low_to {
                low += power;
            }
            if voice.contains(&bin) {
                voiced += power;
                voiced_log += (power + 1e-10).ln();
            }
            if let Some(pitch) = self.pitch_of[bin] {
                self.chroma[pitch] += magnitude;
                // under 300 hz a bin is wider than a note, so chords are only read above it
                if bin >= harmony_from {
                    chroma[pitch] += magnitude;
                }
            }
        }
        let band = |b: usize| rise[b] / self.band_bins[b];
        self.flux.push((0..4).map(|b| BAND_WEIGHTS[b] * band(b)).sum());
        let of_total = |v: f32| if total > 0.0 { v / total } else { 0.0 };
        self.frames.kick.push(band(0));
        self.frames.snap.push(0.5 * (band(2) + band(3)));
        self.frames.chroma.extend_from_slice(&chroma);
        self.frames.rms.push((power_in / FRAME as f64).sqrt() as f32);
        self.frames.low.push(of_total(low));
        self.frames.centroid.push(of_total(weighted) * RATE as f32 / FRAME as f32);
        self.lead.push(voiced);
        self.share.push(of_total(voiced));
        // near 1 for noise like hats and breath, low for sung notes
        let bins = (voice.end() - voice.start() + 1) as f32;
        let flat = if voiced > 0.0 { ((voiced_log / bins).exp() / (voiced / bins)).clamp(0.0, 1.0) } else { 1.0 };
        self.tonal.push(1.0 - flat);
    }

    // none for something too short to mix
    pub fn finish(mut self) -> Option<Heard> {
        if (self.flux.len() as f32) < FPS * 8.0 {
            return None;
        }
        let onset = onsets(&self.flux);
        let tempo = tempo(&onset);
        let beats = tempo.map_or(Vec::new(), |(bpm, _)| track_beats(&onset, bpm));
        self.frames.onset = onset;
        let f = &self.frames;
        let beat_frames: Vec<usize> = beats.iter().map(|b| ms_to_frame(*b, f.rms.len())).collect();
        let (bars, sections) = bars::find(&beat_frames, f);
        let (key, key_sure) = key_of(&self.chroma);
        let length_ms = self.total as f64 * 1000.0 / f64::from(RATE);
        // sound starts and stops 45 db under the loudest frame
        let quiet = f.rms.iter().fold(0.0f32, |a, b| a.max(*b)) * 0.0056;
        let first = f.rms.iter().position(|v| *v > quiet).unwrap_or(0);
        let last = f.rms.iter().rposition(|v| *v > quiet).unwrap_or(first);

        let seconds = ((f.rms.len() as f32 / FPS) as usize).max(1);
        let span = |s: usize| ((s as f32 * FPS) as usize).min(f.rms.len())..(((s + 1) as f32 * FPS) as usize).min(f.rms.len());
        let mean = |values: &[f32], s: usize| values[span(s)].iter().sum::<f32>() / span(s).len().max(1) as f32;
        let db: Vec<f32> = (0..seconds).map(|s| 10.0 * (f.rms[span(s)].iter().map(|v| v * v).sum::<f32>() / span(s).len().max(1) as f32 + 1e-12).log10()).collect();
        let peak = db.iter().fold(f32::MIN, |a, b| a.max(*b));
        let energy: Vec<f32> = db.iter().map(|v| ((v - (peak - 24.0)) / 24.0).clamp(0.0, 1.0)).collect();
        let bass: Vec<f32> = (0..seconds).map(|s| (mean(&f.low, s) * 2.5).clamp(0.0, 1.0)).collect();
        let bright: Vec<f32> = (0..seconds).map(|s| ((mean(&f.centroid, s) - 600.0) / 3400.0).clamp(0.0, 1.0)).collect();
        let of_loud = |values: &[f32]| {
            let loud: Vec<f32> = values.iter().zip(&energy).filter(|(_, e)| **e > 0.5).map(|(v, _)| *v).collect();
            if loud.is_empty() { 0.5 } else { loud.iter().sum::<f32>() / loud.len() as f32 }
        };

        let mut sorted = f.rms.clone();
        sorted.sort_unstable_by(f32::total_cmp);
        let loud = &sorted[(sorted.len() as f32 * 0.4) as usize..];
        let loud_db = 10.0 * (loud.iter().map(|v| v * v).sum::<f32>() / loud.len().max(1) as f32 + 1e-12).log10();
        let busy = (f.onset.iter().filter(|o| **o > 0.3).count() as f32 / (f.onset.len() as f32 / FPS) / 6.0).clamp(0.0, 1.0);
        let on_beat = beat_frames.iter().map(|b| f.onset[*b]).sum::<f32>() / beat_frames.len().max(1) as f32;
        let overall = (f.onset.iter().sum::<f32>() / f.onset.len() as f32).max(1e-4);
        let pulse = if beats.is_empty() { 0.0 } else { ((on_beat / overall - 1.0) / 3.0).clamp(0.0, 1.0) };
        let sure = tempo.map_or(0.0, |t| t.1);
        Some(Heard {
            length_ms,
            bpm: tempo.map(|t| t.0),
            sure,
            bars,
            sections,
            key,
            key_sure,
            starts_ms: frame_to_ms(first as f32).max(0.0),
            ends_ms: frame_to_ms(last as f32 + 1.0).min(length_ms),
            drive: (((loud_db + 30.0) / 22.0).clamp(0.0, 1.0) * 0.65 + busy * 0.35).clamp(0.0, 1.0),
            dance: (sure * 0.7 + pulse * 0.3).clamp(0.0, 1.0),
            bass_weight: of_loud(&bass),
            brightness: of_loud(&bright),
            vocal: self.voices(seconds),
            loud_db,
            peak_db: peak,
            beats,
            energy,
            bass,
        })
    }

    // a good guess at where someone sings, from how much steady tone sits where voices do
    fn voices(&self, seconds: usize) -> Vec<f32> {
        let rms = &self.frames.rms;
        let peak = rms.iter().fold(1e-6f32, |a, b| a.max(*b));
        let span = |s: usize| ((s as f32 * FPS) as usize).min(rms.len())..(((s + 1) as f32 * FPS) as usize).min(rms.len());
        let mean = |values: &[f32], s: usize| values[span(s)].iter().sum::<f32>() / span(s).len().max(1) as f32;
        let lead = placed((0..seconds).map(|s| 10.0 * (mean(&self.lead, s) + 1e-12).log10()).collect());
        let share = placed((0..seconds).map(|s| mean(&self.share, s)).collect());
        let tonal = placed((0..seconds).map(|s| mean(&self.tonal, s)).collect());
        let raw: Vec<f32> = (0..seconds)
            .map(|s| if rms[span(s)].iter().all(|v| *v < peak * 0.03) { 0.0 } else { 0.45 * lead[s] + 0.35 * share[s] + 0.2 * tonal[s] })
            .collect();
        // a voice holds for phrases, not single seconds
        (0..seconds).map(|s| ((raw[s.saturating_sub(1)] + 2.0 * raw[s] + raw[(s + 1).min(seconds - 1)]) / 4.0).clamp(0.0, 1.0)).collect()
    }
}

// each value between this song's own low and high, 0 to 1
fn placed(values: Vec<f32>) -> Vec<f32> {
    let mut sorted = values.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let at = |share: f32| sorted[((sorted.len() as f32 * share) as usize).min(sorted.len() - 1)];
    let (low, high) = (at(0.2), at(0.95));
    values.iter().map(|v| if high - low > 1e-6 { ((v - low) / (high - low)).clamp(0.0, 1.0) } else { 0.0 }).collect()
}

fn frame_to_ms(frame: f32) -> f64 {
    f64::from(frame * HOP as f32 + FRAME as f32 / 2.0 + ONSET_LAG) * 1000.0 / f64::from(RATE)
}

fn ms_to_frame(ms: f64, frames: usize) -> usize {
    let frame = (ms * f64::from(RATE) / 1000.0 - f64::from(FRAME as f32 / 2.0 + ONSET_LAG)) / HOP as f64;
    (frame.round().max(0.0) as usize).min(frames.saturating_sub(1))
}

// the flux with its local average taken away, so only the jumps are left
fn onsets(raw: &[f32]) -> Vec<f32> {
    let half = (FPS / 2.0).round() as usize;
    let mut sums = vec![0.0f64; raw.len() + 1];
    for (i, v) in raw.iter().enumerate() {
        sums[i + 1] = sums[i] + f64::from(*v);
    }
    let mut out: Vec<f32> = (0..raw.len())
        .map(|i| {
            let (from, to) = (i.saturating_sub(half), (i + half).min(raw.len()));
            (raw[i] - ((sums[to] - sums[from]) / (to - from) as f64) as f32).max(0.0)
        })
        .collect();
    let peak = out.iter().fold(0.0f32, |a, b| a.max(*b));
    if peak > 0.0 {
        out.iter_mut().for_each(|v| *v /= peak);
    }
    out
}

// where a peak really is between its neighbours
fn between(y0: f32, y1: f32, y2: f32) -> f32 {
    let bend = y0 - 2.0 * y1 + y2;
    if bend < 0.0 { (0.5 * (y0 - y2) / bend).clamp(-0.5, 0.5) } else { 0.0 }
}

// the beat's tempo and how sure that is, from how well the song matches itself one, two, four and eight beats later, leaning toward tempos people dance at
// the phone only looks one beat later, which mistakes a syncopated 130 for 104 since those only part ways over a whole bar
fn tempo(onset: &[f32]) -> Option<(f32, f32)> {
    let shortest = (60.0 / 200.0 * FPS).round() as usize;
    let longest = (FPS.round() as usize).min(onset.len() / 10);
    if longest <= shortest + 2 {
        return None;
    }
    let alike: Vec<f32> = (0..longest * 8 + 10)
        .map(|lag| if lag < shortest - 1 { 0.0 } else { onset.iter().zip(&onset[lag..]).map(|(a, b)| a * b).sum::<f32>() / (onset.len() - lag) as f32 })
        .collect();
    // the best match within half a frame a beat of so many beats later, and where it is
    let near = |lag: usize, beats: usize| {
        let (at, reach) = (lag * beats, beats / 2);
        (at - reach..=at + reach).fold((at, 0.0), |a, i| if alike[i] > a.1 { (i, alike[i]) } else { a })
    };
    let score = |lag: usize| {
        let matches = 0.6 * near(lag, 1).1 + 0.8 * near(lag, 2).1 + near(lag, 4).1 + 0.8 * near(lag, 8).1;
        matches * (-0.5 * ((60.0 * FPS / lag as f32 / 120.0).log2() / 0.9).powi(2)).exp()
    };
    let best = (shortest..=longest).max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    if score(best) <= 0.0 {
        return None;
    }
    // a bar later is four times as exact as a beat later
    let (at, bar) = near(best, 4);
    let mut bpm = 240.0 * FPS / (at as f32 + between(alike[at - 1], alike[at], alike[at + 1]));
    while bpm < 78.0 {
        bpm *= 2.0;
    }
    while bpm > 168.0 {
        bpm /= 2.0;
    }
    let mean = alike[shortest..=longest].iter().sum::<f32>() / (longest - shortest + 1) as f32;
    let strongest = bar.max(near(best, 1).1).max(near(best, 2).1);
    Some((bpm, if mean > 0.0 { ((strongest / mean - 1.2) / 2.5).clamp(0.0, 1.0) } else { 0.0 }))
}

// the best chain of evenly spaced beats that lands on the hits, each then nudged onto its peak
fn track_beats(onset: &[f32], bpm: f32) -> Vec<f64> {
    let period = 60.0 * FPS / bpm;
    let (longest, shortest) = ((2.0 * period).round() as usize, ((period / 2.0).round() as usize).max(1));
    let penalty: Vec<f32> = (0..=longest).map(|d| if d == 0 { 0.0 } else { -400.0 * (d as f32 / period).ln().powi(2) }).collect();
    let mut score = vec![0.0f32; onset.len()];
    let mut back = vec![usize::MAX; onset.len()];
    for t in 0..onset.len() {
        let mut best = 0.0;
        if t >= shortest {
            for from in t.saturating_sub(longest)..=t - shortest {
                let here = score[from] + penalty[t - from];
                if here > best {
                    (best, back[t]) = (here, from);
                }
            }
        }
        score[t] = onset[t] + best;
    }
    let tail = onset.len().saturating_sub(period.round() as usize);
    let mut at = (tail..onset.len()).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
    let mut beats = Vec::new();
    loop {
        let near = |i: usize| onset.get(i).copied().unwrap_or(0.0);
        beats.push(frame_to_ms(at as f32 + between(if at > 0 { near(at - 1) } else { 0.0 }, near(at), near(at + 1))));
        if back[at] == usize::MAX {
            break;
        }
        at = back[at];
    }
    beats.reverse();
    beats
}

fn key_of(chroma: &[f32; 12]) -> (Option<(u8, bool)>, f32) {
    const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    if chroma.iter().sum::<f32>() <= 0.0 {
        return (None, 0.0);
    }
    let fit = |shape: &[f32; 12], root: usize| {
        let (mx, my) = (chroma.iter().sum::<f32>() / 12.0, shape.iter().sum::<f32>() / 12.0);
        let (mut top, mut xx, mut yy) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let (x, y) = (chroma[(i + root) % 12] - mx, shape[i] - my);
            (top, xx, yy) = (top + x * y, xx + x * x, yy + y * y);
        }
        if xx == 0.0 { 0.0 } else { top / (xx * yy).sqrt() }
    };
    let mut best = (None, -1.0f32);
    for root in 0..12 {
        for (minor, shape) in [(false, &MAJOR), (true, &MINOR)] {
            let score = fit(shape, root);
            if score > best.1 {
                best = (Some((root as u8, minor)), score);
            }
        }
    }
    (best.0, best.1.clamp(0.0, 1.0))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // a made-up dance track: kick on every beat, clap on two and four, hats, a bass note and a chord that change each bar, with a quiet intro and a break
    pub fn made_up(rate: u32, bpm: f64, secs: f64, root: f64, offset: f64) -> Vec<f32> {
        let beat = 60.0 / bpm;
        let mut noise = 12345u32;
        (0..(secs * f64::from(rate)) as usize)
            .map(|i| {
                let t = i as f64 / f64::from(rate) - offset;
                if t < 0.0 {
                    return 0.0;
                }
                let n = (t / beat) as usize;
                let into = t - n as f64 * beat;
                let bar = n / 4;
                let full = bar >= 8 && !(24..32).contains(&bar);
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = f64::from(noise >> 9) / 4_194_304.0 - 1.0;
                let step = [0.0, 9.0, 5.0, 7.0][bar % 4];
                let hz = root * 2f64.powf(step / 12.0);
                let tone = |hz: f64| (std::f64::consts::TAU * hz * t).sin();
                let third = if bar % 4 == 1 { 3.0 } else { 4.0 };
                let chord = tone(hz * 4.0) + tone(hz * 4.0 * 2f64.powf(third / 12.0)) + tone(hz * 4.0 * 2f64.powf(7.0 / 12.0));
                let mut out = 0.05 * chord;
                if full {
                    out += 0.5 * (-into * 18.0).exp() * (std::f64::consts::TAU * (50.0 * into + 6.0 * (1.0 - (-into * 40.0).exp()))).sin();
                    out += 0.16 * tone(hz);
                    if n % 2 == 1 {
                        out += 0.22 * (-into * 25.0).exp() * hiss;
                    }
                }
                let half = into % (beat / 2.0);
                out += 0.06 * (-half * 90.0).exp() * hiss;
                out as f32
            })
            .collect()
    }

    pub fn heard(bpm: f64, secs: f64, root: f64, offset: f64) -> Heard {
        let mut listener = Listener::default();
        listener.feed(&made_up(RATE, bpm, secs, root, offset));
        listener.finish().unwrap()
    }

    #[test]
    fn hears_tempo_beats_bars_and_key() {
        for (bpm, root, offset) in [(124.0, 55.0, 0.0), (97.0, 65.4, 0.35), (140.0, 58.27, 0.1)] {
            let h = heard(bpm, 100.0, root, offset);
            assert!((h.bpm.unwrap() - bpm as f32).abs() < 0.6, "{bpm}: {:?}", h.bpm);
            assert!(h.steady());
            // the fitted beats sit on the real ones
            let beat = 60_000.0 / bpm;
            let off = |ms: f64| { let x = (ms - offset * 1000.0).rem_euclid(beat); x.min(beat - x) };
            for at in [30_000.0, 50_000.0, 70_000.0] {
                let grid = h.grid(at).unwrap();
                assert!((grid.period - beat).abs() < 1.0 && off(grid.snap(at)) < 12.0, "{bpm} at {at}: {} {}", grid.period, off(grid.snap(at)));
            }
            // and most bars start on the one
            let ones = h.bar_starts().iter().filter(|b| { let x = (*b - offset * 1000.0).rem_euclid(beat * 4.0); x.min(beat * 4.0 - x) < 60.0 }).count();
            assert!(ones * 10 > h.bars.len() * 8, "{bpm}: {ones} of {}", h.bars.len());
            // the beat coming in is louder than the start, and starts a section
            let drop = offset * 1000.0 + beat * 32.0;
            assert!(h.energy_around(drop + 4000.0, 3000.0) > h.energy_around(drop - 4000.0, 3000.0) + 0.15);
            assert!(h.sections.iter().any(|s| (h.bar_starts()[*s] - drop).abs() < beat * 4.5), "{bpm}: {:?}", h.sections);
        }
    }

    #[test]
    fn keys_that_mix() {
        let (c, am, g, f_sharp) = ((0, false), (9, true), (7, false), (6, false));
        assert_eq!((key_steps(c, c), key_steps(c, am), key_steps(c, g), key_steps(c, f_sharp)), (0, 1, 1, 6));
    }

    #[test]
    fn silence_and_scraps_are_left_alone() {
        let mut short = Listener::default();
        short.feed(&vec![0.1; RATE as usize * 3]);
        assert!(short.finish().is_none());
        let mut silent = Listener::default();
        silent.feed(&vec![0.0; RATE as usize * 20]);
        assert!(!silent.finish().unwrap().steady());
    }
}
