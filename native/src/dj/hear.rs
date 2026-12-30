// listens to a whole song the way a dj would before playing it, its beat, bars, sections, key, voice and energy (the phone's CrossmixAnalysis.kt)

use super::lines::Line;
use super::{bars, count};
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
// a longer look for notes, since the one that finds beats can't tell two low notes apart
const WIDE: usize = 4096;
const WIDE_HOP: usize = 1024;
// where the mixer splits bass, body and air
const SPLITS: [f32; 2] = [220.0, 2600.0];
const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

// how one beat sounds, so two moments can be laid side by side before either is played
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Beat {
    // how much of each note from C there is, one long altogether
    pub notes: [f32; 12],
    // the power of its bass, body and air
    pub power: [f32; 3],
    // how hard it's hit on each of its four sixteenths, the kick's and then the hats', the song's usual being 1
    pub hits: [f32; 8],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heard {
    pub length_ms: f64,
    pub bpm: Option<f32>,
    // how sure the tempo is, nothing is beat-matched to it below 0.35
    pub sure: f32,
    pub beats: Vec<f64>,
    // beats in a bar, 3 for a waltz or a dadra, and 0 or 4 for everything else
    pub meter: usize,
    // the beats that start a bar, then the bars that start a section
    pub bars: Vec<usize>,
    pub sections: Vec<usize>,
    // each beat's sound, and how much each bar is the part people remember, 0 to 1 within the song
    pub sound: Vec<Beat>,
    pub hook: Vec<f32>,
    // the root note from C, and whether it's minor
    pub key: Option<(u8, bool)>,
    pub key_sure: f32,
    pub starts_ms: f64,
    pub ends_ms: f64,
    // one value per second, all 0 to 1
    pub energy: Vec<f32>,
    pub bass: Vec<f32>,
    pub vocal: Vec<f32>,
    // whether that came from the voice itself, and isn't the first guess
    pub voiced: bool,
    // every line that's sung, in order
    pub lines: Vec<Line>,
    // whether they were held against the written words
    pub worded: bool,
    // the seconds with nothing to dance to: silence, clapping, or someone only talking
    pub bare: Vec<bool>,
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
    pub fn meter(&self) -> usize {
        if self.meter == 3 { 3 } else { 4 }
    }

    // what the model heard put in place of the first guess at where it's sung
    pub fn with_voice(mut self, vocal: Vec<f32>, bare: &[bool]) -> Self {
        (self.vocal, self.voiced) = (vocal, true);
        self.hook = hooks(&self.bars, &self.beats, &self.sound, &self.vocal);
        self.bare.iter_mut().zip(bare).for_each(|(a, b)| *a |= b);
        self.trim();
        self
    }

    // a song starts and ends with its music, whatever is said or clapped around it
    fn trim(&mut self) {
        // a breath between two phrases isn't a hole
        let mut at = 0;
        while at < self.bare.len() {
            let long = self.bare[at..].iter().take_while(|b| **b).count();
            if long < 3 {
                self.bare[at..at + long].fill(false);
            }
            at += long.max(1);
        }
        let Some(first) = self.bare.iter().position(|b| !b) else { return };
        let last = self.bare.iter().rposition(|b| !b).unwrap_or(first) + 1;
        if first > 0 {
            self.starts_ms = self.starts_ms.max(first as f64 * 1000.0);
        }
        if last < self.bare.len() {
            self.ends_ms = self.ends_ms.min(last as f64 * 1000.0);
        }
    }

    // where the music next stops between two moments
    pub fn stops(&self, from: f64, to: f64) -> Option<f64> {
        let at = |ms: f64| ((ms.max(0.0) / 1000.0) as usize).min(self.bare.len());
        self.bare[at(from)..at(to).max(at(from))].iter().position(|b| *b).map(|i| (at(from) + i) as f64 * 1000.0)
    }

    pub fn steady(&self) -> bool {
        self.bpm.is_some() && self.sure >= 0.35 && self.beats.len() >= 16
    }

    pub fn bar_starts(&self) -> Vec<f64> {
        self.bars.iter().map(|b| self.beats[*b]).collect()
    }

    // the beat nearest a moment
    pub fn beat_at(&self, ms: f64) -> usize {
        let after = self.beats.partition_point(|b| *b < ms).min(self.beats.len().saturating_sub(1));
        let before = after.saturating_sub(1);
        if self.beats.get(after).is_none_or(|b| (b - ms).abs() < (self.beats[before] - ms).abs()) { after } else { before }
    }

    // the parts of this song somebody kept are the ones it's remembered for
    pub fn loving(mut self, loved: &[(String, f64, f64)], id: &str) -> Self {
        for (_, from, to) in loved.iter().filter(|l| l.0 == id) {
            for (bar, hook) in self.bars.iter().zip(&mut self.hook) {
                if (*from - 500.0..*to).contains(&self.beats[*bar]) {
                    *hook = 1.0;
                }
            }
        }
        self
    }

    // how memorable the bars between two moments are, the middling half with no bars to go by
    pub fn hook_over(&self, from: f64, to: f64) -> f32 {
        let at = |ms: f64| self.bars.partition_point(|b| self.beats[*b] < ms - 100.0);
        let (from, to) = (at(from), at(to).min(self.hook.len()));
        if from >= to { 0.5 } else { self.hook[from..to].iter().sum::<f32>() / (to - from) as f32 }
    }

    // the power of its bass, body and air over so many beats from this one
    pub fn power_over(&self, from: usize, beats: usize) -> [f32; 3] {
        let span = &self.sound[from.min(self.sound.len())..(from + beats).min(self.sound.len())];
        std::array::from_fn(|b| span.iter().map(|s| s.power[b]).sum::<f32>() / span.len().max(1) as f32)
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
        self.line(ms, 12).map(|l| l.0)
    }

    // where the beat nearest a moment really falls, from the few either side of it, which goes along with a drummer who breathes
    pub fn beat_near(&self, ms: f64) -> Option<f64> {
        self.line(ms, 4).map(|(grid, nth)| grid.first + nth * grid.period)
    }

    // a line through so many beats either side, and which of them is the nearest
    fn line(&self, ms: f64, span: usize) -> Option<(Grid, f64)> {
        if self.beats.len() < 4 {
            return None;
        }
        let at = self.beats.partition_point(|b| *b < ms);
        let at = (at.saturating_sub(1)..=at.min(self.beats.len() - 1)).min_by(|a, b| (self.beats[*a] - ms).abs().total_cmp(&(self.beats[*b] - ms).abs()))?;
        let from = at.saturating_sub(span);
        let near = &self.beats[from..(at + span + 1).min(self.beats.len())];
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
        (period > 200.0 && period < 1500.0).then(|| (Grid { first: (sy - period * sx) / n, period }, (at - from) as f64))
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
    wide: Arc<dyn RealToComplex<f32>>,
    wide_held: Vec<f32>,
    // notes and three powers for each longer look
    looks: Vec<([f32; 12], [f32; 3])>,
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
    flux: Vec<f32>,
    lead: Vec<f32>,
    share: Vec<f32>,
    tonal: Vec<f32>,
    frames: bars::Frames,
    // the picture for the one that counts beats
    count: count::Look,
}

impl Default for Listener {
    fn default() -> Self {
        let mut planner = RealFftPlanner::new();
        let (fft, wide) = (planner.plan_fft_forward(FRAME), planner.plan_fft_forward(WIDE));
        let hz = |bin: usize| bin as f32 * RATE as f32 / FRAME as f32;
        let band_of: Vec<usize> = (0..BINS).map(|b| [160.0, 600.0, 3000.0].iter().position(|edge| hz(b) < *edge).unwrap_or(3)).collect();
        let mut band_bins = [0.0; 4];
        band_of.iter().skip(1).for_each(|b| band_bins[*b] += 1.0);
        let pitch_of = (0..BINS).map(|b| (55.0..=5000.0).contains(&hz(b)).then(|| ((69.0 + 12.0 * (hz(b) / 440.0).log2()).round() as i32).rem_euclid(12) as usize)).collect();
        Self {
            wide,
            wide_held: Vec::new(),
            looks: Vec::new(),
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
            flux: Vec::new(),
            lead: Vec::new(),
            share: Vec::new(),
            tonal: Vec::new(),
            frames: bars::Frames::default(),
            fft,
            count: count::Look::default(),
        }
    }
}

impl Listener {
    // mono at RATE
    pub fn feed(&mut self, samples: &[f32]) {
        self.total += samples.len() as u64;
        self.count.feed(samples);
        self.held.extend_from_slice(samples);
        let mut at = 0;
        while self.held.len() - at >= FRAME {
            self.frame(at);
            at += HOP;
        }
        self.held.drain(..at);
        self.wide_held.extend_from_slice(samples);
        let mut at = 0;
        while self.wide_held.len() - at >= WIDE {
            let look = self.look(at);
            self.looks.push(look);
            at += WIDE_HOP;
        }
        self.wide_held.drain(..at);
    }

    // the notes sounding around here and how its power is spread
    fn look(&self, at: usize) -> ([f32; 12], [f32; 3]) {
        let mut real: Vec<f32> = self.wide_held[at..at + WIDE].iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WIDE as f32).cos())).collect();
        let mut spectrum = self.wide.make_output_vec();
        // only fails on wrong lengths, and these are the planner's own
        let _ = self.wide.process(&mut real, &mut spectrum);
        let hz = |bin: usize| bin as f32 * RATE as f32 / WIDE as f32;
        let size: Vec<f32> = spectrum.iter().map(|v| v.norm_sqr()).collect();
        let mut power = [0.0; 3];
        size.iter().enumerate().skip(1).for_each(|(b, p)| power[SPLITS.iter().filter(|s| hz(b) >= **s).count()] += p / (WIDE * WIDE) as f32);
        let mut notes = [0.0; 12];
        for b in (110.0 / hz(1)) as usize..(2500.0 / hz(1)) as usize {
            // a note stands up out of what's around it, where drums and hiss lie flat
            let around = size[b - 8..=b + 8].iter().sum::<f32>() / 17.0;
            if size[b] > size[b - 1] && size[b] >= size[b + 1] && size[b] > around * 2.0 {
                let exact = b as f32 + between(size[b - 1].ln(), size[b].ln(), size[b + 1].ln());
                notes[((69.0 + 12.0 * (hz(1) * exact / 440.0).log2()).round() as i32).rem_euclid(12) as usize] += size[b].sqrt().sqrt();
            }
        }
        (notes, power)
    }

    // how each beat sounds, from the looks and hits that fall in it
    fn sounds(&self, beats: &[f64], beat_frames: &[usize]) -> Vec<Beat> {
        let usual = |v: &[f32]| (v.iter().sum::<f32>() / v.len().max(1) as f32).max(1e-6);
        let (kick, snap) = (usual(&self.frames.kick), usual(&self.frames.snap));
        let look_at = |ms: f64| (((ms * f64::from(RATE) / 1000.0 - WIDE as f64 / 2.0) / WIDE_HOP as f64).round().max(0.0) as usize).min(self.looks.len());
        (0..beats.len())
            .map(|i| {
                let next = beats.get(i + 1).copied().unwrap_or(beats[i] * 2.0 - beats[i.saturating_sub(1)]);
                let from = look_at(beats[i]).min(self.looks.len().saturating_sub(1));
                let looks = &self.looks[from..look_at(next).max(from + 1).min(self.looks.len())];
                let mut out = Beat::default();
                for (notes, power) in looks {
                    out.notes.iter_mut().zip(notes).for_each(|(a, b)| *a += b);
                    out.power.iter_mut().zip(power).for_each(|(a, b)| *a += b / looks.len() as f32);
                }
                let long = out.notes.iter().map(|v| v * v).sum::<f32>().sqrt();
                out.notes.iter_mut().for_each(|v| *v = if long > 0.0 { *v / long } else { 0.0 });
                let last = self.frames.kick.len() - 1;
                let until = beat_frames.get(i + 1).copied().unwrap_or(last);
                for step in 0..4 {
                    let at = beat_frames[i] + (until.saturating_sub(beat_frames[i])) * step / 4;
                    let near = |v: &[f32]| v[at.saturating_sub(1).min(last)..=(at + 1).min(last)].iter().fold(0.0f32, |a, b| a.max(*b));
                    (out.hits[step], out.hits[step + 4]) = (near(&self.frames.kick) / kick, near(&self.frames.snap) / snap);
                }
                out
            })
            .collect()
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
        // the listener that has learnt from thousands of songs counts first, and the plain one only where that hears no beat
        let look = std::mem::take(&mut self.count);
        let said = if counting() { look.count() } else { Vec::new() };
        let (tempo, beats, firsts) = match counted(&said, &onset) {
            Some((bpm, sure, beats, firsts)) => (Some((bpm, sure)), beats, Some(firsts)),
            None => {
                let tempo = tempo(&onset);
                // nothing that was only guessed at is worth laying another song on
                let tempo = tempo.map(|(bpm, sure)| (bpm, if said.is_empty() { sure } else { sure * 0.5 }));
                (tempo, tempo.map_or(Vec::new(), |(bpm, _)| track_beats(&evened(&onset), bpm)), None)
            }
        };
        self.frames.onset = onset;
        let f = &self.frames;
        let beat_frames: Vec<usize> = beats.iter().map(|b| ms_to_frame(*b, f.rms.len())).collect();
        let (meter, bars, sections) = bars::find(&beat_frames, f, firsts.as_deref());
        let sound = self.sounds(&beats, &beat_frames);
        // from the long looks, since in the short ones a bin is wider than a note and every song came out in f or c
        let mut notes = [0.0; 12];
        self.looks.iter().for_each(|(look, _)| notes.iter_mut().zip(look).for_each(|(a, b)| *a += b));
        let (key, key_sure) = key_of(&notes);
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
        // clapping is as loud as music, but it's noise from end to end with no bass under it
        let tonal: Vec<f32> = (0..seconds).map(|s| mean(&self.tonal, s)).collect();
        let bare = (0..seconds).map(|s| db[s] < peak - 32.0 || tonal[s] < 0.5 && mean(&f.low, s) < 0.04).collect();
        let vocal = self.voices(seconds);
        let hook = hooks(&bars, &beats, &sound, &vocal);
        let mut heard = Heard {
            worded: false,
            meter,
            bare,
            sound,
            hook,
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
            vocal,
            voiced: false,
            lines: Vec::new(),
            loud_db,
            peak_db: peak,
            beats,
            energy,
            bass,
        };
        heard.trim();
        Some(heard)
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

// how much each bar belongs to the part people remember, which is the one a song keeps coming back to, sung more often than not, however loud it is
fn hooks(bars: &[usize], beats: &[f64], sound: &[Beat], vocal: &[f32]) -> Vec<f32> {
    // eight bars are a phrase, and a match this near is only the same phrase going on
    const PHRASE: usize = 8;
    let n = bars.len();
    if n < PHRASE * 3 {
        return vec![0.5; n];
    }
    // each bar by its notes and its drums, taken away from what the whole song shares
    const WIDTH: usize = 12 * 2 + 8;
    let mut each: Vec<[f32; WIDTH]> = bars
        .iter()
        .map(|b| {
            let mut out = [0.0; WIDTH];
            for (k, beat) in sound[*b..(b + 4).min(sound.len())].iter().enumerate() {
                (0..12).for_each(|i| out[i + 12 * (k / 2)] += beat.notes[i]);
                (0..8).for_each(|i| out[24 + i] += beat.hits[i].min(6.0) * 0.12);
            }
            out
        })
        .collect();
    let shared: [f32; WIDTH] = std::array::from_fn(|i| each.iter().map(|v| v[i]).sum::<f32>() / n as f32);
    each.iter_mut().for_each(|v| v.iter_mut().zip(shared).for_each(|(a, b)| *a -= b));
    let dot = |a: usize, b: usize| each[a].iter().zip(&each[b]).map(|(x, y)| x * y).sum::<f32>();
    let last = n - PHRASE;
    let size: Vec<f32> = (0..=last).map(|a| (0..PHRASE).map(|k| dot(a + k, a + k)).sum::<f32>().sqrt().max(1e-6)).collect();
    let again: Vec<f32> = (0..=last)
        .map(|a| {
            let mut found: Vec<f32> = (0..=last).filter(|b| a.abs_diff(*b) >= PHRASE).map(|b| (0..PHRASE).map(|k| dot(a + k, b + k)).sum::<f32>() / size[a] / size[b]).collect();
            found.sort_unstable_by(|a, b| b.total_cmp(a));
            let top = &found[..found.len().min(3)];
            top.iter().sum::<f32>() / top.len().max(1) as f32
        })
        .collect();
    // a bar is as good as the best phrases it's part of
    let of_bar: Vec<f32> = (0..n).map(|i| (i.saturating_sub(PHRASE - 1)..=i.min(last)).map(|a| again[a]).fold(f32::MIN, f32::max)).collect();
    let sung: Vec<f32> = (0..n).map(|i| average(vocal, beats[bars[i]] + 1000.0, 3000.0)).collect();
    placed(of_bar).iter().zip(sung).map(|(a, v)| a * 0.75 + v * 0.25).collect()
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
    // counted in fours, and in threes, which has to be clearly better since a song with a kick on every beat fits both
    // and each beat of three has to be there, or it's only a syncopated bar of four cut in three
    let ways = |lag: usize| {
        let one = 0.6 * near(lag, 1).1;
        let three = near(lag, 3).1;
        (one + 0.8 * near(lag, 2).1 + near(lag, 4).1 + 0.8 * near(lag, 8).1, if one > 0.36 * three { 0.95 * (one + 1.3 * three + 1.3 * near(lag, 6).1) } else { 0.0 })
    };
    let score = |lag: usize| {
        let (fours, threes) = ways(lag);
        fours.max(threes) * (-0.5 * ((60.0 * FPS / lag as f32 / 120.0).log2() / 0.9).powi(2)).exp()
    };
    let best = (shortest..=longest).max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    if score(best) <= 0.0 {
        return None;
    }
    let (fours, threes) = ways(best);
    let threes = threes > fours;
    // a bar later is three or four times as exact as a beat later
    let count = if threes { 3 } else { 4 };
    let (at, bar) = near(best, count);
    let mut bpm = count as f32 * 60.0 * FPS / (at as f32 + between(alike[at - 1], alike[at], alike[at + 1]));
    // half or double the beat would no longer land on every bar of three
    while bpm < 78.0 && !threes {
        bpm *= 2.0;
    }
    while bpm > 168.0 && !threes {
        bpm /= 2.0;
    }
    let mean = alike[shortest..=longest].iter().sum::<f32>() / (longest - shortest + 1) as f32;
    let strongest = bar.max(near(best, 1).1).max(near(best, 2).1);
    Some((bpm, if mean > 0.0 { ((strongest / mean - 1.2) / 2.5).clamp(0.0, 1.0) } else { 0.0 }))
}

// made-up songs in tests are counted the plain way, which takes no time, unless the test is about counting
#[cfg(test)]
thread_local!(pub static COUNTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

fn counting() -> bool {
    #[cfg(test)]
    return COUNTS.get() || std::env::var("MOCHY_COUNT_ALL").is_ok();
    #[cfg(not(test))]
    true
}

// a steady count from how much of a beat each moment is said to be: the tempo, how sure it is, the beats, and how much of a first beat each of them is
fn counted(said: &[[f32; 2]], onset: &[f32]) -> Option<(f32, f32, Vec<f64>, Vec<f32>)> {
    const REACH: usize = 3;
    if said.is_empty() {
        return None;
    }
    let likely = |v: f32| 1.0 / (1.0 + (-v).exp());
    let peak = |t: usize| said[t][0] > 0.0 && (t.saturating_sub(REACH)..=(t + REACH).min(said.len() - 1)).all(|n| said[n][0] < said[t][0] || n >= t && said[n][0] == said[t][0]);
    let heard: Vec<f32> = (0..said.len()).filter(|t| peak(*t)).map(|t| t as f32 / count::PACE as f32).collect();
    let mut gaps: Vec<f32> = heard.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.len() < 16 {
        return None;
    }
    gaps.sort_unstable_by(f32::total_cmp);
    let usual = gaps[gaps.len() / 2];
    // over a few beats at a time, since one is only known to the nearest fiftieth of a second
    let mut runs: Vec<f32> = heard.windows(9).map(|w| (w[8] - w[0]) / 8.0).filter(|p| (p / usual - 1.0).abs() < 0.12).collect();
    if runs.len() < 8 {
        return None;
    }
    runs.sort_unstable_by(f32::total_cmp);
    let mut bpm = 60.0 / runs[runs.len() / 2];
    while bpm < 66.0 {
        bpm *= 2.0;
    }
    while bpm > 200.0 {
        bpm /= 2.0;
    }
    let at = |frame: usize| (frame_to_ms(frame as f32) * count::PACE as f64 / 1000.0) as f32;
    let moment = |t: f32, which: usize| {
        let (i, f) = (t.max(0.0) as usize, t.max(0.0).fract());
        let v = |i: usize| said.get(i).map_or(0.0, |s| likely(s[which]));
        v(i) + (v(i + 1) - v(i)) * f
    };
    // a first beat counts for more, so half as many beats still land on it
    let strength: Vec<f32> = (0..onset.len()).map(|i| moment(at(i), 0) * (1.0 + 0.5 * moment(at(i), 1))).collect();
    let mut beats = track_beats(&strength, bpm);
    let near = |beat: f64, which: usize| { let t = (beat * count::PACE as f64 / 1000.0).round() as usize; (t.saturating_sub(2)..=t + 2).filter_map(|t| said.get(t)).map(|s| s[which]).fold(-20.0, f32::max) };
    let found = beats.iter().filter(|b| near(**b, 0) > -0.8).count() as f32 / beats.len().max(1) as f32;
    let firsts = beats.iter().map(|b| near(*b, 1)).collect();
    // it says when to within a fiftieth of a second, and the hit itself says exactly
    for beat in &mut beats {
        let frame = ms_to_frame(*beat, onset.len());
        let (from, to) = (frame.saturating_sub(3), (frame + 3).min(onset.len() - 1));
        let best = (from..=to).max_by(|a, b| onset[*a].total_cmp(&onset[*b])).unwrap_or(frame);
        let around = &onset[frame.saturating_sub(20)..(frame + 20).min(onset.len())];
        if onset[best] > 2.0 * around.iter().sum::<f32>() / around.len() as f32 {
            let v = |i: usize| onset.get(i).copied().unwrap_or(0.0);
            *beat = frame_to_ms(best as f32 + between(if best > 0 { v(best - 1) } else { 0.0 }, v(best), v(best + 1)));
        }
    }
    Some((bpm, ((found - 0.35) / 0.45).clamp(0.0, 1.0), beats, firsts))
}

// each hit against the ones around it, so one crash doesn't make the rest of the song look silent and a quiet verse still counts
fn evened(onset: &[f32]) -> Vec<f32> {
    let half = (FPS * 3.0) as usize;
    let mut sums = vec![0.0f64; onset.len() + 1];
    onset.iter().enumerate().for_each(|(i, v)| sums[i + 1] = sums[i] + f64::from(*v));
    let usual = sums[onset.len()] / onset.len().max(1) as f64;
    (0..onset.len())
        .map(|i| {
            let (from, to) = (i.saturating_sub(half), (i + half).min(onset.len()));
            let near = ((sums[to] - sums[from]) / (to - from) as f64).max(usual * 0.25).max(1e-9);
            (f64::from(onset[i]) / near / 8.0).min(1.5) as f32
        })
        .collect()
}

// the best chain of evenly spaced beats that lands on the hits, each then nudged onto its peak
fn track_beats(onset: &[f32], bpm: f32) -> Vec<f64> {
    let period = 60.0 * FPS / bpm;
    let (longest, shortest) = ((2.0 * period).round() as usize, ((period / 2.0).round() as usize).max(1));
    // a beat rarely lasts a whole number of frames, and rounding it isn't the song's fault, so the nearest length costs nothing
    let nearest = (period.round() / period).ln().powi(2);
    let penalty: Vec<f32> = (0..=longest).map(|d| if d == 0 { 0.0 } else { -400.0 * ((d as f32 / period).ln().powi(2) - nearest).max(0.0) }).collect();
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
        made_up_in(4, rate, bpm, secs, root, offset)
    }

    // the same counted in threes, low on the one and high on the others
    pub fn made_up_in(meter: usize, rate: u32, bpm: f64, secs: f64, root: f64, offset: f64) -> Vec<f32> {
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
                let bar = n / meter;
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
                    let kick = if meter == 4 || n % meter == 0 { 0.5 } else { 0.0 };
                    out += kick * (-into * 18.0).exp() * (std::f64::consts::TAU * (50.0 * into + 6.0 * (1.0 - (-into * 40.0).exp()))).sin();
                    out += 0.16 * tone(hz);
                    if if meter == 4 { n % 2 == 1 } else { n % meter != 0 } {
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

    // a crash far louder than the rest used to leave a song with a single beat
    #[test]
    fn one_crash_doesnt_hide_the_beat() {
        let mut song: Vec<f32> = made_up(RATE, 128.0, 60.0, 55.0, 0.0).iter().map(|v| v * 0.02).collect();
        let at = RATE as usize * 55;
        (0..6000).for_each(|i| song[at + i] += (i as f32 * 12.9898).sin() * 43_758.547 % 1.0 * (-(i as f32) / 1500.0).exp());
        let mut listener = Listener::default();
        listener.feed(&song);
        let h = listener.finish().unwrap();
        assert!((h.bpm.unwrap() - 128.0).abs() < 0.6 && h.beats.len() > 110, "{:?} with {} beats", h.bpm, h.beats.len());
    }

    #[test]
    fn the_one_that_has_learnt_counts_the_bars() {
        COUNTS.set(true);
        let h = heard(126.0, 34.0, 55.0, 0.1);
        assert!((h.bpm.unwrap() - 126.0).abs() < 0.7 && h.steady() && h.meter() == 4, "{:?} {}", h.bpm, h.sure);
        let bar = 240.0 / 126.0;
        let ones = h.bar_starts().iter().filter(|b| { let x = (*b / 1000.0 - 0.1) / bar; (x - x.round()).abs() * bar < 0.05 }).count();
        assert!(h.bars.len() >= 16 && ones + 1 >= h.bars.len(), "{ones} of {}", h.bars.len());
    }

    // four parts of eight bars, each with its own chords: a verse, a chorus that comes back softly, and one loud part heard only once
    pub fn with_a_chorus(rate: u32, bpm: f64) -> Vec<f32> {
        const PARTS: [(usize, f64); 9] = [(0, 0.5), (1, 0.6), (2, 0.5), (1, 0.6), (3, 1.0), (4, 0.6), (1, 0.6), (5, 0.5), (6, 0.5)];
        const CHORDS: [[f64; 4]; 7] = [[0.0, 0.0, 5.0, 5.0], [9.0, 5.0, 0.0, 7.0], [2.0, 2.0, 7.0, 7.0], [4.0, 9.0, 2.0, 7.0], [5.0, 4.0, 2.0, 0.0], [0.0, 2.0, 0.0, 2.0], [7.0, 7.0, 5.0, 5.0]];
        let beat = 60.0 / bpm;
        (0..(beat * 4.0 * 8.0 * PARTS.len() as f64 * f64::from(rate)) as usize)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let n = (t / beat) as usize;
                let into = t - n as f64 * beat;
                let (part, loud) = PARTS[(n / 32).min(PARTS.len() - 1)];
                let hz = 220.0 * 2f64.powf(CHORDS[part][n / 4 % 4] / 12.0);
                let tone = |hz: f64| (std::f64::consts::TAU * hz * t).sin();
                let kick = 0.5 * (-into * 18.0).exp() * (std::f64::consts::TAU * (50.0 * into + 6.0 * (1.0 - (-into * 40.0).exp()))).sin();
                (loud * (0.09 * (tone(hz) + tone(hz * 1.25) + tone(hz * 1.5)) + kick)) as f32
            })
            .collect()
    }

    #[test]
    fn the_part_a_song_comes_back_to_beats_the_loudest_one() {
        let mut listener = Listener::default();
        listener.feed(&with_a_chorus(RATE, 120.0));
        let h = listener.finish().unwrap();
        let part = |n: usize| h.hook_over(n as f64 * 16_000.0 + 1000.0, n as f64 * 16_000.0 + 15_000.0);
        for chorus in [1, 3, 6] {
            for other in [2, 4, 5, 7] {
                assert!(part(chorus) > part(other) + 0.25, "part {chorus} {:.2} over part {other} {:.2}", part(chorus), part(other));
            }
        }
        // though the one heard once is the loudest
        assert!(h.energy_around(72_000.0, 8000.0) > h.energy_around(24_000.0, 8000.0));
    }

    #[test]
    fn the_key_moves_with_the_song() {
        // the same song played in every key there is, a minor one counted as the major one that shares its notes
        let major = |step: u8| heard(120.0, 30.0, 220.0 * 2f64.powf(f64::from(step) / 12.0), 0.0).key.map(|(root, minor)| (root + if minor { 3 } else { 0 }) % 12).unwrap();
        let first = major(0);
        for step in 1..12 {
            assert_eq!(major(step), (first + step) % 12, "{step} up");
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

    #[test]
    fn a_waltz_is_counted_in_threes_and_a_beat_in_fours() {
        for (bpm, meter) in [(96.0, 3), (140.0, 3), (150.0, 3), (96.0, 4), (124.0, 4), (150.0, 4)] {
            let mut listener = Listener::default();
            listener.feed(&made_up_in(meter, RATE, bpm, 90.0, 55.0, 0.1));
            let h = listener.finish().unwrap();
            assert_eq!(h.meter(), meter, "{bpm} in {meter} heard at {:?}", h.bpm);
            assert!((h.bpm.unwrap() - bpm as f32).abs() < 1.0, "{bpm} in {meter}: {:?}", h.bpm);
            let bar = 60_000.0 / bpm * meter as f64;
            let ones = h.bar_starts().iter().filter(|b| { let x = (*b - 100.0).rem_euclid(bar); x.min(bar - x) < 60.0 }).count();
            assert!(ones * 10 > h.bars.len() * 8, "{bpm} in {meter}: {ones} of {}", h.bars.len());
        }
    }

    #[test]
    fn holes_and_talk_are_left_out() {
        let bare = |on: &[std::ops::Range<usize>]| (0..60).map(|s| on.iter().any(|r| r.contains(&s))).collect::<Vec<_>>();
        let h = Heard { length_ms: 60_000.0, ends_ms: 60_000.0, bare: vec![false; 60], ..Heard::default() }.with_voice(vec![0.0; 60], &bare(&[0..8, 20..21, 30..36, 50..60]));
        assert_eq!((h.starts_ms, h.ends_ms), (8000.0, 50_000.0));
        // one quiet second is only a breath
        assert_eq!(h.stops(10_000.0, 28_000.0), None);
        assert_eq!(h.stops(10_000.0, 45_000.0), Some(30_000.0));
    }
}
