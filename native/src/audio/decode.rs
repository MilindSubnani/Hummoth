// one long-lived thread that turns the current song into samples at the speaker's rate, fades into the next one, and keeps the ring topped up

use super::stems::Stems;
use super::stream::{Reader, StreamBuffer};
use super::touch;
use super::Shared;
use crate::dj::deck::{limit, Side, Stretch, Tone};
use crate::dj::hear::{self, Heard};
use crate::dj::judge::{judge, Judged};
use crate::dj::moves::Move;
use crate::dj::extras::{Extra, Kind};
use crate::dj::plan::Mix;
use crate::dj::lines::{self, Line, Moment};
use crate::dj::split;
use rtrb::Producer;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use std::f32::consts::FRAC_PI_2;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

// the resampler takes the song this many frames at a time
const CHUNK: usize = 1024;

// the next song only opens once this much of it has arrived, so opening it never stalls the one still playing
const NEXT_READY_BYTES: usize = 192 * 1024;

// a frame inside here is the song in stereo, its voice, drums and bass in stereo, and whether those three are known
pub(crate) const WIDE: usize = 9;

// how the dj brings the next song in, and the bass and treble it gets in db
#[derive(Clone)]
pub(crate) struct Mixed {
    pub mix: Mix,
    pub tone: (f32, f32),
    // db that brings it level with the song it follows, eased away once it's alone
    pub trim: f32,
    // this song and the next taken apart where they meet, filled in while the mix is still to come
    pub parts: [PartsSlot; 2],
    // the singers' change once more, from their own voices
    pub fine: FineSlot,
}

pub(crate) type FineSlot = Arc<OnceLock<Fine>>;

// what's only known once two songs have been taken apart: to the hundredth of a second where each line begins and ends
pub(crate) struct Fine {
    hands: crate::dj::hands::Hands,
    carry: f32,
    // no breath was found to change on after all
    pub cut: bool,
    // the lines in the stretch of each song that was looked at
    pub lines: [(f64, f64, Vec<Line>); 2],
}

// moves the singers' change to where their lines really end and begin, going by the plan for who is a singer and who only shouts behind them
pub(crate) fn settle(mix: &Mix, parts: [&Parts; 2]) -> Option<Fine> {
    mix.hands?;
    let mut mix = mix.clone();
    let heard: [Vec<Line>; 2] = std::array::from_fn(|n| {
        let known = &mix.sung[n];
        parts[n]
            .lines()
            .into_iter()
            .map(|l| {
                let near = |k: &&Line| k.from < l.to + 200.0 && k.to > l.from - 200.0;
                // a sound the first listening took for no voice at all is something that leaked
                let lead = known.iter().filter(near).map(|k| k.lead).fold(0.1, f32::max);
                Line { lead, runs_on: known.iter().find(|k| (k.from - l.from).abs() < 200.0).map_or(l.runs_on, |k| k.runs_on), ..l }
            })
            .collect()
    });
    let [ours, theirs] = crate::dj::plan::sung(&mix, &heard, None);
    let turn = crate::dj::plan::turn_over(&mut mix, &ours, &theirs);
    let span = |p: &Parts| { let from = p.from as f64 * 1000.0 / f64::from(p.rate); (from, from + p.sound.len() as f64 * 1000.0 / f64::from(p.rate)) };
    let [a, b] = heard;
    Some(Fine { hands: mix.hands?, carry: mix.carry, cut: turn.cut, lines: [(span(parts[0]).0, span(parts[0]).1, a), (span(parts[1]).0, span(parts[1]).1, b)] })
}

// a stretch of a song with its voice, drums and bass apart, at the speaker's rate and counted from the song's start
pub(crate) struct Parts {
    rate: u32,
    from: u64,
    // the three in stereo, at half size so nothing clips
    sound: Vec<[i16; 6]>,
    // how loud the four are, each with each since they share the same sound, the way ears weigh it, for every tenth of a second
    loud: Vec<Shared4>,
}

type Shared4 = [[f32; 4]; 4];

impl Parts {
    // the three at a frame of the song, silent outside what's here
    pub fn at(&self, frame: u64) -> [f32; 6] {
        frame.checked_sub(self.from).and_then(|k| self.sound.get(k as usize)).map_or([0.0; 6], |f| f.map(|v| f32::from(v) / 16_384.0))
    }

    fn new(rate: u32, from: u64, whole: &[f32], apart: &[Vec<f32>; 3]) -> Self {
        let small = |v: f32| (v * 16_384.0) as i16;
        let tenth = rate as usize / 10;
        // ears hardly count the deepest bass, so neither does this
        let slow = 1.0 - (-std::f32::consts::TAU * 120.0 / rate as f32).exp();
        let mut under = [0.0f32; 4];
        let loud = (0..whole.len() / 2 / tenth)
            .map(|t| {
                let mut sum = [[0.0f32; 4]; 4];
                for i in t * tenth..(t + 1) * tenth {
                    let mid = |v: &[f32]| (v[i * 2] + v[i * 2 + 1]) * 0.5;
                    let three = [mid(&apart[0]), mid(&apart[1]), mid(&apart[2])];
                    let all = [three[0], three[1], three[2], mid(whole) - three.iter().sum::<f32>()];
                    under.iter_mut().zip(all).for_each(|(u, v)| *u += slow * (v - *u));
                    let v: [f32; 4] = std::array::from_fn(|p| all[p] - under[p]);
                    (0..4).for_each(|p| (0..4).for_each(|q| sum[p][q] += v[p] * v[q]));
                }
                sum.map(|row| row.map(|v| v / tenth as f32))
            })
            .collect();
        Self { rate, from, sound: (0..whole.len() / 2).map(|i| std::array::from_fn(|k| small(apart[k / 2][i * 2 + k % 2]))).collect(), loud }
    }

    // the lines sung in it, heard from the voice by itself and so to the hundredth of a second, in milliseconds of the song
    pub(crate) fn lines(&self) -> Vec<Line> {
        let hop = self.rate as usize / 50;
        let slow = 1.0 - (-std::f32::consts::TAU * 150.0 / self.rate as f32).exp();
        let mut under = [0.0f32; 2];
        let moments: Vec<Moment> = self
            .sound
            .chunks(hop)
            .map(|c| {
                let (mut voice, mut whole) = (0.0f32, 0.0f32);
                for f in c {
                    let mid = |p: usize| (f32::from(f[p * 2]) + f32::from(f[p * 2 + 1])) / 32_768.0;
                    let (v, all) = (mid(split::VOICE), mid(split::VOICE) + mid(split::DRUMS) + mid(split::BASS));
                    under[0] += slow * (v - under[0]);
                    under[1] += slow * (all - under[1]);
                    voice += (v - under[0]).powi(2);
                    whole += (all - under[1]).powi(2);
                }
                Moment { voice: voice / c.len() as f32, whole: whole / c.len() as f32, notes: [0.0; 12] }
            })
            .collect();
        lines::find(&moments, self.from as f64 * 1000.0 / f64::from(self.rate), 20.0)
    }

    // with each part turned up or down this far
    fn loud_over(&self, from_ms: f64, to_ms: f64, gains: [f32; 4]) -> f32 {
        let at = |ms: f64| (((ms / 1000.0 - self.from as f64 / f64::from(self.rate)) * 10.0).max(0.0) as usize).min(self.loud.len());
        let span = &self.loud[at(from_ms)..at(to_ms).max(at(from_ms))];
        let each = |l: &Shared4| (0..4).map(|p| (0..4).map(|q| l[p][q] * gains[p] * gains[q]).sum::<f32>()).sum::<f32>();
        span.iter().map(each).sum::<f32>() / span.len().max(1) as f32
    }
}

// db to bring every beat of a mix to the level the two songs have around it, from how loud their parts really are
fn even(mix: &Mix, [ours, theirs]: [&Parts; 2], gains: [f32; 2]) -> Vec<f32> {
    let Some(hands) = mix.hands else { return Vec::new() };
    let beats = mix.length as usize;
    let cue = mix.in_cue - f64::from(mix.swap) * mix.in_beat;
    // three beats around each, so a single hit isn't taken for a change in level
    let first = |b: usize, g: [f32; 4]| ours.loud_over(mix.out_start + (b as f64 - 1.0) * mix.out_beat, mix.out_start + (b as f64 + 2.0) * mix.out_beat, g.map(|g| g * gains[0]));
    let second = |b: usize, g: [f32; 4]| theirs.loud_over(cue + (b as f64 - 1.0) * mix.in_beat, cue + (b as f64 + 2.0) * mix.in_beat, g.map(|g| g * gains[1]));
    let db = |v: f32| 10.0 * (v + 1e-9).log10();
    let (before, after) = (db((0..4).map(|b| first(b, [1.0; 4])).sum::<f32>() / 4.0), db((beats - 4..beats).map(|b| second(b, [1.0; 4])).sum::<f32>() / 4.0));
    (0..beats)
        .map(|b| {
            let at = b as f32 + 0.5;
            let now = db(first(b, hands.gains(false, at)) + second(b, hands.gains(true, at)));
            let ends = (b as f32 / 3.0).min((beats - b) as f32 / 3.0).min(1.0);
            ((before + (after - before) * b as f32 / beats as f32 - now) * 0.95).clamp(-5.0, 5.0) * ends
        })
        .collect()
}

pub(crate) type PartsSlot = Arc<OnceLock<Parts>>;

// a song with its parts turned up and down for a mix, before its tempo is bent
struct Turned {
    parts: PartsSlot,
    how: How,
}

enum How {
    Mixed { mix: Mix, incoming: bool },
    // only the band, the singer being played beside it between these frames, and back in it afterwards or not
    Band { from: u64, to: u64, back: bool },
}

// how much of the singer is in the song at a frame, when they're played beside it for a while
fn in_band(frame: u64, from: u64, to: u64, back: bool, rate: u32) -> f32 {
    let edge = u64::from(rate / 100);
    if frame < from + edge {
        1.0 - (frame.saturating_sub(from)) as f32 / edge as f32
    } else if back && frame + edge > to {
        1.0 - (to.saturating_sub(frame)) as f32 / edge as f32
    } else {
        0.0
    }
}

impl Turned {
    fn gains(&self, frame: u64, rate: u32) -> [f32; 4] {
        let (mix, incoming) = match &self.how {
            How::Mixed { mix, incoming } => (mix, *incoming),
            How::Band { from, to, back } => {
                let mut gains = [1.0; 4];
                gains[split::VOICE] = in_band(frame, *from, *to, *back, rate);
                return gains;
            }
        };
        let ms = frame as f64 * 1000.0 / f64::from(rate);
        let beat = if incoming { f64::from(mix.swap) + (ms - mix.in_cue) / mix.in_beat } else { (ms - mix.out_start) / mix.out_beat };
        mix.hands.map_or([1.0; 4], |h| h.gains(incoming, beat as f32))
    }

    fn run(&self, sound: &mut [f32], at: u64, rate: u32) {
        const STEP: usize = 64;
        let Some(parts) = self.parts.get() else { return };
        for (n, block) in sound.chunks_mut(STEP * 2).enumerate() {
            let first = at + (n * STEP) as u64;
            let (a, b) = (self.gains(first, rate), self.gains(first + STEP as u64, rate));
            for (i, frame) in block.chunks_exact_mut(2).enumerate() {
                let g: [f32; 4] = std::array::from_fn(|p| a[p] + (b[p] - a[p]) * i as f32 / STEP as f32);
                let apart = (first + i as u64).checked_sub(parts.from).and_then(|k| parts.sound.get(k as usize)).copied().unwrap_or_default();
                for side in 0..2 {
                    // the rest is whatever the three leave, so with everything up it's the very same song
                    let own: f32 = (0..3).map(|p| (g[p] - g[split::REST]) * f32::from(apart[p * 2 + side])).sum();
                    frame[side] = frame[side] * g[split::REST] + own / 16_384.0;
                }
            }
        }
    }
}

// the dj's songs are made this many frames at a time
const BLOCK: usize = 512;
// a mix the song has already gone past by more than this many beats waits to be planned again
const TOO_LATE: f64 = 8.0;

pub(crate) enum Command {
    Load { buffer: Arc<StreamBuffer>, gain: f32, duration: f64, position: f64, generation: u64 },
    // the song to fade into (or follow with no gap) once this one nears its end
    Queue { buffer: Arc<StreamBuffer>, gain: f32, duration: f64, mix: Option<Mixed> },
    Unqueue,
    // the playing song wound up over four bars of so many beats from this moment on, both times in milliseconds
    // softly when somebody is singing there and couldn't be taken out of it in time
    BuildUp { at: f64, beat: f64, bar: f32, softly: bool },
    // something laid over the playing song for a moment, dropped when the mix it was made for is
    Over(Over),
    // the playing song's own singer, kept clear of what is done to its band
    Singer(Singer),
    Seek(f64, Option<Sender<bool>>),
    Stop,
}

pub(crate) struct Singer {
    pub song: Arc<StreamBuffer>,
    parts: Parts,
    from: u64,
    to: u64,
    back: bool,
    over: Over,
}

// takes a singer out of their song between two moments, to be played beside the band, and back in at the end or gone once the line is done
pub(crate) fn apart_singer(song: Arc<StreamBuffer>, rate: u32, from_ms: f64, to_ms: f64, back: bool, (gain, tone): (f32, Option<(f32, f32)>), until: Weak<OnceLock<Parts>>) -> Option<Singer> {
    let parts = apart(song.clone(), rate, from_ms, to_ms + 600.0, || until.strong_count() > 0)?;
    let frame = |ms: f64| (ms * f64::from(rate) / 1000.0).round() as u64;
    let to = if back { to_ms } else {
        // the line that's on when it was meant to end is let out to its last sound
        parts.lines().iter().find(|l| l.from < to_ms && l.to > to_ms - 400.0).map_or(to_ms, |l| l.to.min(to_ms + 450.0)) + 20.0
    };
    let (from, to) = (frame(from_ms), frame(to));
    let fade = u64::from(rate) / 7;
    let last = if back { to } else { to + fade };
    let mut sound: Vec<f32> = (from..last)
        .flat_map(|n| {
            let voice = parts.at(n);
            let ends = if back || n < to { 1.0 } else { 1.0 - (n - to) as f32 / fade as f32 };
            let g = (1.0 - in_band(n, from, to, back, rate)) * gain * ends * ends;
            [voice[split::VOICE * 2] * g, voice[split::VOICE * 2 + 1] * g]
        })
        .collect();
    if let Some((low, high)) = tone {
        Tone::new(rate, low, high).run(&mut sound);
    }
    Some(Singer { song, parts, from, to, back, over: Over { at: from as f64, sound, until, own: true } })
}

// the last beat of the singer ringing on: loud enough to sound meant when a line had to be cut, a breath of it after one that was sung to its end, and nothing after spoken words
pub(crate) fn ring_out(mix: &Mix, fine: &Fine, ours: &Parts, rate: u32, gain: f32, until: Weak<OnceLock<Parts>>) -> Option<Over> {
    let left = mix.out_start + f64::from(fine.hands.sung_until()) * mix.out_beat;
    // sung lines sit on a few notes, spoken ones are spread over all of them
    let sung = |l: &&Line| (-100.0..500.0).contains(&(left - l.to)) && l.lead > 0.45 && l.notes.iter().any(|n| *n > 0.5);
    let (left, gain) = if fine.cut { (left, gain) } else { fine.lines[0].2.iter().rev().find(sung).map(|l| (l.to, gain * 0.3))? };
    let beat = mix.out_beat * f64::from(rate) / 1000.0;
    let end = (left * f64::from(rate) / 1000.0) as u64;
    let (long, step) = ((beat * 0.5) as u64, (beat * 0.75) as usize);
    // it's over before the next singer begins, or it would be two at once
    let gone = ((left - mix.out_start) / mix.out_beat) as f32;
    let theirs = |ms: f64| mix.swap + ((ms - mix.in_cue) / mix.in_beat) as f32;
    let next = fine.lines[1].2.iter().filter(|l| l.lead > 0.45 && theirs(l.to) > gone).map(|l| theirs(l.from).max(gone)).find(|b| fine.hands.gains(true, *b + 0.5)[split::VOICE] > 0.5);
    let rings = next.map_or(5, |b| (((b - gone - 0.5) / 0.75).max(0.0) as usize + usize::from(b - gone > 0.5)).min(5));
    if rings == 0 {
        return None;
    }
    let mut sound = vec![0.0f32; (step * 5 + long as usize) * 2];
    let from = end.checked_sub(long)?;
    for (k, level) in [0.5f32, 0.3, 0.17, 0.09, 0.045].into_iter().take(rings).enumerate() {
        for i in 0..long as usize {
            let voice = ours.at(from + i as u64);
            let shape = (std::f32::consts::PI * i as f32 / long as f32).sin().sqrt();
            for side in 0..2 {
                sound[(k * step + i) * 2 + side] += voice[split::VOICE * 2 + side] * level * shape * gain;
            }
        }
    }
    Some(Over { at: from as f64 + beat * 0.75, sound, until, own: false })
}

// a few seconds of another song at the speaker's rate, read along with the playing one so it stays on its beat
pub(crate) struct Over {
    // the frame of the playing song it begins on
    at: f64,
    sound: Vec<f32>,
    until: Weak<OnceLock<Parts>>,
    // it's the playing song's own singer, who the song is without for as long
    own: bool,
}

impl Over {
    // whether there's any left after this, in sound this many values wide
    fn run<const W: usize>(&self, sound: &mut [f32], from: f64, speed: f64) -> bool {
        let frames = self.sound.len() / 2;
        for (i, frame) in sound.chunks_exact_mut(W).enumerate() {
            let place = from + i as f64 * speed - self.at;
            if place < 0.0 || place as usize + 1 >= frames {
                continue;
            }
            let (k, f) = (place as usize, place.fract() as f32);
            for side in 0..2 {
                let (a, b) = (self.sound[k * 2 + side], self.sound[k * 2 + 2 + side]);
                frame[side] = limit(frame[side] + a + (b - a) * f);
            }
        }
        from < self.at + frames as f64
    }
}

// the song being decoded, its demuxer, its decoder and the resampler between its rate and the speaker's
struct Session {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    meta: super::DecodedMeta,
    resampler: Option<Fft<f32>>,
    // decoded stereo waiting to fill a resampler chunk
    pending: Vec<f32>,
    // frames to throw away after a seek, which lands a little before where it was asked to
    skip: u64,
    // the whole second a seek asked for and the frame it's really after, until the first sound there says where it landed
    land: Option<(f64, u64)>,
    // the frame the next packet should begin on, at the song's own rate
    seen: Option<i64>,
    lost: i64,
    in_rate: u32,
    // seconds in one step of the file's own clock
    tick: f64,
    // what the resampler puts out before the song itself, thrown away so songs at different rates start on time
    lead: usize,
    out_rate: u32,
    // the frame of the song that comes out next, at the speaker's rate, and how many to throw away to get to where a seek asked for
    at: u64,
    drop: usize,
    scratch: Vec<f32>,
}

// a song with what it needs around its session, its bytes, its loudness evening, its length and how far it has been decoded
struct Track {
    session: Session,
    buffer: Arc<StreamBuffer>,
    gain: f32,
    duration: f64,
    // how many of its frames have been used so far, which says where in the song the decoder is
    frames: f64,
    // the dj's own, a tempo bent to meet another song's and a little bass and treble
    stretch: Stretch<WIDE>,
    // the pitch the person likes, and where it is on its way there
    tuner: Stretch<WIDE>,
    tune: f32,
    speed: f32,
    pitch: f32,
    trim: f32,
    tone: Option<[Tone; 4]>,
    turned: Option<Turned>,
}

impl Track {
    fn new(session: Session, buffer: Arc<StreamBuffer>, gain: f32, duration: f64, frames: f64) -> Self {
        Self { session, buffer, gain, duration, frames, stretch: Stretch::default(), tuner: Stretch::default(), tune: 1.0, speed: 1.0, pitch: 1.0, trim: 0.0, tone: None, turned: None }
    }

    // the next stretch of the song at its own speed, wide, with its parts when somebody wants them
    fn next(&mut self, rate: u32, stems: Option<&Stems>, tune: f32) -> Option<Vec<f32>> {
        if tune == 1.0 && self.tuner.is_empty() {
            self.tune = 1.0;
            return next_wide(&mut self.session, self.gain, self.turned.as_ref(), &mut self.tone, rate, stems);
        }
        // a pull on it is followed within a tenth of a second or so, without a jump
        self.tune = if (tune - self.tune).abs() < 0.002 { tune } else { self.tune + (tune - self.tune) * 0.35 };
        let (session, tone, gain, turned) = (&mut self.session, &mut self.tone, self.gain, self.turned.as_ref());
        let sound = self.tuner.pull(BLOCK, 1.0, self.tune, rate, || next_wide(session, gain, turned, tone, rate, stems));
        (!sound.is_empty()).then_some(sound)
    }

    // exactly this many frames at the song's speed, less only at its end
    fn pull(&mut self, frames: usize, rate: u32, stems: Option<&Stems>) -> Vec<f32> {
        let (session, tone, gain, turned) = (&mut self.session, &mut self.tone, self.gain, self.turned.as_ref());
        let tuner = &mut self.tuner;
        let mut sound = self.stretch.pull(frames, self.speed, self.pitch, rate, || {
            // what's left of the person's own pitch goes first, the dj has the song from there
            if !tuner.is_empty() {
                let left = tuner.pull(BLOCK, 1.0, 1.0, rate, || next_wide(session, gain, turned, tone, rate, stems));
                return (!left.is_empty()).then_some(left);
            }
            next_wide(session, gain, turned, tone, rate, stems)
        });
        if self.trim != 0.0 {
            let up = 10f32.powf(self.trim / 20.0);
            for frame in sound.chunks_exact_mut(WIDE) {
                frame[..8].iter_mut().for_each(|v| *v *= up);
                // turned up to meet the song before it, its loudest hits would go past full
                frame[..2].iter_mut().for_each(|v| *v = limit(*v));
            }
        }
        self.frames += (sound.len() / WIDE) as f64 * f64::from(self.speed);
        sound
    }

    // everything done to it for a mix goes away too slowly to hear, and a tempo another song needs is reached the same way
    fn ease(&mut self, frames: usize, rate: u32, speed: f32, in_secs: f32) {
        let secs = frames as f32 / rate as f32;
        let step = |now: f32, to: f32, a_second: f32| if (to - now).abs() <= a_second * secs { to } else { now + (a_second * secs).copysign(to - now) };
        self.speed = step(self.speed, speed, ((speed - self.speed).abs() / in_secs.max(0.1)).clamp(0.002, 0.006));
        self.pitch = step(self.pitch, 1.0, 0.0015);
        self.trim = step(self.trim, 0.0, 0.12);
    }

    fn bent(&self) -> bool {
        self.speed != 1.0 || self.pitch != 1.0 || self.trim != 0.0
    }

    fn at_ms(&self, rate: u32) -> f64 {
        self.frames * 1000.0 / f64::from(rate)
    }

    fn seek(&mut self, seconds: f64, rate: u32) -> bool {
        (self.stretch, self.tuner) = (Stretch::default(), Stretch::default());
        self.turned = None;
        (self.speed, self.pitch, self.trim) = (1.0, 1.0, 0.0);
        self.frames = seconds * f64::from(rate);
        self.session.reach(&self.buffer, seconds)
    }
}

fn next_wide(session: &mut Session, gain: f32, turned: Option<&Turned>, tone: &mut Option<[Tone; 4]>, rate: u32, stems: Option<&Stems>) -> Option<Vec<f32>> {
    let mut sound = session.next_stereo()?;
    let first = session.at - (sound.len() / 2) as u64;
    if let Some(turned) = turned {
        turned.run(&mut sound, first, rate);
    }
    let mut wide = widen(&sound, touch::WHOLE);
    if let Some(stems) = stems {
        stems.lay(&mut wide, first);
        if let Some(turned) = turned {
            for (n, block) in wide.chunks_mut(64 * WIDE).enumerate() {
                let g = turned.gains(first + (n * 64) as u64 + 32, rate);
                block.chunks_exact_mut(WIDE).for_each(|f| (0..6).for_each(|c| f[2 + c] *= g[c / 2]));
            }
        }
    }
    for frame in wide.chunks_exact_mut(WIDE) {
        frame[..8].iter_mut().for_each(|v| *v *= gain);
        if let Some(tone) = tone {
            tone.iter_mut().zip(frame.chunks_exact_mut(2)).for_each(|(t, pair)| t.run(pair));
        }
    }
    Some(wide)
}

fn widen(stereo: &[f32], known: f32) -> Vec<f32> {
    stereo.chunks_exact(2).flat_map(|f| [f[0], f[1], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, known]).collect()
}

// down to stereo with the parts turned up or down already, for a mix that can't be touched once it's made
fn baked(wide: &[f32], from: [f32; 4], to: [f32; 4]) -> Vec<f32> {
    let all = (wide.len() / WIDE).max(1) as f32;
    wide.chunks_exact(WIDE)
        .enumerate()
        .flat_map(|(n, f)| {
            let g: [f32; 4] = std::array::from_fn(|p| from[p] + (to[p] - from[p]) * n as f32 / all);
            let rest = if f[8] > 0.5 { g[split::REST] } else { 1.0 };
            std::array::from_fn::<f32, 2, _>(|side| f[side] * rest + (0..3).map(|p| (g[p] - rest) * f[2 + p * 2 + side]).sum::<f32>())
        })
        .collect()
}

// a song waiting its turn, not opened yet
struct Queued {
    buffer: Arc<StreamBuffer>,
    gain: f32,
    duration: f64,
    mix: Option<Mixed>,
}

// two songs in the dj's hands, counted in this song's beats
struct Blend {
    next: Track,
    how: Mixed,
    done: u64,
    // the beat the next song's own sound begins on
    from: f64,
    // the next song's speed when nobody drifts
    steady: f32,
    out: Side,
    inc: Side,
    // the speaker has been told where the next song takes over
    marked: bool,
}

// the playing song's build up, from this many of its frames in
struct Winding {
    from: f64,
    beat: f64,
    bar: f32,
    side: Side,
    done: u64,
    softly: bool,
}

// two songs overlapping, the outgoing one fading down while the next one comes up
struct Fade {
    next: Track,
    done: u64,
    total: u64,
    out: Vec<f32>,
    inc: Vec<f32>,
    out_ended: bool,
}

struct Decoder {
    shared: Arc<Shared>,
    rate: u32,
    channels: usize,
    current: Option<Track>,
    queued: Option<Queued>,
    fade: Option<Fade>,
    blend: Option<Box<Blend>>,
    winding: Option<Box<Winding>>,
    overs: Vec<Over>,
    // frames of the song gone by beyond what was played, not yet told to the position
    owed: f64,
    // samples ready for the ring, and the frames written into it so far
    ready: Vec<f32>,
    written: u64,
    // how many quiet frames in a row have just gone by
    quiet: u64,
    // how far the parts are turned up in a mix made just now
    baked: [f32; 4],
}

pub(crate) fn run(commands: Receiver<Command>, mut ring: Producer<f32>, shared: Arc<Shared>, out_rate: u32, out_channels: usize) {
    let mut d = Decoder { shared, rate: out_rate, channels: out_channels, current: None, queued: None, fade: None, blend: None, winding: None, overs: Vec::new(), owed: 0.0, ready: Vec::new(), written: 0, quiet: 0, baked: [1.0; 4] };
    loop {
        // when idle it sleeps until told to do something, and when busy it only glances at the mailbox between chunks
        let command = if d.current.is_none() && d.ready.is_empty() {
            match commands.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        } else {
            match commands.recv_timeout(Duration::ZERO) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        if let Some(command) = command {
            d.obey(command);
            continue;
        }

        // samples go into the ring in whole frames, as many as fit, and the rest waits for the speaker to make room
        if !d.ready.is_empty() {
            let fits = (ring.slots() / d.wide()) * d.wide();
            let n = fits.min(d.ready.len());
            if n == 0 {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            if let Ok(chunk) = ring.write_chunk_uninit(n) {
                chunk.fill_from_iter(d.ready.drain(..n));
                d.written += (n / d.wide()) as u64;
            }
            continue;
        }
        d.produce();
    }
}

// plays a hand-over nobody hears, much quicker than it lasts, and says how good it sounded
pub(crate) fn rehearse(mix: &Mix, tone: (f32, f32), trim: f32, songs: [Arc<StreamBuffer>; 2], gains: [f32; 2]) -> Option<Judged> {
    let (stereo, from, beat) = through(mix, tone, trim, songs, gains, hear::RATE, 10.0)?;
    let mono: Vec<f32> = stereo.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5).collect();
    let judged = judge(&mono, from, beat, mix.length as usize);
    // taken apart, the two are evened out by what their parts really are, which can't be heard yet
    Some(if mix.hands.is_some() { Judged { level: 1.0, ..judged } } else { judged })
}

// a hand-over from eight beats before it to so many after it, with the sample it begins on and how many a beat is
pub(crate) fn through(mix: &Mix, tone: (f32, f32), trim: f32, songs: [Arc<StreamBuffer>; 2], gains: [f32; 2], rate: u32, after: f64) -> Option<(Vec<f32>, f32, f32)> {
    const LEAD: f64 = 8.0;
    let mut d = Decoder { shared: Arc::default(), rate, channels: 2, current: None, queued: None, fade: None, blend: None, winding: None, overs: Vec::new(), owed: 0.0, ready: Vec::new(), written: 0, quiet: 0, baked: [1.0; 4] };
    let lead = LEAD.min(mix.out_start / mix.out_beat).floor();
    let [ours, theirs] = songs;
    d.obey(Command::Load { buffer: ours.clone(), gain: gains[0], duration: 0.0, position: (mix.out_start - lead * mix.out_beat) / 1000.0, generation: 1 });
    d.current.as_mut()?.speed = mix.out_speed;
    d.obey(Command::Queue { buffer: theirs.clone(), gain: gains[1], duration: 0.0, mix: Some(Mixed { mix: mix.whole(), tone, trim, parts: Default::default(), fine: Default::default() }) });
    let beat = mix.out_beat * f64::from(rate) / 1000.0 / f64::from(mix.out_speed);
    let wanted = ((lead + f64::from(mix.length) + after) * beat) as usize * 2;
    let mut out = Vec::with_capacity(wanted);
    while out.len() < wanted {
        if ours.dropped() || theirs.dropped() || d.current.is_none() {
            return None;
        }
        d.produce();
        d.written += (d.ready.len() / d.wide()) as u64;
        out.extend(d.ready.chunks(d.wide()).flat_map(|f| [f[0], f[1]]));
        d.ready.clear();
    }
    Some((out, (lead * beat) as f32, beat as f32))
}

impl Decoder {
    fn obey(&mut self, command: Command) {
        match command {
            Command::Load { buffer, gain, duration, position, generation } => {
                self.ready.clear();
                self.clear_mix();
                self.queued = None;
                self.current = None;
                self.flush(0.0);
                self.shared.decoded_all.store(false, Ordering::Release);
                self.shared.ended.store(false, Ordering::Release);
                self.current = match open(buffer.clone(), self.rate) {
                    Ok(mut session) => {
                        if position > 0.0 && !session.reach(&buffer, position) {
                            if !buffer.dropped() {
                                self.shared.fail("Couldn't start this song at the requested position.".into());
                            }
                            return;
                        }
                        if position > 0.0 {
                            self.flush(position);
                        }
                        if let Ok(mut slot) = self.shared.decoded.lock() {
                            *slot = session.meta.clone();
                        }
                        self.shared.loaded_generation.store(generation, Ordering::Release);
                        Some(Track::new(session, buffer, gain, duration, position * self.rate as f64))
                    }
                    // a song skipped while it was still opening goes quietly, or its error would land on the next one
                    Err(e) => {
                        if !buffer.dropped() {
                            self.shared.fail(e);
                        }
                        None
                    }
                };
            }
            Command::Queue { buffer, gain, duration, mix } => {
                if self.takes_queue() {
                    self.queued = Some(Queued { buffer, gain, duration, mix });
                }
            }
            Command::Unqueue => {
                if self.takes_queue() {
                    self.queued = None;
                }
            }
            Command::BuildUp { at, beat, bar, softly } => {
                if self.blend.is_none() && beat > 100.0 {
                    let frames = |ms: f64| ms * f64::from(self.rate) / 1000.0;
                    self.winding = Some(Box::new(Winding { from: frames(at), beat: frames(beat), bar, side: Side::new(self.rate), done: 0, softly }));
                }
            }
            Command::Over(over) => {
                // one that took too long to make is no use any more
                if over.until.strong_count() > 0 && self.blend.is_none() && self.current.as_ref().is_some_and(|t| t.frames < over.at - 0.1 * f64::from(self.rate)) {
                    self.overs.push(over);
                }
            }
            Command::Singer(singer) => {
                let Singer { song, parts, from, to, back, over } = singer;
                let ahead = f64::from(self.rate) * 0.3;
                if let Some(track) = self.current.as_mut().filter(|t| Arc::ptr_eq(&t.buffer, &song) && t.frames + ahead < from as f64 && over.until.strong_count() > 0) {
                    if self.blend.is_none() {
                        let slot = PartsSlot::default();
                        let _ = slot.set(parts);
                        track.turned = Some(Turned { parts: slot, how: How::Band { from, to, back } });
                        self.overs.push(over);
                    }
                }
            }
            Command::Seek(seconds, result) => {
                // a switch the speaker hasn't reached yet happens now, so the ui and the sound agree on which song this seek is in
                if self.shared.switch_at.swap(u64::MAX, Ordering::AcqRel) != u64::MAX {
                    self.shared.switched.store(true, Ordering::Release);
                }
                // a fade counts as the next song from its start, so that's the one the seek is in
                if let Some(fade) = self.fade.take() {
                    self.current = Some(fade.next);
                }
                // so does a mix once the next song has taken over, and before that it goes back to waiting
                if let Some(blend) = self.blend.take() {
                    if blend.marked {
                        self.current = Some(blend.next);
                    } else {
                        self.queued = Some(Queued { buffer: blend.next.buffer, gain: blend.next.gain, duration: blend.next.duration, mix: Some(blend.how) });
                    }
                }
                self.clear_mix();
                let mut positioned = false;
                if let Some(track) = &mut self.current {
                    self.ready.clear();
                    if track.seek(seconds, self.rate) {
                        self.flush(seconds);
                        self.shared.decoded_all.store(false, Ordering::Release);
                        self.shared.ended.store(false, Ordering::Release);
                        positioned = !self.shared.flush.load(Ordering::Acquire);
                    }
                }
                if let Some(result) = result {
                    let _ = result.send(positioned);
                }
            }
            Command::Stop => {
                self.current = None;
                self.queued = None;
                self.clear_mix();
                self.ready.clear();
                self.flush(0.0);
            }
        }
    }

    // once a song has begun coming in, the one queued after it waits for it to take over
    fn takes_queue(&self) -> bool {
        self.fade.is_none() && self.blend.as_ref().is_none_or(|b| b.marked)
    }

    fn clear_mix(&mut self) {
        (self.fade, self.blend, self.winding, self.owed) = (None, None, None, 0.0);
        self.overs.clear();
        self.shared.mixing.store(false, Ordering::Release);
    }

    // empties what's queued for the speaker and starts counting the position again from seconds
    fn flush(&self, seconds: f64) {
        if let Ok(mut cuts) = self.shared.cuts.lock() {
            cuts.clear();
        }
        self.shared.switch_at.store(u64::MAX, Ordering::Release);
        self.shared.base_ms.store((seconds * 1000.0) as u64, Ordering::Release);
        self.shared.flush.store(true, Ordering::Release);
        // the speaker drops what's queued on its next pass, which is a few milliseconds away
        for _ in 0..100 {
            if !self.shared.flush.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // values in one frame on its way to the speaker
    fn wide(&self) -> usize {
        self.channels + touch::EXTRA
    }

    // a song's parts, only while somebody is singing or playing along
    fn stems(&self, song: &Arc<StreamBuffer>) -> Option<Arc<Stems>> {
        if !self.shared.touch.on() {
            return None;
        }
        self.shared.stems.lock().ok()?.iter().find(|s| Arc::ptr_eq(&s.song, song)).cloned()
    }

    fn tune(&self) -> f32 {
        f32::from_bits(self.shared.tune.load(Ordering::Relaxed))
    }

    // where in its beats a frame of a song is
    fn beat(&self, stems: Option<&Arc<Stems>>, frames: f64) -> f32 {
        stems.map_or(-1.0, |s| s.beat(frames * 1000.0 / f64::from(self.rate)))
    }

    // where the parts are now and where they should be by the end of the next block of a mix
    fn bake(&mut self, frames: usize) -> ([f32; 4], [f32; 4]) {
        let (from, to) = (self.baked, self.shared.touch.gains());
        let share = (frames as f32 / (0.08 * self.rate as f32)).min(1.0);
        self.baked = std::array::from_fn(|p| from[p] + (to[p] - from[p]) * share);
        (from, self.baked)
    }

    // where in the output the next sample to be made will land
    fn produced(&self) -> u64 {
        self.written + (self.ready.len() / self.wide()) as u64
    }

    fn fade_secs(&self) -> f64 {
        self.shared.crossfade_ms.load(Ordering::Acquire) as f64 / 1000.0
    }

    fn produce(&mut self) {
        if self.fade.is_some() {
            self.produce_fade();
            return;
        }
        if self.blend.is_some() {
            self.produce_blend();
            return;
        }
        let Some(track) = &self.current else { return };
        if self.winding.is_some() || !self.overs.is_empty() || track.bent() || !track.stretch.is_empty() || self.queued.as_ref().is_some_and(|q| q.mix.is_some()) {
            self.produce_dj();
            return;
        }
        // close enough to the end with the next song in hand, so start fading
        let fade = self.fade_secs();
        let at = track.frames / self.rate as f64;
        let due = fade > 0.05 && track.duration > fade * 2.0 && at >= track.duration - fade;
        if due && self.queued.as_ref().is_some_and(|q| q.buffer.has_enough(NEXT_READY_BYTES)) {
            if let Some(next) = self.open_queued() {
                let total = (fade * self.rate as f64) as u64;
                self.mark_switch();
                self.fade = Some(Fade { next, done: 0, total: total.max(1), out: Vec::new(), inc: Vec::new(), out_ended: false });
                return;
            }
        }
        let Some(track) = &self.current else { return };
        let stems = self.stems(&track.buffer);
        let tune = self.tune();
        let Some(track) = &mut self.current else { return };
        let from = track.frames;
        match track.next(self.rate, stems.as_deref(), tune) {
            Some(mut sound) => {
                track.frames += (sound.len() / WIDE) as f64;
                let to = track.frames;
                // a silence someone is playing along to stays, or their beat would jump
                if stems.is_none() && self.shared.skip_silence.load(Ordering::Acquire) {
                    let cut = cut_silence::<WIDE>(&mut sound, &mut self.quiet, self.rate as usize);
                    if cut > 0 {
                        let at = self.produced() + (sound.len() / WIDE) as u64;
                        if let Ok(mut cuts) = self.shared.cuts.lock() {
                            cuts.push((at, cut as i64));
                        }
                    }
                }
                self.baked = self.shared.touch.gains();
                let beats = (self.beat(stems.as_ref(), from), self.beat(stems.as_ref(), to));
                spread(&sound, beats, self.channels, &mut self.ready);
            }
            None => self.finish_current(),
        }
    }

    // the song ran out, a failed download says so unless the song was skipped, a queued song follows with no gap, otherwise the speaker plays out what's left
    fn finish_current(&mut self) {
        if let Some(track) = self.current.as_ref().filter(|t| t.buffer.failed()) {
            let skipped = track.buffer.dropped();
            self.current = None;
            if !skipped {
                self.shared.fail("The connection dropped partway through this song.".into());
            }
            return;
        }
        if self.queued.is_some() {
            if let Some(next) = self.open_queued() {
                if let Ok(mut slot) = self.shared.decoded.lock() {
                    *slot = next.session.meta.clone();
                }
                self.shared.switch_base.store(next.at_ms(self.rate) as u64, Ordering::Release);
                self.mark_switch();
                self.current = Some(next);
                return;
            }
        }
        self.current = None;
        self.shared.decoded_all.store(true, Ordering::Release);
    }

    fn open_queued(&mut self) -> Option<Track> {
        let q = self.queued.take()?;
        match open(q.buffer.clone(), self.rate) {
            Ok(session) => {
                let mut track = Track::new(session, q.buffer, q.gain, q.duration, 0.0);
                if let Some(how) = q.mix {
                    // the song before it ran out before the mix began, so it comes straight in where it would have landed
                    track.seek(how.mix.in_cue / 1000.0, self.rate);
                }
                Some(track)
            }
            Err(_) => None,
        }
    }

    // the playing song in the dj's hands, up to the moment the next one starts coming in
    fn produce_dj(&mut self) {
        let stems = self.current.as_ref().and_then(|t| self.stems(&t.buffer));
        let Some(track) = &mut self.current else { return };
        let rate = f64::from(self.rate);
        let mut frames = BLOCK;
        let mut begin = false;
        // back to its own tempo, or on to the one the next mix wants when that's near
        let (mut pace, mut in_secs) = (1.0, 0.0);
        if let Some(how) = self.queued.as_mut().and_then(|q| q.mix.as_mut()) {
            let beat = how.mix.out_beat * rate / 1000.0;
            let mut left = how.mix.out_start * rate / 1000.0 - track.frames;
            // a little late is made up on the next bar, and a lot is planned again
            if left < -0.03 * rate && left > -TOO_LATE * beat {
                let bars = (-left / (beat * how.mix.bar)).ceil() * how.mix.bar;
                how.mix.out_start += bars * how.mix.out_beat;
                left += bars * beat;
            }
            let secs = (left / rate) as f32;
            if secs > 0.0 && secs < (how.mix.out_speed - track.speed).abs() / 0.002 + 1.0 {
                (pace, in_secs) = (how.mix.out_speed, secs - 0.5);
            }
            if left <= 0.5 && left > -0.04 * rate {
                begin = true;
            } else if left > 0.0 {
                frames = frames.min((left / f64::from(track.speed)).ceil() as usize);
            }
        }
        if begin {
            self.begin_blend();
            return;
        }
        let mut wound = None;
        if let Some(winding) = &mut self.winding {
            let left = winding.from - track.frames;
            if winding.done == 0 && left < -0.03 * rate {
                winding.from += (-left / (winding.beat * f64::from(winding.bar))).ceil() * winding.beat * f64::from(winding.bar);
            } else if winding.done > 0 || left <= 0.5 {
                wound = Some(());
            } else {
                frames = frames.min((left / f64::from(track.speed)).ceil() as usize);
            }
        }
        track.ease(frames, self.rate, pace, in_secs);
        let (from, speed, mut sound) = (track.frames, track.speed, track.pull(frames, self.rate, stems.as_deref()));
        let to = track.frames;
        if sound.is_empty() {
            self.finish_current();
            return;
        }
        let bake = if wound.is_some() {
            self.bake(sound.len() / WIDE)
        } else {
            self.baked = self.shared.touch.gains();
            (self.baked, self.baked)
        };
        if let (Some(()), Some(winding)) = (wound, &mut self.winding) {
            let mut stereo = baked(&sound, bake.0, bake.1);
            let beat_frames = (winding.beat / f64::from(speed)) as f32;
            let beat = winding.done as f32 / beat_frames;
            let long = winding.bar * 4.0;
            winding.side.run(&mut stereo, beat, beat_frames, 0.0, ((beat - long - 4.0) / 2.0).clamp(0.0, 1.0), |b| Move::BuildUp.knobs(false, b, long, long, winding.softly));
            winding.done += (sound.len() / WIDE) as u64;
            sound = widen(&stereo, touch::DONE);
            if beat > 22.0 && winding.side.quiet() || beat > 40.0 {
                self.winding = None;
            }
        }
        // what belonged to a mix that was called off goes with it, unless it's already being heard
        self.overs.retain(|o| (from >= o.at || o.until.strong_count() > 0) && o.run::<WIDE>(&mut sound, from, f64::from(speed)));
        // and a singer who was to be played beside the band goes back into it with the plan, or once they're done
        if let Some(track) = &mut self.current {
            if let Some(Turned { how: How::Band { from: first, to, back }, .. }) = &track.turned {
                let called_off = track.frames < *first as f64 && !self.overs.iter().any(|o| o.own);
                if called_off || *back && track.frames > *to as f64 + 2.0 * rate {
                    track.turned = None;
                }
            }
        }
        self.gone_by((sound.len() / WIDE) as f64 * f64::from(speed - 1.0));
        let beats = (self.beat(stems.as_ref(), from), self.beat(stems.as_ref(), to));
        spread(&sound, beats, self.channels, &mut self.ready);
    }

    // tells the position how far a bent tempo has moved the song beyond what was played
    fn gone_by(&mut self, extra: f64) {
        self.owed += extra;
        if self.owed.abs() < 1.0 {
            return;
        }
        let whole = self.owed.trunc();
        self.owed -= whole;
        let began = self.shared.consumed.load(Ordering::Acquire).saturating_sub(self.shared.played.load(Ordering::Acquire));
        let at = self.produced();
        if let Ok(mut cuts) = self.shared.cuts.lock() {
            // the ones from songs already gone would pile up over a long night
            cuts.retain(|(at, _)| *at > began);
            cuts.push((at, whole as i64));
        }
    }

    // opens the next song where it comes in and puts both on the decks
    fn begin_blend(&mut self) {
        let Some(Queued { buffer, gain, duration, mix: Some(mut how) }) = self.queued.take() else { return };
        let Ok(session) = open(buffer.clone(), self.rate) else {
            // a song that won't open is left for the end of this one to report
            self.queued = Some(Queued { buffer, gain, duration, mix: None });
            return;
        };
        // parts that weren't ready in time leave the plain blend it was before
        if how.mix.hands.is_some() && !how.parts.iter().all(|p| p.get().is_some_and(|p| p.rate == self.rate)) {
            crate::diag::log("the dj blends whole songs, their parts weren't ready");
            how.mix = how.mix.whole();
        }
        if let Some(fine) = how.fine.get().filter(|_| how.mix.hands.is_some()) {
            (how.mix.hands, how.mix.carry) = (Some(fine.hands), fine.carry);
        }
        let mix = &how.mix;
        let mut next = Track::new(session, buffer, gain, duration, 0.0);
        next.tone = Some(std::array::from_fn(|_| Tone::new(self.rate, how.tone.0, how.tone.1)));
        // a drop has nothing to play until just before it lands
        let wanted = if mix.mv.drops() { f64::from(mix.length) - 0.5 } else { 0.0 };
        let from = wanted.max(f64::from(mix.swap) - mix.in_cue / mix.in_beat);
        if !next.seek((mix.in_cue + (from - f64::from(mix.swap)) * mix.in_beat + mix.leaning(from)).max(0.0) / 1000.0, self.rate) {
            crate::diag::log("the dj couldn't move to its place in the next song");
        }
        (next.pitch, next.trim) = (mix.pitch(), how.trim);
        next.speed = mix.speed() * self.current.as_ref().map_or(1.0, |t| t.speed);
        let steady = next.speed;
        if mix.mv.drops() {
            // nothing is heard together in a drop, so a song still bent for a blend that was called off can't drag the next one far
            next.speed = next.speed.clamp(0.95, 1.06);
        }
        if let [Some(ours), Some(theirs)] = how.parts.each_ref().map(|p| p.get()) {
            let now = self.current.as_ref().map_or(1.0, |t| t.gain);
            how.mix.ride = even(&how.mix, [ours, theirs], [now, gain * 10f32.powf(how.trim / 20.0)]);
        }
        let mix = &how.mix;
        if mix.hands.is_some() {
            let turned = |incoming: bool| Some(Turned { parts: how.parts[usize::from(incoming)].clone(), how: How::Mixed { mix: mix.clone(), incoming } });
            next.turned = turned(true);
            if let Some(cur) = &mut self.current {
                cur.turned = turned(false);
            }
        }
        self.winding = None;
        if let Ok(mut on_air) = self.shared.on_air.lock() {
            *on_air = Some(mix.clone());
        }
        self.shared.mixing.store(true, Ordering::Release);
        self.blend = Some(Box::new(Blend { next, how, done: 0, from, steady, out: Side::new(self.rate), inc: Side::new(self.rate), marked: false }));
    }

    fn produce_blend(&mut self) {
        let Some(mut blend) = self.blend.take() else { return };
        let Some(cur) = &self.current else { return };
        let songs = [self.stems(&cur.buffer), self.stems(&blend.next.buffer)];
        let bake = self.bake(BLOCK);
        let Some(cur) = &mut self.current else { return };
        let mix = &blend.how.mix;
        let (rate, out_speed) = (self.rate, f64::from(cur.speed));
        let beat_frames = mix.out_beat * f64::from(rate) / 1000.0 / out_speed;
        let beat = blend.done as f64 / beat_frames;
        let length = f64::from(mix.length);
        // the singer, or the ring of them, is let out over the next song
        let last = length + f64::from(mix.carry);
        let ringing = self.overs.iter().any(|o| cur.frames < o.at + (o.sound.len() / 2) as f64);

        if !mix.lean.is_empty() {
            let ahead = BLOCK as f64 / beat_frames;
            let gained = mix.leaning(beat.min(length) + ahead) - mix.leaning(beat.min(length));
            blend.next.speed = blend.steady * if beat < length { (1.0 + gained / ahead / mix.in_beat) as f32 } else { 1.0 };
        }
        let from = cur.frames;
        let mut out = if beat < last + 1.0 || ringing && beat < last + 6.0 { baked(&cur.pull(BLOCK, rate, songs[0].as_deref()), bake.0, bake.1) } else { Vec::new() };
        out.resize(BLOCK * 2, 0.0);
        let wait = (((blend.from - beat) * beat_frames).round().max(0.0) as usize).min(BLOCK);
        let mut inc = vec![0.0; wait * 2];
        let mut next_ended = false;
        if wait < BLOCK {
            inc.extend(baked(&blend.next.pull(BLOCK - wait, rate, songs[1].as_deref()), bake.0, bake.1));
            next_ended = inc.len() < BLOCK * 2;
        }
        inc.resize(BLOCK * 2, 0.0);

        // two loud songs at once are brought down to the loudness of one
        let both = |beat: f32| {
            let (mut a, mut b) = (mix.knobs(false, beat), mix.knobs(true, beat));
            // the seamless blend shares every part of the sound out already
            let room = if mix.hands.is_some() || matches!(mix.mv, Move::Seamless | Move::Dissolve) { 1.0 } else { 1.0 / (a.gain * a.gain + b.gain * b.gain).sqrt().max(1.0) };
            let room = room * mix.riding(beat);
            (a.gain, b.gain) = (a.gain * room, b.gain * room);
            (a, b)
        };
        let (at, bf) = (beat as f32, beat_frames as f32);
        let (loud_out, loud_in) = (blend.out.peak, blend.inc.peak);
        blend.out.run(&mut out, at, bf, loud_in, (1.0 - at).clamp(0.0, 1.0), |b| both(b).0);
        let dry = ((at - mix.length - 6.0) / 2.0).clamp(0.0, 1.0);
        blend.inc.run(&mut inc, at, bf, loud_out, dry, |b| both(b).1);
        out.iter_mut().zip(&inc).for_each(|(a, b)| *a = limit(*a + b));
        self.overs.retain(|o| o.run::<2>(&mut out, from, out_speed));
        // the beat both are on is counted on the one people hear as the song that's playing
        let count = |song: usize, end: f64| songs[song].as_ref().map_or(-1.0, |s| s.beat(end * 1000.0 / f64::from(rate)));
        let beats = if blend.marked { (count(1, blend.next.frames - BLOCK as f64 * f64::from(blend.next.speed)), count(1, blend.next.frames)) } else { (count(0, from), count(0, from + BLOCK as f64 * out_speed)) };

        let swap = (f64::from(mix.swap) * beat_frames) as u64;
        let speed = if blend.marked { blend.next.speed } else { cur.speed };
        if !blend.marked && blend.done + BLOCK as u64 > swap {
            blend.marked = true;
            self.owed = 0.0;
            if let Ok(mut slot) = self.shared.decoded.lock() {
                *slot = blend.next.session.meta.clone();
            }
            self.shared.switch_base.store(mix.in_cue as u64, Ordering::Release);
            self.shared.switch_at.store(self.produced() + swap - blend.done, Ordering::Release);
        } else {
            self.gone_by(BLOCK as f64 * f64::from(speed - 1.0));
        }
        blend.done += BLOCK as u64;
        spread(&widen(&out, touch::DONE), beats, self.channels, &mut self.ready);
        let settled = beat > last + 8.0 && blend.out.quiet() && blend.inc.quiet() || beat > last + 24.0;
        if settled || next_ended {
            self.overs.clear();
            blend.next.turned = None;
            self.current = Some(blend.next);
            self.shared.mixing.store(false, Ordering::Release);
        } else {
            self.blend = Some(blend);
        }
    }

    // the speaker counts the next song from here on
    fn mark_switch(&self) {
        self.shared.switch_at.store(self.produced(), Ordering::Release);
    }

    // both songs, mixed on equal-power curves, one chunk at a time
    fn produce_fade(&mut self) {
        let songs = [self.current.as_ref().map(|t| &t.buffer), self.fade.as_ref().map(|f| &f.next.buffer)].map(|b| b.and_then(|b| self.stems(b)));
        let (bake, tune) = (self.bake(CHUNK), self.tune());
        let Some(fade) = &mut self.fade else { return };
        let Some(cur) = &mut self.current else {
            // nothing to fade from any more, the next song simply carries on
            if let Some(f) = self.fade.take() {
                self.current = Some(f.next);
            }
            return;
        };
        let want = CHUNK * 2;
        while fade.out.len() < want && !fade.out_ended {
            match cur.next(self.rate, songs[0].as_deref(), tune) {
                Some(s) => fade.out.extend(baked(&s, bake.0, bake.1)),
                None => fade.out_ended = true,
            }
        }
        let mut next_ended = false;
        while fade.inc.len() < want {
            match fade.next.next(self.rate, songs[1].as_deref(), tune) {
                Some(s) => fade.inc.extend(baked(&s, bake.0, bake.1)),
                None => {
                    next_ended = true;
                    break;
                }
            }
        }
        let frames = if fade.out_ended { fade.inc.len() / 2 } else { (fade.out.len() / 2).min(fade.inc.len() / 2) };
        let mut mixed = Vec::with_capacity(frames * 2);
        for k in 0..frames {
            let t = ((fade.done + k as u64) as f32 / fade.total as f32).min(1.0);
            let (down, up) = ((t * FRAC_PI_2).cos(), (t * FRAC_PI_2).sin());
            let a = |i: usize| fade.out.get(i).copied().unwrap_or(0.0);
            mixed.push(a(k * 2) * down + fade.inc[k * 2] * up);
            mixed.push(a(k * 2 + 1) * down + fade.inc[k * 2 + 1] * up);
        }
        fade.out.drain(..(frames * 2).min(fade.out.len()));
        fade.inc.drain(..frames * 2);
        fade.done += frames as u64;
        let from = fade.next.frames;
        fade.next.frames += frames as f64;
        cur.frames += frames as f64;
        let count = |at: f64| songs[1].as_ref().map_or(-1.0, |s| s.beat(at * 1000.0 / f64::from(self.rate)));
        spread(&widen(&mixed, touch::DONE), (count(from), count(from + frames as f64)), self.channels, &mut self.ready);
        let over = fade.done >= fade.total || (fade.out_ended && fade.out.is_empty()) || next_ended;
        if over {
            if let Some(f) = self.fade.take() {
                let mut rest = f.inc;
                if !rest.is_empty() {
                    spread(&widen(&std::mem::take(&mut rest), touch::DONE), (-1.0, -1.0), self.channels, &mut self.ready);
                }
                if let Ok(mut slot) = self.shared.decoded.lock() {
                    *slot = f.next.session.meta.clone();
                }
                self.current = Some(f.next);
            }
        }
    }
}

// takes out what's left of a quiet stretch after its first half second, and says how many frames that was
fn cut_silence<const W: usize>(stereo: &mut Vec<f32>, quiet: &mut u64, rate: usize) -> u64 {
    const QUIET: f32 = 0.006;
    let (before, keep) = (stereo.len() / W, (rate / 2) as u64);
    let mut kept = Vec::with_capacity(stereo.len());
    // looked at ten milliseconds at a time, so the start of the next sound is never clipped off
    for block in stereo.chunks((rate / 100).max(1) * W) {
        if block.iter().any(|s| s.abs() > QUIET) {
            *quiet = 0;
        } else {
            *quiet += (block.len() / W) as u64;
        }
        if *quiet <= keep {
            kept.extend_from_slice(block);
        }
    }
    *stereo = kept;
    (before - stereo.len() / W) as u64
}

// symphonia's own decoders plus opus, built once, so a phone's opus files and webm downloads play like any other song
fn codecs() -> &'static CodecRegistry {
    static CODECS: OnceLock<CodecRegistry> = OnceLock::new();
    CODECS.get_or_init(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        registry
    })
}

pub(super) fn verify(buffer: Arc<StreamBuffer>) -> Result<(), String> {
    let mut decoder = open(buffer, 48_000)?;
    decoder.next_stereo().filter(|samples| !samples.is_empty())
        .map(|_| ()).ok_or_else(|| "The downloaded file has no playable audio.".into())
}

// the whole song heard the way a dj would, waiting for it to download, none when it can't be read or nobody wants it any more
pub(crate) fn listen(buffer: Arc<StreamBuffer>) -> Option<Heard> {
    let mut session = open(buffer.clone(), 0).ok()?;
    let step = f64::from(session.meta.sample_rate.unwrap_or(44_100)) / f64::from(hear::RATE);
    let mut listener = hear::Listener::default();
    let (mut sum, mut count, mut read, mut made) = (0.0f32, 0u32, 0u64, 0u64);
    let mut mono = Vec::new();
    while let Some(stereo) = session.next_stereo() {
        mono.clear();
        for frame in stereo.chunks_exact(2) {
            // each sample is the average of the ones it stands for, which adds no delay
            sum += (frame[0] + frame[1]) * 0.5;
            count += 1;
            read += 1;
            if read as f64 >= (made + 1) as f64 * step {
                mono.push(sum / count as f32);
                (sum, count) = (0.0, 0);
                made += 1;
            }
        }
        listener.feed(&mono);
        if buffer.dropped() {
            return None;
        }
    }
    if buffer.failed() { None } else { listener.finish() }
}

// where a song is really sung, with its voice taken out to be sure, and the seconds with no music in them
pub(crate) fn listen_voice(buffer: Arc<StreamBuffer>, heard: &Heard) -> Option<Heard> {
    let mut session = open(buffer.clone(), 0).ok()?;
    let rate = session.meta.sample_rate.unwrap_or(44_100);
    let (moments, close) = split::voices(rate, || session.next_stereo(), || !buffer.dropped())?;
    let (first, step) = split::moment_ms(rate);
    #[cfg(test)]
    if let Ok(to) = std::env::var("MOCHY_MOMENTS") {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        std::fs::write(format!("{to}/{}.f32", N.fetch_add(1, Ordering::Relaxed)), close.iter().flat_map(|m| [m.voice, m.whole]).flat_map(f32::to_le_bytes).collect::<Vec<u8>>()).unwrap();
    }
    let (vocal, bare) = split::sung(&moments, heard.energy.len());
    Some(Heard { lines: crate::dj::lines::find(&close, first, step), ..heard.clone().with_voice(vocal, &bare) })
}

// a stretch of a song taken apart, none when it can't be read or nobody wants it any more
fn apart(buffer: Arc<StreamBuffer>, rate: u32, from_ms: f64, to_ms: f64, wanted: impl Fn() -> bool) -> Option<Parts> {
    if !wanted() {
        return None;
    }
    let again = buffer.clone();
    let mut session = open(buffer, rate).ok()?;
    // the model hears a little more on either side than is kept
    let from = (from_ms / 1000.0 - 1.5).max(0.0);
    if !session.reach(&again, from) {
        return None;
    }
    let frames = ((to_ms / 1000.0 + 1.5 - from) * f64::from(rate)) as usize;
    let mut sound = Vec::with_capacity(frames * 2);
    while sound.len() < frames * 2 {
        let Some(more) = session.next_stereo() else { break };
        sound.extend(more);
    }
    let parts = split::split(&sound, rate, wanted)?;
    Some(Parts::new(rate, (from * f64::from(rate)).round() as u64, &sound, &parts))
}

// one of the pieces a whole song is taken apart in, none when it can't be read or nobody wants it any more
pub(crate) fn piece(song: Arc<StreamBuffer>, rate: u32, n: u64, wanted: impl Fn() -> bool) -> Option<Parts> {
    let (long, before, all) = split::piece_frames(rate);
    let begin = n as i64 * long as i64 - before as i64;
    // the first one hears silence before the song
    let mut sound = vec![0.0f32; (-begin).max(0) as usize * 2];
    let mut session = open(song.clone(), rate).ok()?;
    if begin > 0 && !session.reach(&song, begin as f64 / f64::from(rate)) {
        return None;
    }
    while sound.len() < all * 2 && wanted() {
        let Some(more) = session.next_stereo() else { break };
        sound.extend(more);
    }
    if song.failed() {
        return None;
    }
    sound.resize(all * 2, 0.0);
    let parts = split::piece(&sound, rate, wanted)?;
    let lean = split::lean_frames(rate);
    // the very first has nothing to lean into
    let skip = if n == 0 { lean } else { 0 };
    let [voice, drums, bass] = &parts;
    let kept = [voice, drums, bass].map(|p| p[skip * 2..].to_vec());
    Some(Parts::new(rate, (n as usize * long + skip - lean) as u64, &sound[(before + skip - lean) * 2..(before + long + lean) * 2], &kept))
}

// the few beats an extra needs, brought to the playing song's tempo and pitch, with its loudness beside that song's in db
// a mashup has the playing song's own singer taken out under it too, that song coming with its gain and tone
pub(crate) fn make_over(buffer: Arc<StreamBuffer>, extra: &Extra, rate: u32, level: f32, ours: Option<(Arc<StreamBuffer>, f32, Option<(f32, f32)>)>, until: Weak<OnceLock<Parts>>) -> Option<Over> {
    let long = extra.beats as f64 * extra.from_beat;
    let parts = apart(buffer, rate, extra.from, extra.from + long + 300.0, || until.strong_count() > 0)?;
    let which = if extra.kind == Kind::Drums { split::DRUMS } else { split::VOICE };
    let first = ((extra.from * f64::from(rate) / 1000.0) as u64).saturating_sub(parts.from) as usize;
    let source: Vec<f32> = parts.sound.get(first..)?.iter().flat_map(|f| [f[which * 2], f[which * 2 + 1]]).map(|v| f32::from(v) / 16_384.0).collect();
    let mut chunks = source.chunks(4096).map(<[f32]>::to_vec);
    let beat = extra.beat * f64::from(rate) / 1000.0;
    let frames = (extra.beats as f64 * beat) as usize;
    let mut one = Stretch::<2>::default().pull(frames, (extra.from_beat / extra.beat) as f32, 2f32.powf(f32::from(extra.shift) / 12.0), rate, || chunks.next());
    one.resize(frames * 2, 0.0);
    // it sits a little under the song, since it's a guest
    let gain = 10f32.powf((level.clamp(-9.0, 9.0) - if extra.kind == Kind::Drums { 5.0 } else { 1.5 }) / 20.0);
    let edge = (rate / 200) as usize;
    let mut low = [0.0f32; 2];
    let step = 1.0 - (-std::f32::consts::TAU * if extra.kind == Kind::Drums { 300.0 } else { 140.0 } / rate as f32).exp();
    for (i, frame) in one.chunks_exact_mut(2).enumerate() {
        let ends = (i.min(frames - 1 - i) as f32 / edge as f32).min(1.0) * gain;
        for (v, low) in frame.iter_mut().zip(&mut low) {
            // the kick and the room under a voice stay the playing song's own
            *low += step * (*v - *low);
            *v = (*v - *low) * ends;
        }
    }
    let mut sound = one.repeat(extra.times.max(1));
    if extra.kind == Kind::Drums {
        // in and out over a bar, so it's there before anyone notices it came
        let (all, bar) = (sound.len() / 2, beat * 4.0);
        sound.chunks_exact_mut(2).enumerate().for_each(|(i, f)| { let g = (i.min(all - i) as f64 / bar).min(1.0) as f32; f.iter_mut().for_each(|v| *v *= g) });
    } else {
        // the last word rings away over the beats after it
        let delay = (beat * 0.75) as usize * 2;
        sound.resize(sound.len() + delay * 5, 0.0);
        for i in delay..sound.len() {
            sound[i] += sound[i - delay] * 0.32;
        }
    }
    if let (Kind::Mashup, Some((ours, gain, tone))) = (extra.kind, ours) {
        let end = extra.at + extra.beats as f64 * extra.beat;
        let parts = apart(ours, rate, extra.at, end + 50.0, || until.strong_count() > 0)?;
        let at = (extra.at * f64::from(rate) / 1000.0) as u64;
        let here = parts.sound.get(at.saturating_sub(parts.from) as usize..)?;
        // as loud as the music it's sung over is right there, since a song's quiet part would be drowned by a voice set for its loud one
        let power = |frames: &mut dyn Iterator<Item = f32>| { let (n, sum) = frames.fold((1.0f32, 0.0f32), |(n, sum), v| (n + 1.0, sum + v * v)); (sum / n).sqrt() };
        let music = power(&mut here.iter().take(frames).step_by(7).map(|f| (0..3).filter(|p| *p != split::VOICE).map(|p| f32::from(f[p * 2])).sum::<f32>() / 16_384.0 * gain));
        let voice = power(&mut sound.iter().step_by(14).copied().filter(|v| v.abs() > 0.004));
        let fit = (music / voice.max(1e-4)).clamp(0.3, 1.6);
        sound.iter_mut().for_each(|v| *v *= fit);
        let mut own: Vec<f32> = here.iter().take(frames).flat_map(|f| [f[split::VOICE * 2], f[split::VOICE * 2 + 1]]).map(|v| f32::from(v) / 16_384.0 * gain).collect();
        if let Some((low, high)) = tone {
            Tone::new(rate, low, high).run(&mut own);
        }
        // out over a beat at either end, so it steps back and isn't cut off
        for (i, (f, o)) in sound.chunks_exact_mut(2).zip(own.chunks_exact(2)).enumerate() {
            let away = (i.min(frames - 1 - i) as f64 / beat).min(1.0) as f32;
            (0..2).for_each(|s| f[s] -= o[s] * away);
        }
    }
    Some(Over { at: extra.at * f64::from(rate) / 1000.0, sound, until, own: false })
}

// takes both songs apart where a mix needs them, this one's first since it's heard first
pub(crate) fn ready_parts(mix: &Mix, slots: &[Weak<OnceLock<Parts>>; 2], [ours, theirs]: [Arc<StreamBuffer>; 2], rate: u32) {
    let swap = f64::from(mix.swap);
    // with what it takes for a last line to be finished, wherever that turns out to be
    let over = f64::from(crate::dj::plan::most_over(mix));
    let spans = [(ours, mix.out_start, mix.out_start + (f64::from(mix.length) + over) * mix.out_beat), (theirs, mix.in_cue - swap * mix.in_beat, mix.in_cue + (f64::from(mix.length) - swap) * mix.in_beat)];
    for ((song, from, to), slot) in spans.into_iter().zip(slots) {
        let Some(parts) = apart(song, rate, from, to, || slot.strong_count() > 0) else { return };
        if let Some(slot) = slot.upgrade() {
            let _ = slot.set(parts);
        }
    }
}

// a rate of 0 keeps the song's own
fn open(buffer: Arc<StreamBuffer>, out_rate: u32) -> Result<Session, String> {
    let failed = buffer.clone();
    let source = MediaSourceStream::new(Box::new(Reader::new(buffer)), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    hint.with_extension("m4a");
    let format = symphonia::default::get_probe().probe(&hint, source, FormatOptions::default(), MetadataOptions::default()).map_err(|_| {
        if failed.failed() {
            "Couldn't download this song. Check your connection and try again.".to_string()
        } else {
            "This song's file looks damaged, so it can't play.".to_string()
        }
    })?;
    let track = format.default_track(TrackType::Audio).ok_or("This song has no sound in it.")?;
    let track_id = track.id;
    let clock = track.time_base;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("This song has no sound in it.")?.clone();
    let decoder = codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|_| "This song comes in a format the app can't play yet.".to_string())?;
    let in_rate = params.sample_rate.unwrap_or(44_100);
    let tick = clock.map_or(1.0 / f64::from(in_rate), |c| f64::from(c.numer.get()) / f64::from(c.denom.get()));
    let out_rate = if out_rate == 0 { in_rate } else { out_rate };
    let channels = params.channels.as_ref().map(|c| c.count()).filter(|&n| n > 0);
    let meta = super::DecodedMeta {
        codec: Some(decoder.codec_info().short_name.to_uppercase()),
        sample_rate: params.sample_rate,
        channels,
        bit_depth: params.bits_per_sample,
        resampled_from: (in_rate != out_rate).then_some(in_rate),
        resampled_to: (in_rate != out_rate).then_some(out_rate),
    };
    let resampler = if in_rate == out_rate {
        None
    } else {
        Some(Fft::<f32>::new(in_rate as usize, out_rate as usize, CHUNK, 2, FixedSync::Input).map_err(|_| "Couldn't match the speaker's sample rate.".to_string())?)
    };
    let lead = resampler.as_ref().map_or(0, |r| r.output_delay());
    Ok(Session { format, decoder, track: track_id, meta, resampler, pending: Vec::new(), skip: 0, land: None, seen: None, lost: 0, in_rate, tick, lead, out_rate, at: 0, drop: 0, scratch: Vec::new() })
}

impl Session {
    // jumps there, or opens the song afresh and reads its way there when it can't be jumped into
    fn reach(&mut self, buffer: &Arc<StreamBuffer>, seconds: f64) -> bool {
        if self.seek(seconds) {
            return true;
        }
        let Ok(afresh) = open(buffer.clone(), self.out_rate) else { return false };
        *self = afresh;
        self.drop = (seconds.max(0.0) * f64::from(self.out_rate)).round() as usize;
        true
    }

    fn seek(&mut self, seconds: f64) -> bool {
        // from a whole second a little before, so every frame is the very one it would be playing from the start, and the decoder has warmed up
        let mut base = (seconds - 0.5).max(0.0).floor();
        for back in [1.0, 4.0, 0.0] {
            let Some(time) = Time::try_from_secs_f64(base) else { return false };
            let Ok(seeked) = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }) else { return false };
            if seeked.actual_ts.get() as f64 * self.tick <= seconds {
                break;
            }
            // some webm files can't be entered where they should be, and past what was asked for is no use
            if back == 0.0 {
                return false;
            }
            base = (base - back).max(0.0);
        }
        (self.seen, self.lost) = (None, 0);
        (self.skip, self.drop, self.at) = (0, 0, 0);
        self.land = Some((base, (seconds.max(0.0) * f64::from(self.out_rate)).round() as u64));
        self.decoder.reset();
        self.pending.clear();
        if let Some(r) = &mut self.resampler {
            r.reset();
            self.lead = r.output_delay();
        }
        true
    }

    // works out what to throw away once it's known where a seek came down, which some files only say with their first sound
    fn landed(&mut self, secs: f64, frames: usize, base: f64, wanted: u64) {
        let rate = f64::from(self.in_rate);
        let mut first = secs * rate;
        if self.tick * rate > 1.5 {
            // a clock that only counts milliseconds, but every packet is as long as the next
            first = (first / frames as f64).round() * frames as f64;
        }
        let first = first.round().max(0.0);
        self.skip = (base * rate - first).max(0.0) as u64;
        self.at = ((first + self.skip as f64) * f64::from(self.out_rate) / rate).round() as u64;
        self.drop = wanted.saturating_sub(self.at) as usize;
    }

    // the next stretch of the song as interleaved stereo at the speaker's rate, or none at the end
    fn next_stereo(&mut self) -> Option<Vec<f32>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) | Err(_) => return self.drain(),
            };
            if packet.track_id != self.track {
                continue;
            }
            // a damaged packet is skipped rather than ending the song
            let Ok(decoded) = self.decoder.decode(&packet) else { continue };
            let channels = decoded.spec().channels().count().max(1);
            self.scratch.clear();
            decoded.copy_to_vec_interleaved::<f32>(&mut self.scratch);
            let mut stereo = to_stereo(&self.scratch, channels);
            if let Some((base, wanted)) = self.land.take_if(|_| !stereo.is_empty()) {
                self.landed(packet.pts.get() as f64 * self.tick, stereo.len() / 2, base, wanted);
            }
            if self.tick * f64::from(self.in_rate) < 1.5 && !stereo.is_empty() {
                // ogg files leave out a few frames here and there, and the song's own clock knows where
                let here = ((packet.pts.get() + packet.trim_start.get() as i64) as f64 * self.tick * f64::from(self.in_rate)).round() as i64;
                let lost = self.seen.map_or(0, |s| here - s);
                if lost != 0 && lost.abs() < i64::from(self.in_rate) {
                    // counted together, so many small ones don't each round away a little
                    let as_out = |frames: i64| (frames as f64 * f64::from(self.out_rate) / f64::from(self.in_rate)).round() as i64;
                    self.at = self.at.saturating_add_signed(as_out(self.lost + lost) - as_out(self.lost));
                    self.lost += lost;
                }
                self.seen = Some(here + (stereo.len() / 2) as i64);
            }
            if self.skip > 0 {
                let drop = (self.skip as usize).min(stereo.len() / 2);
                stereo.drain(..drop * 2);
                self.skip -= drop as u64;
            }
            let mut out = self.resample(stereo, false);
            let early = self.drop.min(out.len() / 2);
            out.drain(..early * 2);
            self.drop -= early;
            self.at += (early + out.len() / 2) as u64;
            if !out.is_empty() {
                return Some(out);
            }
        }
    }

    // whatever the resampler is still holding once the song has run out
    fn drain(&mut self) -> Option<Vec<f32>> {
        if self.resampler.is_none() || self.pending.is_empty() {
            return None;
        }
        let out = self.resample(Vec::new(), true);
        self.at += (out.len() / 2) as u64;
        (!out.is_empty()).then_some(out)
    }

    fn resample(&mut self, stereo: Vec<f32>, last: bool) -> Vec<f32> {
        let Some(resampler) = &mut self.resampler else { return stereo };
        self.pending.extend_from_slice(&stereo);
        let mut out = Vec::new();
        let mut chunk_out = vec![0.0f32; resampler.output_frames_max() * 2];
        while self.pending.len() >= CHUNK * 2 || (last && !self.pending.is_empty()) {
            let frames = (self.pending.len() / 2).min(CHUNK);
            let mut input = self.pending[..frames * 2].to_vec();
            // the final short chunk is padded with silence because the resampler only takes whole chunks
            input.resize(CHUNK * 2, 0.0);
            let Ok(input_adapter) = InterleavedSlice::new(&input, 2, CHUNK) else { break };
            let out_frames = resampler.output_frames_max();
            let Ok(mut output_adapter) = InterleavedSlice::new_mut(&mut chunk_out, 2, out_frames) else { break };
            let Ok((_, produced)) = resampler.process_into_buffer(&input_adapter, &mut output_adapter, None) else { break };
            out.extend_from_slice(&chunk_out[..produced * 2]);
            self.pending.drain(..frames * 2);
        }
        let early = self.lead.min(out.len() / 2);
        out.drain(..early * 2);
        self.lead -= early;
        out
    }
}

fn to_stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        2 => samples.to_vec(),
        1 => samples.iter().flat_map(|s| [*s, *s]).collect(),
        n => samples.chunks(n).flat_map(|f| [f[0], f[1]]).collect(),
    }
}

// laid out for however many channels the speaker has, left and right first and any others silent, then the parts, whether they're known, and the beat
fn spread(wide: &[f32], (from, to): (f32, f32), channels: usize, out: &mut Vec<f32>) {
    let frames = (wide.len() / WIDE).max(1) as f32;
    for (n, frame) in wide.chunks_exact(WIDE).enumerate() {
        if channels == 1 {
            out.push((frame[0] + frame[1]) * 0.5);
        } else {
            out.extend_from_slice(&frame[..2]);
            out.extend(std::iter::repeat_n(0.0, channels - 2));
        }
        out.extend_from_slice(&frame[2..]);
        out.push(if from < 0.0 || to < 0.0 { -1.0 } else { from + (to - from) * n as f32 / frames });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_long_part_of_a_silence_is_cut() {
        let rate = 1000;
        let sound = |seconds: f32, level: f32| vec![level; (seconds * rate as f32) as usize * 2];
        let mut quiet = 0;
        let mut out = Vec::new();
        let mut cut = 0;
        for mut part in [sound(1.0, 0.5), sound(0.3, 0.0), sound(1.0, 0.5), sound(2.0, 0.001), sound(1.0, 0.0), sound(1.0, 0.5)] {
            cut += cut_silence::<2>(&mut part, &mut quiet, rate);
            out.extend(part);
        }
        assert_eq!(cut, 2500);
        assert_eq!(out.len() / 2, 6300 - 2500);
        assert_eq!(out.iter().filter(|s| **s == 0.5).count(), 3000 * 2);
    }

    // a song as a wav file already downloaded
    fn wav(mono: &[f32], rate: u32) -> Arc<StreamBuffer> {
        let mut bytes = Vec::new();
        let data = mono.len() as u32 * 4;
        bytes.extend(b"RIFF");
        bytes.extend((36 + data).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        for v in [1u16, 2] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 4).to_le_bytes());
        for v in [4u16, 16] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(b"data");
        bytes.extend(data.to_le_bytes());
        for s in mono {
            let v = ((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes();
            bytes.extend(v);
            bytes.extend(v);
        }
        let buffer = StreamBuffer::new();
        buffer.set_total(bytes.len() as u64);
        buffer.push(&bytes);
        buffer.finish(true);
        buffer
    }

    fn decoder(rate: u32, song: Arc<StreamBuffer>) -> Decoder {
        let shared = Arc::new(Shared::default());
        let mut d = Decoder { shared, rate, channels: 2, current: None, queued: None, fade: None, blend: None, winding: None, overs: Vec::new(), owed: 0.0, ready: Vec::new(), written: 0, quiet: 0, baked: [1.0; 4] };
        d.obey(Command::Load { buffer: song, gain: 1.0, duration: 0.0, position: 0.0, generation: 1 });
        d
    }

    // everything the speaker would get, up to this many seconds or the end
    fn play(d: &mut Decoder, secs: f64) -> Vec<f32> {
        let mut out = Vec::new();
        while d.current.is_some() && (out.len() / 2) as f64 / f64::from(d.rate) < secs {
            d.produce();
            d.written += (d.ready.len() / d.wide()) as u64;
            out.extend(d.ready.chunks(d.wide()).flat_map(|f| [f[0], f[1]]));
            d.ready.clear();
        }
        out
    }

    // what the speaker does with frames from the decoder, with a script of what the hands do at which second
    fn touched(d: &mut Decoder, secs: f64, mut script: Vec<(f64, Box<dyn Fn(&touch::Touch)>)>) -> Vec<f32> {
        let (mut hands, wide, rate) = (touch::Hands::new(d.rate), d.wide(), f64::from(d.rate));
        let control = d.shared.touch.clone();
        let (mut queue, mut at, mut out) = (Vec::<f32>::new(), 0u64, Vec::new());
        while (at as f64) < secs * rate {
            while queue.len() < wide * d.rate as usize / 2 && d.current.is_some() {
                d.produce();
                d.written += (d.ready.len() / wide) as u64;
                queue.append(&mut d.ready);
            }
            while script.first().is_some_and(|(when, _)| *when * rate <= at as f64) {
                script.remove(0).1(&control);
            }
            let look = hands.begin(&control);
            if look.is_some() {
                hands.look(at, (queue.len() / wide).min(480 + look.unwrap_or(0)), |i| std::array::from_fn(|c| queue[i * wide + c]));
            }
            for i in 0..480 {
                out.extend(if look.is_some() { hands.frame(&control, (at + i) as f64, 1.0) } else { [queue[i as usize * wide], queue[i as usize * wide + 1]] });
            }
            hands.tell(&control, at as f64);
            queue.drain(..480 * wide);
            at += 480;
        }
        out
    }

    // a hum for a voice, a click on every beat for drums and a low note for bass, with the parts handed over as the model would
    fn band(rate: u32, secs: usize) -> (Vec<f32>, [Vec<f32>; 3]) {
        let t = |i: usize| i as f32 / rate as f32;
        let tau = std::f32::consts::TAU;
        let make = |f: &dyn Fn(usize) -> f32| -> Vec<f32> { (0..secs * rate as usize).map(f).collect() };
        let voice = make(&|i| 0.15 * (tau * 500.0 * t(i)).sin());
        let drums = make(&|i| 0.3 * (tau * 180.0 * (t(i) % 0.5)).sin() * (-(t(i) % 0.5) * 30.0).exp());
        let bass = make(&|i| 0.15 * (tau * 60.0 * t(i)).sin());
        let whole = (0..voice.len()).map(|i| voice[i] + drums[i] + bass[i] + 0.1 * (tau * 1100.0 * t(i)).sin()).collect();
        (whole, [voice, drums, bass])
    }

    fn with_parts(rate: u32, secs: usize) -> (Decoder, Vec<f32>, [Vec<f32>; 3]) {
        let (whole, parts) = band(rate, secs);
        let song = wav(&whole, rate);
        let d = decoder(rate, song.clone());
        let stems = Stems::new(song, secs as f64, rate, 0);
        let _ = stems.beats.set(((0..secs * 2).map(|b| b as f64 * 500.0).collect(), 0));
        let stereo = |v: &[f32]| v.iter().flat_map(|v| [*v, *v]).collect::<Vec<f32>>();
        let (long, _, _) = split::piece_frames(rate);
        let lean = split::lean_frames(rate);
        for n in 0..(secs * rate as usize).div_ceil(long) {
            let (a, b) = ((n * long).saturating_sub(lean), ((n + 1) * long + lean).min(whole.len()));
            stems.put(n as u64, Parts::new(rate, a as u64, &stereo(&whole[a..b]), &[0, 1, 2].map(|p| stereo(&parts[p][a..b]))));
        }
        *d.shared.stems.lock().unwrap() = vec![Arc::new(stems)];
        d.shared.touch.turn(true);
        (d, whole, parts)
    }

    fn rms(v: impl Iterator<Item = f32>) -> f32 {
        let all: Vec<f32> = v.collect();
        (all.iter().map(|v| v * v).sum::<f32>() / all.len().max(1) as f32).sqrt()
    }

    #[test]
    fn the_singer_leaves_the_band_as_it_was() {
        let rate = 48_000;
        let (mut d, whole, parts) = with_parts(rate, 24);
        let out = touched(&mut d, 20.0, vec![(3.0, Box::new(|t| t.sing(0.0)))]);
        let r = rate as usize;
        let off = |from: usize, to: usize, gone: f32| rms((from * r..to * r).map(|i| out[i * 2] - (whole[i] - parts[0][i] * gone)));
        assert!(off(1, 3, 0.0) < 0.001, "untouched it's the song, off by {}", off(1, 3, 0.0));
        // over the seams between pieces too, which fall about every five seconds
        assert!(off(5, 20, 1.0) < 0.002, "off by {}", off(5, 20, 1.0));
    }

    #[test]
    fn each_part_is_as_loud_as_its_string_says() {
        let rate = 48_000;
        let (mut d, whole, parts) = with_parts(rate, 24);
        let out = touched(&mut d, 20.0, vec![
            (3.0, Box::new(|t| t.level([1.5, 0.5, 1.0, 0.0], [true; 4]))),
            (8.0, Box::new(|t| t.level([1.0; 4], [false, true, false, false]))),
            (13.0, Box::new(|t| t.level([1.0; 4], [true; 4]))),
        ]);
        let r = rate as usize;
        let rest = |i: usize| whole[i] - parts[0][i] - parts[1][i] - parts[2][i];
        let off = |from: usize, to: usize, g: [f32; 4]| rms((from * r..to * r).map(|i| out[i * 2] - (parts[0][i] * g[0] + parts[1][i] * g[1] + parts[2][i] * g[2] + rest(i) * g[3])));
        for (from, to, g) in [(1, 3, [1.0; 4]), (4, 8, [1.5, 0.5, 1.0, 0.0]), (9, 13, [0.0, 1.0, 0.0, 0.0]), (14, 20, [1.0; 4])] {
            assert!(off(from, to, g) < 0.003, "{from} to {to} s is off by {}", off(from, to, g));
        }
        // and the picture knows who's loud
        assert!(d.shared.touch.loud()[0] > 0.3);
    }

    // another pitch at the same speed, there and back, with everything in the song still when it was
    #[test]
    fn the_pitch_moves_and_the_time_does_not() {
        let rate = 48_000;
        let r = f64::from(rate);
        let song: Vec<f32> = (0..rate as usize * 30).map(|i| {
            let t = i as f64 / r;
            let hit = if (t % 5.0) < 0.004 && t > 1.0 { 0.6 * (std::f64::consts::TAU * 3000.0 * t).sin() } else { 0.0 };
            (0.2 * (std::f64::consts::TAU * 440.0 * t).sin() + hit) as f32
        }).collect();
        let mut d = decoder(rate, wav(&song, rate));
        let mut out = Vec::new();
        for (tune, until) in [(1.0f32, 3.0), (2f32.powf(4.0 / 12.0), 12.0), (0.8, 20.0), (1.0, 28.0)] {
            d.shared.tune.store(tune.to_bits(), Ordering::Relaxed);
            let had = out.len() as f64 / 2.0 / r;
            out.extend(play(&mut d, until - had));
        }
        let mono: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
        let hz = |from: f64, to: f64| {
            let s = &mono[(from * r) as usize..(to * r) as usize];
            s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64 / (to - from)
        };
        for (from, to, want) in [(1.2, 2.8, 440.0), (5.5, 9.5, 554.4), (15.5, 19.5, 352.0), (21.0, 24.5, 440.0)] {
            assert!((hz(from, to) - want).abs() < 6.0, "{} hz and not {want}", hz(from, to));
        }
        for n in 1..6 {
            let at = f64::from(n) * 5.0;
            let (a, b) = (((at - 0.2) * r) as usize, ((at + 0.2) * r) as usize);
            let loudest = (a..b).max_by(|x, y| mono[*x].abs().total_cmp(&mono[*y].abs())).unwrap() as f64 / r;
            assert!((loudest - at).abs() < 0.05, "the hit at {at} s came at {loudest}");
        }
    }

    #[test]
    fn parts_leave_and_come_back_on_the_beat() {
        let rate = 48_000;
        let (mut d, whole, parts) = with_parts(rate, 12);
        // asked for between beats
        let out = touched(&mut d, 10.0, vec![(3.2, Box::new(|t| t.want([true, false, true, true]))), (5.1, Box::new(|t| t.want([true; 4])))]);
        let r = f64::from(rate);
        let off = |from: f64, to: f64, gone: f32| rms(((from * r) as usize..(to * r) as usize).map(|i| out[i * 2] - (whole[i] - parts[1][i] * gone)));
        assert!(off(3.2, 3.49, 0.0) < 0.001 && off(3.53, 5.49, 1.0) < 0.001 && off(5.53, 9.0, 0.0) < 0.001, "{} {} {}", off(3.2, 3.49, 0.0), off(3.53, 5.49, 1.0), off(5.53, 9.0, 0.0));
    }

    #[test]
    fn after_a_scratch_the_song_is_where_it_would_have_been() {
        let rate = 48_000;
        let r = f64::from(rate);
        for known in [true, false] {
            let (mut d, whole, parts) = with_parts(rate, 14);
            if !known {
                d.shared.stems.lock().unwrap().clear();
            }
            let mut script: Vec<(f64, Box<dyn Fn(&touch::Touch)>)> = (0..80).map(|i| { let at = i as f64 / 60.0; (3.0 + at, Box::new(move |t: &touch::Touch| t.hand(Some((at as f32 * 18.0).sin() * 3.0))) as Box<dyn Fn(&touch::Touch)>) }).collect();
            script.push((4.4, Box::new(|t| t.hand(None))));
            script.push((8.0, Box::new(|t| t.ring(1.0))));
            script.push((9.0, Box::new(|t| t.ring(0.0))));
            let out = touched(&mut d, 13.0, script);
            let off = |from: f64, to: f64| rms(((from * r) as usize..(to * r) as usize).map(|i| out[i * 2] - whole[i]));
            assert!(off(1.0, 3.0) < 0.001 && off(5.1, 8.0) < 0.002, "{known}: {} {}", off(1.0, 3.0), off(5.1, 8.0));
            assert!(off(3.1, 4.3) > 0.05, "{known}: nothing was scratched");
            if known {
                // the drums and bass went on underneath
                let under: f32 = (3 * rate as usize..4 * rate as usize).map(|i| out[i * 2] * (parts[1][i] + parts[2][i])).sum();
                let own: f32 = (3 * rate as usize..4 * rate as usize).map(|i| (parts[1][i] + parts[2][i]).powi(2)).sum();
                assert!((under / own - 1.0).abs() < 0.25, "{}", under / own);
            }
            assert!(off(9.2, 9.6) > 0.02, "{known}: the echo rings on");
            assert!(off(12.5, 13.0) < 0.01 && out.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{known}: {}", off(12.5, 13.0));
            // no step a speaker would click on, the drum itself moving about 0.02 a sample
            let jump = out.iter().step_by(2).zip(out.iter().step_by(2).skip(1)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(jump < 0.12, "{known}: jumps {jump}");
        }
    }

    // the pieces of a song are the same as taking it apart all at once
    #[test]
    #[ignore = "a minute of work, on /tmp/split/mix48.f32"]
    fn pieces_make_the_whole() {
        let rate = 48_000;
        let sound: Vec<f32> = std::fs::read("/tmp/split/mix48.f32").unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let mono: Vec<f32> = sound.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5).collect::<Vec<f32>>().repeat(3)[..48_000 * 28].to_vec();
        let song = wav(&mono, rate);
        let stereo: Vec<f32> = mono.iter().flat_map(|v| [*v, *v]).collect();
        let at_once = split::split(&stereo, rate, || true).unwrap();
        let stems = Stems::new(song.clone(), 28.0, rate, 0);
        let began = std::time::Instant::now();
        (0..6).for_each(|n| stems.put(n, piece(song.clone(), rate, n, || true).unwrap()));
        println!("{:.2} s for each second", began.elapsed().as_secs_f64() / 28.0);
        let frames = 48_000 * 26;
        let mut wide = vec![0.0; frames * WIDE];
        stems.lay(&mut wide, 0);
        assert!(wide.chunks(WIDE).all(|f| f[8] == 1.0));
        // nothing jumps where two pieces meet
        let (long, _, _) = split::piece_frames(rate);
        for p in 0..3 {
            let step = |i: usize| (wide[i * WIDE + 2 + p * 2] - wide[(i - 1) * WIDE + 2 + p * 2]).abs();
            let most = |from: usize| (from..from + 4000).map(step).fold(0.0, f32::max);
            assert!(most(long - 2000) < 1.6 * most(long - 8000).max(most(long + 4000)), "part {p} jumps at the seam");
        }
        for p in 0..3 {
            let (mut off, mut all) = (0.0f32, 1e-9f32);
            for i in 0..frames {
                let (a, b) = (wide[i * WIDE + 2 + p * 2], at_once[p][i * 2]);
                off += (a - b) * (a - b);
                all += b * b;
            }
            println!("part {p}: {:.1} db", 10.0 * (off / all).log10());
            assert!(off < all * 0.05);
        }
    }

    fn keep(name: &str, sound: &[f32], rate: u32) {
        if let Ok(folder) = std::env::var("MOCHY_KEEP_MIX") {
            let bytes: Vec<u8> = sound.iter().flat_map(|s| s.to_le_bytes()).collect();
            let _ = std::fs::write(format!("{folder}/{name}-{rate}.f32"), bytes);
        }
    }

    #[test]
    fn two_songs_are_mixed_on_the_beat() {
        use crate::dj::hear::{tests::made_up, Listener};
        use crate::dj::plan::{plan, Wish};
        // files at different rates, neither being the speaker's
        let (a, b) = (wav(&made_up(44_100, 124.0, 110.0, 55.0, 0.0), 44_100), wav(&made_up(32_000, 128.0, 120.0, 55.0, 0.21), 32_000));
        let (ha, hb) = (listen(a.clone()).unwrap(), listen(b.clone()).unwrap());
        let mix = plan(&ha, &hb, &Wish { earliest: 40_000.0, swap: (44_000.0, 80_000.0), parts: true, wild: 0.3, tricks: true, urge: None, recent: Vec::new(), apart_from: None, likes: Default::default() });
        assert!(mix.matched, "{mix:?}");
        let rate = 48_000;
        let mut d = decoder(rate, a);
        d.obey(Command::Queue { buffer: b, gain: 1.0, duration: 0.0, mix: Some(Mixed { mix: mix.clone(), tone: (0.0, 0.0), trim: 0.0, parts: Default::default(), fine: Default::default() }) });
        let out = play(&mut d, 105.0);
        keep("matched", &out, rate);
        // the speaker is told the very frame the next song takes over, and where in it that is
        let swap = d.shared.switch_at.load(Ordering::Acquire) as f64 * 1000.0 / f64::from(rate);
        assert!((swap - mix.swap_at()).abs() < 1.0, "{swap} {}", mix.swap_at());
        assert_eq!(d.shared.switch_base.load(Ordering::Acquire), mix.in_cue as u64);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.05));
        // heard afresh, the beat never stumbles from one song through the mix into the other
        let mono: Vec<f32> = out.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5).collect();
        let step = f64::from(rate) / f64::from(hear::RATE);
        let low: Vec<f32> = (0..(mono.len() as f64 / step) as usize).map(|i| mono[(i as f64 * step) as usize]).collect();
        let again = |sound: &[f32]| {
            let mut listener = Listener::default();
            listener.feed(sound);
            listener.finish().unwrap()
        };
        let heard = again(&low);
        let beat = 60_000.0 / 124.0;
        let grid = |ms: f64| { let x = ms.rem_euclid(beat); x.min(beat - x) };
        let through: Vec<f64> = heard.beats.iter().copied().filter(|b| (mix.out_start - 4000.0..mix.swap_at() + 4000.0).contains(b)).collect();
        let worst = through.iter().map(|b| grid(*b)).fold(0.0, f64::max);
        println!("{:?} over {} beats, the beat is off by {worst:.1} ms at most over {} beats", mix.mv, mix.length, through.len());
        assert!(through.len() > 16 && worst < 25.0, "{worst} {through:?}");
        // and it eases back to its own tempo afterwards
        let late = again(&low[low.len() - hear::RATE as usize * 25..]).bpm.unwrap();
        assert!((late - 128.0).abs() < 0.5, "{late}");
        // where the song is by the end agrees with what the position is told
        let frames = d.current.as_ref().unwrap().frames;
        let after = (d.written - d.shared.switch_at.load(Ordering::Acquire)) as f64;
        let extra: i64 = d.shared.cuts.lock().unwrap().iter().filter(|(at, _)| *at > d.shared.switch_at.load(Ordering::Acquire)).map(|c| c.1).sum();
        assert!((mix.in_cue / 1000.0 * f64::from(rate) + after + extra as f64 - frames).abs() < 1200.0);
    }

    #[test]
    fn a_seamless_mix_never_swells_or_dips() {
        use crate::dj::hear::tests::made_up;
        use crate::dj::moves::Move;
        // different tempos, keys and loudness, meeting halfway
        let quiet: Vec<f32> = made_up(44_100, 130.0, 110.0, 58.27, 0.0).iter().map(|s| s * 0.6).collect();
        let (a, b) = (wav(&made_up(48_000, 120.0, 110.0, 55.0, 0.0), 48_000), wav(&quiet, 44_100));
        let (ours, theirs) = (500.0, 60_000.0 / 130.0);
        let mix = Mix { mv: Move::Seamless, length: 32.0, swap: 16.0, quick: false, out_start: ours * 64.0, out_beat: ours, in_cue: theirs * 64.0, in_beat: theirs, matched: true, part: 0.0, out_speed: (ours / theirs).sqrt() as f32, shift: -1, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() };
        let mut d = decoder(48_000, a);
        d.obey(Command::Queue { buffer: b, gain: 1.0, duration: 0.0, mix: Some(Mixed { mix, tone: (0.0, 0.0), trim: 4.4, parts: Default::default(), fine: Default::default() }) });
        let out = play(&mut d, 75.0);
        keep("seamless", &out, 48_000);
        let swap = d.shared.switch_at.load(Ordering::Acquire) as usize;
        let level = |from: usize| 10.0 * (out[from * 2..(from + 96_000) * 2].iter().map(|s| s * s).sum::<f32>() / 192_000.0).log10();
        let before = level(swap - 48_000 * 12);
        let through: Vec<f32> = (0..20).map(|i| level(swap - 48_000 * 10 + i * 48_000) - before).collect();
        assert!(through.iter().all(|v| v.abs() < 1.6), "{through:?}");
        // and by the end everything done to the next song has gone
        let now = d.current.as_ref().unwrap();
        assert!(d.blend.is_none() && (now.speed - 1.0).abs() < 0.03 && now.trim < 4.4, "{} {} {}", now.speed, now.pitch, now.trim);
    }

    // clicks where someone's hands put them, each song's at a pitch of its own so they can be told apart in the mix
    #[test]
    fn songs_played_by_hand_stay_together_beat_by_beat() {
        use crate::dj::plan::{plan, Wish};
        let played = |beat: f64, sway: f64, over: f64, hz: f64| {
            let beats: Vec<f64> = (0..240).map(|i| 200.0 + f64::from(i) * beat + sway * (f64::from(i) * std::f64::consts::TAU / over).sin()).collect();
            let mut sound = vec![0.0f32; (beats[239] * 44.1) as usize + 44_100];
            for (n, b) in beats.iter().enumerate() {
                let hard = if n % 4 == 0 { 0.7 } else { 0.4 };
                for i in 0..1300 {
                    let t = i as f64 / 44_100.0;
                    sound[(b * 44.1) as usize + i] += (hard * (std::f64::consts::TAU * hz * t).sin() * (-t * 160.0).exp()) as f32;
                }
            }
            let secs = (beats[239] / 1000.0) as usize;
            let heard = Heard { length_ms: beats[239] + 1000.0, ends_ms: beats[239], bpm: Some((60_000.0 / beat) as f32), sure: 0.9, bars: (0..240).step_by(4).collect(), sound: vec![crate::dj::hear::Beat { notes: [0.2; 12], power: [0.01; 3], hits: [1.0; 8] }; 240], energy: vec![0.7; secs], bass: vec![0.5; secs], vocal: vec![0.0; secs], voiced: true, bare: vec![false; secs], dance: 0.8, drive: 0.6, beats, ..Heard::default() };
            (wav(&sound, 44_100), heard)
        };
        let ((a, ha), (b, hb)) = (played(500.0, 60.0, 40.0, 900.0), played(484.0, 45.0, 28.0, 4200.0));
        let mix = plan(&ha, &hb, &Wish { earliest: 42_000.0, swap: (50_000.0, 85_000.0), parts: true, wild: 0.3, tricks: false, urge: None, recent: Vec::new(), apart_from: None, likes: Default::default() });
        assert!(mix.matched && mix.hold.is_none() && !mix.lean.is_empty(), "{mix:?}");
        let together = |mix: Mix| {
            let mut d = decoder(48_000, a.clone());
            d.obey(Command::Queue { buffer: b.clone(), gain: 1.0, duration: 0.0, mix: Some(Mixed { mix: mix.clone(), tone: (0.0, 0.0), trim: 0.0, parts: Default::default(), fine: Default::default() }) });
            while d.blend.is_none() {
                play(&mut d, 0.01);
            }
            let out = play(&mut d, f64::from(mix.length) * mix.out_beat / 1000.0 / f64::from(mix.out_speed));
            // how much of a pitch there is in every millisecond, and where it jumps up
            let hits = |hz: f32| {
                let level: Vec<f32> = out.chunks_exact(96).enumerate().map(|(n, c)| { let (mut x, mut y) = (0.0, 0.0); for (i, f) in c.chunks_exact(2).enumerate() { let w = std::f32::consts::TAU * hz * (n * 48 + i) as f32 / 48_000.0; x += f[0] * w.sin(); y += f[0] * w.cos(); } x.hypot(y) }).collect();
                (12..level.len()).filter(|i| level[*i] > 0.8 && level[*i] > 3.0 * level[i - 3] && level[i - 12..*i].iter().all(|l| *l < level[*i])).fold(Vec::<usize>::new(), |mut v, i| { if v.last().is_none_or(|l| i - l > 150) { v.push(i) }; v })
            };
            let (ours, theirs) = (hits(900.0), hits(4200.0));
            let off: Vec<usize> = theirs.iter().filter_map(|t| ours.iter().map(|o| o.abs_diff(*t)).min()).filter(|o| *o < 200).collect();
            println!("{} and {} hits, apart {off:?}", ours.len(), theirs.len());
            (off.len(), off.iter().copied().max().unwrap_or(999), off.iter().sum::<usize>() as f32 / off.len().max(1) as f32)
        };
        let followed = together(mix.clone());
        let counted = together(Mix { lean: Vec::new(), ..mix });
        assert!(followed.0 > 8 && followed.2 < 12.0 && counted.2 > followed.2 * 2.0, "{followed:?} {counted:?}");
    }

    // the lines it hears beside the ones that were really sung, or beside what the model that takes songs apart hears when nobody knows
    #[test]
    #[ignore = "needs a folder of songs in MOCHY_SUNG, with name.json beside those whose lines are known"]
    fn lines_beside_the_truth() {
        for path in std::fs::read_dir(std::env::var("MOCHY_SUNG").unwrap()).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e != "json" && e != "f32")) {
            let song = StreamBuffer::from_file(path.clone()).unwrap();
            let Some(heard) = listen(song.clone()).and_then(|h| listen_voice(song.clone(), &h)) else { continue };
            let truth: Vec<(f64, f64)> = match std::fs::read(path.with_extension("json")) {
                Ok(b) => serde_json::from_value(serde_json::from_slice::<serde_json::Value>(&b).unwrap()["lines"].clone()).unwrap(),
                Err(_) => apart(song.clone(), 44_100, 0.0, heard.length_ms, || true).unwrap().lines().iter().map(|l| (l.from, l.to)).collect(),
            };
            let near = |a: f64, b: &mut dyn Iterator<Item = f64>| b.map(|b| b - a).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(9e9);
            let ends: Vec<f64> = truth.iter().map(|t| near(t.1, &mut heard.lines.iter().map(|l| l.to))).collect();
            let starts: Vec<f64> = truth.iter().map(|t| near(t.0, &mut heard.lines.iter().map(|l| l.from))).collect();
            let within = |v: &[f64], ms: f64| v.iter().filter(|d| d.abs() <= ms).count();
            let mid = |v: &[f64]| { let mut v = v.to_vec(); v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(0.0) };
            println!("{:<16} {:?} {:?} real {:>3} heard {:>3} (lead {:>3}) starts within 0.15 s {:>3}, ends within 0.25 s {:>3}, off by {:>4.0} and {:>4.0} ms", path.file_stem().unwrap().to_string_lossy(), heard.bpm.map(|b| b.round()), crate::dj::lines::manner(&heard), truth.len(), heard.lines.len(), heard.lines.iter().filter(|l| l.lead > 0.45).count(), within(&starts, 150.0), within(&ends, 250.0), mid(&starts), mid(&ends));
            if std::env::var("MOCHY_MOMENTS").is_ok() { println!("T {}", serde_json::to_string(&truth).unwrap()); }
            if std::env::var("MOCHY_SHOW").is_ok() {
                println!("  real  {:?}\n  heard {:?}", truth.iter().map(|t| ((t.0 / 10.0).round() / 100.0, (t.1 / 10.0).round() / 100.0)).collect::<Vec<_>>(), heard.lines.iter().map(|l| (l.from / 1000.0, l.to / 1000.0, l.lead)).collect::<Vec<_>>());
            }
        }
    }

    // plans hand-overs out of sung songs the way the app does and says how many lines are cut, by the singers' own voices or the lines that are known
    #[test]
    #[ignore = "needs a folder of songs in MOCHY_SUNG, and more to go on with in MOCHY_DJ_SONGS, split by |"]
    fn lines_cut_by_hand_overs() {
        use crate::dj::plan::{plan, Urge, Wish};
        let read = |p: &std::path::Path| StreamBuffer::from_file(p.into()).unwrap();
        let folder = std::env::var("MOCHY_SUNG").unwrap();
        let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e != "json" && e != "f32")).collect();
        paths.sort();
        let sung = paths.len();
        paths.extend(std::env::var("MOCHY_DJ_SONGS").unwrap_or_default().split('|').filter(|s| !s.is_empty()).map(std::path::PathBuf::from));
        let songs: Vec<(String, Arc<StreamBuffer>, Heard)> = paths.iter().filter_map(|p| { let b = read(p); let name = p.file_stem()?.to_string_lossy().into_owned();
            // hearing them all takes ten minutes, so it's done once
            let kept = std::env::temp_dir().join(format!("sung-heard-{name}.json"));
            let h = std::fs::read(&kept).ok().and_then(|b| serde_json::from_slice(&b).ok()).or_else(|| { let h = listen(b.clone()).and_then(|h| listen_voice(b.clone(), &h))?; std::fs::write(&kept, serde_json::to_vec(&h).ok()?).ok()?; Some(h) })?;
            Some((name, b, h)) }).collect();
        let truth: Vec<Vec<(f64, f64)>> = songs.iter().zip(&paths).map(|((_, b, h), p)| match std::fs::read(p.with_extension("json")) {
            Ok(b) => serde_json::from_value(serde_json::from_slice::<serde_json::Value>(&b).unwrap()["lines"].clone()).unwrap(),
            // where nobody wrote the lines down, its own hearing of them has to do
            Err(_) if std::env::var("MOCHY_ONLY").is_ok() => songs.iter().find(|s| p.file_stem().is_some_and(|f| *f.to_string_lossy() == s.0)).map(|s| s.2.lines.iter().map(|l| (l.from, l.to)).collect()).unwrap_or_default(),
            Err(_) => apart(b.clone(), 44_100, 0.0, h.length_ms, || true).unwrap().lines().iter().map(|l| (l.from, l.to)).collect(),
        }).collect();
        for (name, tricks, urge, split) in [("blends", false, None, true), ("whole songs", false, None, false), ("drops", true, None, true), ("next button", false, Some(Urge::Next), false), ("drop button", false, Some(Urge::Drop), false)] {
            // one kind by itself, and with how many others each song is mixed
            if std::env::var("MOCHY_ONLY").is_ok_and(|only| only != name) { continue; }
            let others = std::env::var("MOCHY_OTHERS").ok().and_then(|n| n.parse().ok()).unwrap_or(3);
            let (mut mixes, mut ends, mut starts, mut both, mut waited) = (0, Vec::new(), Vec::new(), 0, 0.0);
            for (i, (_, ours, out)) in songs.iter().enumerate().take(sung) {
                for (j, (_, theirs, inc)) in songs.iter().enumerate().filter(|(j, _)| *j != i) {
                    // each song into three others, from two places in it
                    if (j + songs.len() - i) % songs.len() > others { continue; }
                    for from in [out.ends_ms * 0.35, out.ends_ms * 0.6] {
                        let swap = if urge.is_some() { (from + 1400.0, from + 22_000.0) } else { (from, (from + 40_000.0).min(out.ends_ms - 2000.0)) };
                        let wish = Wish { earliest: if urge.is_some() { from } else { from - 25_000.0 }, swap, parts: true, wild: 0.6, tricks, urge, recent: Vec::new(), apart_from: split.then_some(0.0), likes: Default::default() };
                        let mut mix = plan(out, inc, &wish);
                        waited += mix.swap_at() - from;
                        if mix.hands.is_some() {
                            let slots: [PartsSlot; 2] = Default::default();
                            ready_parts(&mix, &slots.each_ref().map(Arc::downgrade), [ours.clone(), theirs.clone()], 44_100);
                            let fine = settle(&mix, [slots[0].get().unwrap(), slots[1].get().unwrap()]).unwrap();
                            (mix.hands, mix.carry) = (Some(fine.hands), fine.carry);
                        }
                        let gone = |b: f32| {
                            if let Some((_, to)) = mix.spare { return if b < to + 0.2 { 1.0 } else { 0.0 }; }
                            mix.hands.map_or_else(|| { let k = mix.knobs(false, b); k.gain * k.mid * (1.0 - 0.75 * k.centre) }, |h| h.gains(false, b)[split::VOICE])
                        };
                        let here = |b: f32| mix.hands.map_or_else(|| if b < 0.0 { 0.0 } else { let k = mix.knobs(true, b); k.gain * k.mid * (1.0 - 0.75 * k.centre) }, |h| h.gains(true, b)[split::VOICE]);
                        let mine = |ms: f64| ((ms - mix.out_start) / mix.out_beat) as f32;
                        let other = |ms: f64| mix.swap + ((ms - mix.in_cue) / mix.in_beat) as f32;
                        mixes += 1;
                        // a line is cut when it's still heard and then isn't, a quarter second and more before its end
                        for (a, b) in &truth[i] {
                            if gone(mine(*a).max(0.0)) > 0.7 && gone(mine(*b - 250.0)) < 0.35 && *b - 250.0 > mix.out_start {
                                let at = (0..400).map(|n| a + (b - a) * f64::from(n) / 400.0).find(|t| *t > mix.out_start && gone(mine(*t)) < 0.5).unwrap_or(*b);
                                ends.push((b - at) as i32);
                                println!("  {} into {}: {:?} over {} at {:.1} s, a line {:.1} to {:.1} left at {:.1}, rude {:.2}", songs[i].0, songs[j].0, mix.mv, mix.length, mix.out_start / 1000.0, a / 1000.0, b / 1000.0, at / 1000.0, mix.rude);
                            }
                        }
                        for (a, b) in &truth[j] {
                            if here(other(*b)) > 0.7 && here(other(*a + 200.0)) < 0.35 && other(*b) > 0.0 && other(*a) < mix.length + 1.0 {
                                starts.push((*b - *a) as i32);
                            }
                        }
                        let sings = |t: &[(f64, f64)], ms: f64| t.iter().any(|(a, b)| (*a..*b).contains(&ms));
                        let together = (0..(mix.length + mix.carry) as usize * 4).filter(|q| { let b = *q as f32 / 4.0; sings(&truth[i], mix.out_start + f64::from(b) * mix.out_beat) && sings(&truth[j], mix.in_cue + f64::from(b - mix.swap) * mix.in_beat) && gone(b) * here(b) > 0.25 }).count();
                        both += usize::from(together > 4);
                    }
                }
            }
            println!("{name}: {mixes} mixes, {} lines cut {ends:?} ms, {} begun halfway, {both} with two singers for over a beat, {:.1} s to the change", ends.len(), starts.len(), waited / 1000.0 / f64::from(mixes));
        }
    }

    // everything from hearing two songs to playing one into the other, so a change anywhere that makes mixes worse is caught
    #[test]
    fn mixes_stay_as_good_as_they_are() {
        use crate::dj::hear::tests::made_up;
        use crate::dj::plan::{plan, tone, Wish};
        for (a, b, down) in [(124.0, 126.0, 110.0), (100.0, 97.0, 130.8)] {
            let songs = [wav(&made_up(44_100, a, 130.0, 110.0, 0.0), 44_100), wav(&made_up(44_100, b, 130.0, down, 0.0), 44_100)];
            let [ours, theirs] = songs.each_ref().map(|s| Heard { voiced: true, ..listen(s.clone()).unwrap() });
            let mix = plan(&ours, &theirs, &Wish { earliest: 40_000.0, swap: (55_000.0, 95_000.0), parts: true, wild: 0.4, tricks: false, urge: None, recent: Vec::new(), apart_from: None, likes: Default::default() });
            let judged = rehearse(&mix, tone(&theirs), 0.0, songs.clone(), [1.0; 2]).unwrap();
            println!("{a} into {b}: {:?} over {} beats, {judged:?} {:.2}", mix.mv, mix.length, judged.whole());
            assert!(mix.matched && judged.beat > 0.85 && judged.whole() > 0.8, "{judged:?} {mix:?}");
            // and the pair somebody trains the dj with really is two different ways, each a sound that can be played
            let wish = Wish { earliest: 10_000.0, swap: (45_000.0, 95_000.0), parts: true, wild: 0.6, tricks: false, urge: None, recent: Vec::new(), apart_from: None, likes: Default::default() };
            let two = crate::dj::plan::two_ways(&ours, &theirs, &wish).unwrap();
            assert!(crate::dj::known::apart(&two[0], &two[1]) > 0.5);
            for way in two {
                let (sound, length) = crate::audio::sample(&way, tone(&theirs), songs.clone(), [1.0; 2]).unwrap();
                let mut d = decoder(48_000, sound);
                let out = play(&mut d, length - 1.0);
                let loud = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
                assert!(length > 12.0 && loud(&out[..48_000]) < loud(&out[480_000..576_000]) && loud(&out[480_000..576_000]) > 0.02, "{length} {:?}", way.mv);
            }
        }
    }

    #[test]
    fn a_seek_lands_on_the_very_frame() {
        use crate::dj::hear::tests::made_up;
        let song = wav(&made_up(44_100, 124.0, 20.0, 55.0, 0.0), 44_100);
        let all = |from: f64| {
            let mut s = open(song.clone(), 48_000).unwrap();
            assert!(from == 0.0 || s.reach(&song, from));
            let mut out: Vec<f32> = Vec::new();
            while let Some(more) = s.next_stereo() {
                assert_eq!(s.at, (from * 48_000.0).round() as u64 + (out.len() + more.len()) as u64 / 2);
                out.extend(more);
            }
            out
        };
        let whole = all(0.0);
        for from in [0.3, 7.123_456, 12.0] {
            let at = (from * 48_000.0f64).round() as usize * 2;
            let off = all(from)[4800..96_000].iter().zip(&whole[at + 4800..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 2e-3, "{from}: {off}");
        }
    }

    // every kind of file youtube, a phone or a computer keeps, in a folder named by MOCHY_FORMATS
    #[test]
    #[ignore = "needs one song in many formats"]
    fn a_seek_lands_on_the_very_frame_in_every_format() {
        let mut off_by = Vec::new();
        for file in std::fs::read_dir(std::env::var("MOCHY_FORMATS").unwrap()).unwrap().flatten() {
            let song = StreamBuffer::from_file(file.path()).unwrap();
            let read = |from: f64, secs: usize| {
                let mut s = open(song.clone(), 48_000).unwrap();
                assert!(from == 0.0 || s.reach(&song, from));
                let mut out: Vec<f32> = Vec::new();
                while let Some(more) = s.next_stereo().filter(|_| out.len() < secs * 96_000) {
                    // where it says it is, frames left out by the file and all
                    let first = s.at as usize * 2 - more.len() - (from * 48_000.0).round() as usize * 2;
                    out.resize(first, 0.0);
                    out.extend(more);
                }
                out
            };
            let whole = read(0.0, 60);
            for from in [3.3, 20.0, 41.777] {
                let (at, part) = ((from * 48_000.0f64).round() as i64, read(from, 1));
                let gap = |lag: i64| (4800..14_400).map(|i| (part[i * 2] - whole[((at + i as i64 + lag) * 2) as usize]).powi(2)).sum::<f32>();
                if part.len() < 28_800 {
                    println!("{:?} at {from}: only {} frames", file.file_name(), part.len() / 2);
                    off_by.push(i64::MAX);
                    continue;
                }
                let best = (-3000..=3000).min_by(|a, b| gap(*a).total_cmp(&gap(*b))).unwrap();
                let loud = (4800..14_400).map(|i| part[i * 2].powi(2)).sum::<f32>();
                println!("{:?} at {from}: off by {best} frames, {:.0} db left there", file.file_name(), 10.0 * (gap(0) / loud).log10());
                println!("   {:?}", [-2, -1, 0, 1, 2].map(|l| 10.0 * (gap(l) / loud).log10()));
                off_by.push(best);
            }
        }
        assert!(off_by.iter().all(|o| o.abs() < 2));
    }

    // a whistle stands for the singer of both songs, through a mix with bent tempos and moved pitch
    #[test]
    fn the_singer_stays_out_through_a_mix() {
        use crate::dj::hear::tests::made_up;
        use crate::dj::moves::Move;
        let whistle = |rate: u32, n: usize| -> Vec<f32> { (0..n).map(|i| 0.08 * (std::f32::consts::TAU * 1700.0 * i as f32 / rate as f32).sin()).collect() };
        let made = |bpm: f64, base: f64| {
            let band = made_up(48_000, bpm, 50.0, base, 0.0);
            let voice = whistle(48_000, band.len());
            let song = wav(&band.iter().zip(&voice).map(|(b, v)| b * 0.8 + v).collect::<Vec<_>>(), 48_000);
            let stems = Stems::new(song.clone(), 50.0, 48_000, 0);
            let stereo: Vec<f32> = voice.iter().flat_map(|v| [*v, *v]).collect();
            let (long, _, _) = split::piece_frames(48_000);
            let lean = split::lean_frames(48_000);
            for n in 0..voice.len().div_ceil(long) {
                let (a, b) = ((n * long).saturating_sub(lean), ((n + 1) * long + lean).min(voice.len()));
                let part = stereo[a * 2..b * 2].to_vec();
                stems.put(n as u64, Parts::new(48_000, a as u64, &part, &[part.clone(), vec![0.0; part.len()], vec![0.0; part.len()]]));
            }
            (song, Arc::new(stems))
        };
        let ((a, sa), (b, sb)) = (made(120.0, 55.0), made(124.0, 58.27));
        let (ours, theirs) = (500.0, 60_000.0 / 124.0);
        let mix = Mix { mv: Move::Seamless, length: 16.0, swap: 8.0, quick: false, out_start: ours * 32.0, out_beat: ours, in_cue: theirs * 32.0, in_beat: theirs, matched: true, part: 0.0, out_speed: (ours / theirs).sqrt() as f32, shift: -1, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() };
        let run = |on: bool, singer: f32| {
            let mut d = decoder(48_000, a.clone());
            d.obey(Command::Queue { buffer: b.clone(), gain: 1.0, duration: 0.0, mix: Some(Mixed { mix: mix.clone(), tone: (1.5, -1.5), trim: 2.0, parts: Default::default(), fine: Default::default() }) });
            *d.shared.stems.lock().unwrap() = vec![sa.clone(), sb.clone()];
            d.shared.touch.turn(on);
            d.shared.touch.sing(singer);
            touched(&mut d, 40.0, Vec::new())
        };
        let (plain, on, gone) = (run(false, 1.0), run(true, 1.0), run(true, 0.0));
        let off = rms(plain.iter().zip(&on).map(|(a, b)| a - b));
        assert!(off < 0.002, "listening in changes the mix by {off}");
        // how much of the whistle is left in every second, near its own pitch since the second song's is moved for a while
        let whistled = |out: &[f32], sec: usize| {
            [1700.0f32, 1604.6].into_iter().map(|hz| {
                let (mut x, mut y) = (0.0f32, 0.0f32);
                for i in sec * 48_000..(sec + 1) * 48_000 {
                    let w = std::f32::consts::TAU * hz * (i % 480_000) as f32 / 48_000.0;
                    x += out[i * 2] * w.sin();
                    y += out[i * 2] * w.cos();
                }
                x.hypot(y) / 24_000.0
            }).fold(0.0, f32::max)
        };
        let most = (2..38).map(|s| whistled(&gone, s)).fold(0.0, f32::max);
        assert!(whistled(&plain, 5) > 0.07 && most < 0.012, "still whistling {most}: {:?}", (2..38).map(|s| (whistled(&gone, s) * 1000.0) as i32).collect::<Vec<_>>());
    }

    #[test]
    fn parts_turned_all_the_way_up_are_the_song() {
        use crate::dj::hear::tests::made_up;
        use crate::dj::hands::Hands;
        use crate::dj::moves::Move;
        let (a, b) = (wav(&made_up(48_000, 125.0, 60.0, 55.0, 0.0), 48_000), wav(&made_up(44_100, 125.0, 70.0, 55.0, 0.0), 44_100));
        let mix = Mix { mv: Move::Seamless, length: 16.0, swap: 8.0, quick: false, out_start: 24_000.0, out_beat: 480.0, in_cue: 26_880.0, in_beat: 480.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: Some(Hands::locked(16.0, 8.0, crate::dj::hands::Turn { leaves: (7.5, 9.5), comes: (8.5, 9.5), cost: 0.0, cut: false })), bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() };
        let parts: [PartsSlot; 2] = Default::default();
        ready_parts(&mix, &parts.each_ref().map(Arc::downgrade), [a.clone(), b.clone()], 48_000);
        assert!(parts.iter().all(|p| p.get().is_some()));
        // what plays is left alone before the first part moves
        let turned = Turned { parts: parts[0].clone(), how: How::Mixed { mix: mix.clone(), incoming: false } };
        let plain = [0.3f32; 256];
        let mut sound = plain;
        turned.run(&mut sound, 48_000 * 23, 48_000);
        assert_eq!(sound, plain);
        let mut d = decoder(48_000, a);
        d.obey(Command::Queue { buffer: b, gain: 1.0, duration: 0.0, mix: Some(Mixed { mix, tone: (0.0, 0.0), trim: 0.0, parts, fine: Default::default() }) });
        let out = play(&mut d, 46.0);
        keep("parts", &out, 48_000);
        let level = |secs: usize| 10.0 * (out[secs * 96_000..(secs + 2) * 96_000].iter().map(|s| s * s).sum::<f32>() / 192_000.0).log10();
        assert!((22..36).all(|s| (level(s) - level(20)).abs() < 2.5), "{:?}", (20..38).map(level).collect::<Vec<_>>());
        assert!(d.blend.is_none() && d.current.as_ref().unwrap().turned.is_none());
    }

    #[test]
    fn a_line_laid_over_a_song_keeps_to_its_beat() {
        use crate::dj::hear::tests::made_up;
        let song = wav(&made_up(48_000, 125.0, 60.0, 55.0, 0.0), 48_000);
        let plain = play(&mut decoder(48_000, song.clone()), 30.0);
        let parts: PartsSlot = Default::default();
        // drums of a song a little slower, for two bars twice
        let other = wav(&made_up(44_100, 120.0, 60.0, 55.0, 0.0), 44_100);
        let extra = Extra { kind: Kind::Drums, at: 19_200.0, beat: 480.0, from: 20_000.0, from_beat: 500.0, beats: 8, times: 2, shift: 0 };
        let over = make_over(other, &extra, 48_000, 0.0, None, Arc::downgrade(&parts)).unwrap();
        assert_eq!(over.sound.len() / 2, 48_000 * 480 / 1000 * 16);
        let mut d = decoder(48_000, song);
        d.obey(Command::Over(over));
        let out = play(&mut d, 30.0);
        keep("over", &out, 48_000);
        let apart = |from: f64, to: f64| ((from * 48_000.0) as usize..(to * 48_000.0) as usize).map(|i| (out[i * 2] - plain[i * 2]).abs()).fold(0.0, f32::max);
        assert!(apart(1.0, 19.1) < 1e-3 && apart(27.0, 29.0) < 1e-3 && apart(21.5, 25.0) > 0.02, "{} {} {}", apart(1.0, 19.1), apart(27.0, 29.0), apart(21.5, 25.0));
        assert!(d.overs.is_empty());
        // the mix it was for being called off takes it away before it's heard
        d.overs.push(Over { at: 48_000.0 * 40.0, sound: vec![0.5; 9600], until: Arc::downgrade(&parts), own: false });
        drop(parts);
        play(&mut d, 0.1);
        assert!(d.overs.is_empty());
    }

    // a song whose singer is one steady note over the made-up band, with the parts known exactly, so no model is needed
    fn sung(lines: &[(f64, f64)], secs: f64) -> (Vec<f32>, Vec<f32>) {
        let mut band = crate::dj::hear::tests::made_up(48_000, 125.0, secs, 55.0, 0.0);
        band.iter_mut().for_each(|v| *v *= 0.4);
        let voice = (0..band.len()).map(|i| { let t = i as f64 / 48_000.0; let on = lines.iter().map(|(a, b)| ((t - a).min(b - t) / 0.02).clamp(0.0, 1.0)).fold(0.0, f64::max); (on * 0.25 * (std::f64::consts::TAU * 1234.0 * t).sin()) as f32 }).collect();
        (band, voice)
    }

    fn singer(song: &Arc<StreamBuffer>, voice: &[f32], (from, to): (f64, f64), back: bool, until: Weak<OnceLock<Parts>>) -> Singer {
        let small = |v: f32| (v * 16_384.0) as i16;
        let parts = Parts { rate: 48_000, from: 0, sound: voice.iter().map(|v| [small(*v), small(*v), 0, 0, 0, 0]).collect(), loud: Vec::new() };
        let frame = |s: f64| (s * 48_000.0) as u64;
        let (from, to) = (frame(from), frame(to));
        let sound = (from..to).flat_map(|n| { let v = voice[n as usize] * (1.0 - in_band(n, from, to, back, 48_000)); [v, v] }).collect();
        Singer { song: song.clone(), parts, from, to, back, over: Over { at: from as f64, sound, until, own: true } }
    }

    // how loud the singer's note is over a tenth of a second
    fn note(out: &[f32], at: f64) -> f32 {
        let from = (at * 48_000.0) as usize;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for i in 0..4800 {
            let (sin, cos) = (std::f32::consts::TAU * 1234.0 * i as f32 / 48_000.0).sin_cos();
            (re, im) = (re + out[(from + i) * 2] * cos, im + out[(from + i) * 2] * sin);
        }
        (re * re + im * im).sqrt() / 2400.0
    }

    #[test]
    fn the_singer_sings_on_whatever_is_done_to_the_band() {
        let (band, voice) = sung(&[(18.0, 27.3)], 60.0);
        let whole: Vec<f32> = band.iter().zip(&voice).map(|(a, b)| a + b).collect();
        let song = wav(&whole, 48_000);
        let token = PartsSlot::default();
        // sixteen beats of build up, the singer beside it
        let mut d = decoder(48_000, song.clone());
        d.obey(Command::Singer(singer(&song, &voice, (19.2, 26.88), true, Arc::downgrade(&token))));
        d.obey(Command::BuildUp { at: 19_200.0, beat: 480.0, bar: 4.0, softly: false });
        let out = play(&mut d, 50.0);
        let mut worst = 0.0f32;
        for i in 0..85 {
            let at = 18.2 + f64::from(i) * 0.1;
            worst = worst.max((note(&out, at) / 0.25 - 1.0).abs());
        }
        assert!(worst < 0.12, "the voice is off by {worst}");
        // and the band really was wound up, and is itself again after
        let off = |at: f64| { let from = (at * 48_000.0) as usize; (0..9600).map(|i| (out[(from + i) * 2] - whole[from + i]).abs()).fold(0.0, f32::max) };
        assert!(off(25.6) > 0.05 && off(10.0) < 1e-3 && off(45.0) < 1e-3 && d.current.as_ref().unwrap().turned.is_none(), "{} {} {}", off(25.6), off(10.0), off(45.0));
        // called off before it begins, the singer is simply in the song
        let mut d = decoder(48_000, song.clone());
        d.obey(Command::Singer(singer(&song, &voice, (19.2, 26.88), true, Arc::downgrade(&token))));
        play(&mut d, 1.0);
        drop(token);
        let out = play(&mut d, 30.0);
        assert!((0..80).all(|i| (note(&out, 17.3 + f64::from(i) * 0.1) / 0.25 - 1.0).abs() < 0.05 || i < 2));
    }

    #[test]
    fn a_line_is_finished_over_the_drop() {
        use crate::dj::moves::Move;
        let (band, voice) = sung(&[(18.0, 24.0)], 60.0);
        let whole: Vec<f32> = band.iter().zip(&voice).map(|(a, b)| a + b).collect();
        let (a, b) = (wav(&whole, 48_000), wav(&crate::dj::hear::tests::made_up(48_000, 125.0, 70.0, 55.0, 0.0), 48_000));
        // the drop lands at 23.04, almost a second before the last word is over
        let mix = Mix { mv: Move::LoopRoll, length: 8.0, swap: 8.0, quick: false, out_start: 19_200.0, out_beat: 480.0, in_cue: 26_880.0, in_beat: 480.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0, lean: Vec::new(), carry: 2.6, spare: Some((0.0, 10.0)), rude: 0.0, hush: None, sung: Default::default() };
        let parts: [PartsSlot; 2] = Default::default();
        let mut d = decoder(48_000, a.clone());
        d.obey(Command::Singer(singer(&a, &voice, (19.2, 24.05), false, Arc::downgrade(&parts[0]))));
        d.obey(Command::Queue { buffer: b.clone(), gain: 1.0, duration: 0.0, mix: Some(Mixed { mix, tone: (0.0, 0.0), trim: 0.0, parts, fine: Default::default() }) });
        let out = play(&mut d, 45.0);
        assert!((0..56).all(|i| (note(&out, 18.2 + f64::from(i) * 0.1) / 0.25 - 1.0).abs() < 0.25), "{:?}", (0..64).map(|i| (note(&out, 18.2 + f64::from(i) * 0.1) * 400.0).round() as i32).collect::<Vec<_>>());
        assert!(note(&out, 24.4) < 0.03 && d.blend.is_none() && Arc::ptr_eq(&d.current.as_ref().unwrap().buffer, &b) && d.overs.is_empty());
    }

    #[test]
    fn the_exact_lines_move_the_change_and_a_cut_one_rings() {
        use crate::dj::moves::Move;
        let small = |v: f32| (v * 16_384.0) as i16;
        let stretch = |lines: &[(f64, f64)]| { let (band, voice) = sung(lines, 40.0); let whole: Vec<f32> = band.iter().zip(&voice).map(|(a, b)| a + b).collect(); (Parts { rate: 48_000, from: 0, sound: voice.iter().zip(&band).map(|(v, b)| [small(*v), small(*v), small(*b), small(*b), 0, 0]).collect(), loud: Vec::new() }, whole) };
        let line = |from: f64, to: f64| Line { from, to, lead: 1.0, ..Line::default() };
        let mix = Mix { mv: Move::Seamless, length: 32.0, swap: 16.0, quick: false, out_start: 9_600.0, out_beat: 480.0, in_cue: 17_280.0, in_beat: 480.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: Some(crate::dj::hands::Hands::locked(32.0, 16.0, crate::dj::hands::Turn { leaves: (14.0, 15.0), comes: (14.0, 15.0), cost: 0.0, cut: false })), bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: [vec![line(8_000.0, 16_500.0)], vec![line(24_000.0, 33_000.0)]] };
        // it was thought to end at 16.5 and really goes on until 17.9
        let ((ours, _), (theirs, _)) = (stretch(&[(8.0, 17.9)]), stretch(&[(20.0, 33.0)]));
        let fine = settle(&mix, [&ours, &theirs]).unwrap();
        let end = 9.6 + f64::from(fine.hands.sung_until()) * 0.48;
        assert!(!fine.cut && (17.9..18.35).contains(&end), "{end}");
        assert!(fine.hands.gains(true, (20.05 - 9.6) / 0.48)[split::VOICE] > 0.95, "the next singer is there for the first word");
        // a sung line leaves a breath of itself behind, and a spoken one nothing
        let token = PartsSlot::default();
        let loud = |r: &Over| r.sound.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        let mut fine = fine;
        fine.lines[0].2.iter_mut().for_each(|l| l.notes = [0.9, 0.3, 0.3, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let faint = loud(&ring_out(&mix, &fine, &ours, 48_000, 1.0, Arc::downgrade(&token)).unwrap());
        fine.lines[0].2.iter_mut().for_each(|l| l.notes = [0.28; 12]);
        assert!(faint > 0.01 && ring_out(&mix, &fine, &ours, 48_000, 1.0, Arc::downgrade(&token)).is_none());
        // nobody breathes, so what has to be cut is rung out
        let (ours, _) = stretch(&[(2.0, 39.0)]);
        let fine = settle(&mix, [&ours, &theirs]).unwrap();
        assert!(fine.cut);
        let ring = ring_out(&mix, &fine, &ours, 48_000, 1.0, Arc::downgrade(&token)).unwrap();
        assert!(loud(&ring) > 0.08 && loud(&ring) > faint * 2.0 && ring.sound.iter().rev().take(200).all(|v| v.abs() < 0.02));
    }

    #[test]
    fn a_build_up_lets_go_into_the_same_song() {
        use crate::dj::hear::tests::made_up;
        let song = made_up(48_000, 125.0, 60.0, 55.0, 0.0);
        let mut d = decoder(48_000, wav(&song, 48_000));
        d.obey(Command::BuildUp { at: 480.0 * 40.0, beat: 480.0, bar: 4.0, softly: false });
        let out = play(&mut d, 60.0);
        keep("build", &out, 48_000);
        // before it and well after it the song is exactly itself, at the same moment
        for at in [10.0, 45.0] {
            let from = (at * 48_000.0) as usize;
            let off = (0..4800).map(|i| (out[(from + i) * 2] - song[from + i]).abs()).fold(0.0, f32::max);
            assert!(off < 0.001, "at {at}: {off}");
        }
        assert!((out.len() / 2).abs_diff(song.len()) < 100);
    }

    #[test]
    fn a_jump_during_a_mix_stays_in_the_song_on_screen() {
        use crate::dj::hear::tests::made_up;
        use crate::dj::moves::Move;
        let songs = || (wav(&made_up(48_000, 125.0, 60.0, 55.0, 0.0), 48_000), wav(&made_up(48_000, 125.0, 70.0, 55.0, 0.0), 48_000));
        let mix = Mix { mv: Move::BassSwap, length: 16.0, swap: 8.0, quick: false, out_start: 9_600.0, out_beat: 480.0, in_cue: 19_200.0, in_beat: 480.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() };
        for (until, next_is_on) in [(11.0, false), (15.0, true)] {
            let (a, b) = songs();
            let mut d = decoder(48_000, a.clone());
            d.obey(Command::Queue { buffer: b.clone(), gain: 1.0, duration: 0.0, mix: Some(Mixed { mix: mix.clone(), tone: (0.0, 0.0), trim: 0.0, parts: Default::default(), fine: Default::default() }) });
            play(&mut d, until);
            assert!(d.blend.is_some());
            d.obey(Command::Seek(2.0, None));
            let on = &d.current.as_ref().unwrap().buffer;
            assert!(Arc::ptr_eq(on, if next_is_on { &b } else { &a }) && d.blend.is_none());
            // before the hand-over the mix is still to come, after it there's nothing waiting
            assert_eq!(d.queued.is_some(), !next_is_on);
            assert!(!play(&mut d, 1.0).is_empty());
        }
    }

    // what's heard in real files, their paths split by | in MOCHY_DJ_SONGS
    #[test]
    #[ignore = "needs songs"]
    fn what_real_songs_are() {
        for path in std::env::var("MOCHY_DJ_SONGS").unwrap().split('|') {
            let buffer = StreamBuffer::from_file(path.into()).unwrap();
            let Some(h) = listen(buffer.clone()) else { continue };
            if let Ok(folder) = std::env::var("MOCHY_HEARD_OUT") {
                std::fs::write(format!("{folder}/{}.json", path.rsplit('/').next().unwrap()), serde_json::to_vec(&h).unwrap()).unwrap();
            }
            let guess = h.vocal.iter().filter(|v| **v > 0.4).count();
            let h = if std::env::var("VOICE").is_ok() { listen_voice(buffer, &h).unwrap() } else { h };
            let row = |v: &[bool]| v.iter().map(|b| if *b { '#' } else { '.' }).collect::<String>();
            println!("{}\n  {:?} bpm sure {:.2}, in {}, music {:.0}-{:.0} of {:.0} s, sung {} s, first guess {guess}", path.rsplit('/').next().unwrap(), h.bpm, h.sure, h.meter(), h.starts_ms / 1000.0, h.ends_ms / 1000.0, h.length_ms / 1000.0, h.vocal.iter().filter(|v| **v > 0.4).count());
            if std::env::var("VOICE").is_ok() {
                println!("  voice {}\n  bare  {}", h.vocal.iter().map(|v| char::from(b'0' + (v * 9.0) as u8)).collect::<String>(), row(&h.bare));
            }
        }
    }

    // one real singer over other real songs, kept to measure: the guest's path first, then the others
    #[test]
    #[ignore = "needs songs, their paths split by | in MOCHY_DJ_SONGS, and a folder in MOCHY_KEEP_MIX"]
    fn a_mashup_from_real_songs() {
        let songs: Vec<_> = std::env::var("MOCHY_DJ_SONGS").unwrap().split('|').map(|p| (p.rsplit('/').next().unwrap().to_string(), StreamBuffer::from_file(p.into()).unwrap())).collect();
        let heard = |b: &Arc<StreamBuffer>| { let h = listen(b.clone()).unwrap(); listen_voice(b.clone(), &h).unwrap() };
        let guest = heard(&songs[0].1);
        println!("guest {:?} in {:?}, sung {} s", guest.bpm, guest.key, guest.vocal.iter().filter(|v| **v > 0.45).count());
        for (name, song) in &songs[1..] {
            let ours = heard(song);
            let found = crate::dj::extras::mashup(&ours, &guest, 20_000.0, ours.ends_ms - 15_000.0);
            println!("{name} {:?} {:?} locks {}: {found:?}", ours.bpm, ours.key, crate::dj::plan::locks(&ours, &guest));
            let Some(extra) = found else { continue };
            let until = Arc::new(OnceLock::new());
            let level = -guest.loud_db - 13.0;
            let over = make_over(songs[0].1.clone(), &extra, 48_000, level, Some((song.clone(), 1.0, None)), Arc::downgrade(&until)).unwrap();
            let mut d = decoder(48_000, song.clone());
            d.obey(Command::Load { buffer: song.clone(), gain: 1.0, duration: 0.0, position: (extra.at - 8000.0) / 1000.0, generation: 1 });
            let plain = play(&mut d, 8.0 + extra.beats as f64 * extra.beat / 1000.0 + 4.0);
            let mut d = decoder(48_000, song.clone());
            d.obey(Command::Load { buffer: song.clone(), gain: 1.0, duration: 0.0, position: (extra.at - 8000.0) / 1000.0, generation: 1 });
            d.obey(Command::Over(over));
            let mashed = play(&mut d, 8.0 + extra.beats as f64 * extra.beat / 1000.0 + 4.0);
            keep(&format!("{name}-plain"), &plain, 48_000);
            keep(&format!("{name}-mashed"), &mashed, 48_000);
        }
    }

    // whole sets from real files the way the app would play them, kept to listen to and measure
    #[test]
    #[ignore = "needs songs, their paths split by | in MOCHY_DJ_SONGS, and a folder in MOCHY_KEEP_MIX"]
    fn a_set_from_real_songs() {
        use crate::dj::plan::{arc, choose, tone, Wish};
        let paths: Vec<String> = std::env::var("MOCHY_DJ_SONGS").unwrap().split('|').map(String::from).collect();
        let tricks = std::env::var("MOCHY_DJ_TRICKS").is_ok();
        let songs: Vec<_> = paths.iter().map(|p| StreamBuffer::from_file(p.into()).unwrap()).collect();
        let heard: Vec<Arc<Heard>> = songs.iter().map(|s| { let h = listen(s.clone()).unwrap(); Arc::new(if std::env::var("VOICE").is_ok() { listen_voice(s.clone(), &h).unwrap() } else { h }) }).collect();
        let mut d = decoder(48_000, songs[0].clone());
        // evened out by their own loudness first, as the player does
        let gain = |h: &Heard| 10f32.powf((-17.0 - h.loud_db).clamp(-12.0, 9.0) / 20.0);
        d.obey(Command::Load { buffer: songs[0].clone(), gain: gain(&heard[0]), duration: 0.0, position: 0.0, generation: 1 });
        let (mut out, mut landed, mut recent) = (Vec::new(), 0.0f64, Vec::new());
        let (mut now, mut left, mut played) = (0usize, (1..songs.len()).collect::<Vec<_>>(), 0.0f64);
        while left.len() > songs.len() / 3 {
            let a = &heard[now];
            let from = (landed + 62_000.0).min(a.ends_ms - 9000.0);
            let soonest = (from - 55_000.0).max(landed) + 1300.0;
            let wish = Wish { earliest: soonest, swap: (from, (landed + 114_000.0).max(from + 8000.0).min(a.ends_ms - 1000.0)), parts: true, wild: 0.6, tricks, urge: None, recent: recent.clone(), apart_from: std::env::var("MOCHY_DJ_WHOLE").is_err().then_some(0.0), likes: Default::default() };
            let energy = arc((played / 3_600_000.0) as f32, 0.6, &[]);
            let t = std::time::Instant::now();
            let pool: Vec<(Arc<Heard>, f32)> = left.iter().take(8).map(|i| (heard[*i].clone(), 0.0)).collect();
            let (at, mix) = choose(a, &pool, energy, &wish).unwrap();
            let next = left[at];
            let b = &heard[next];
            let took = t.elapsed().as_millis();
            let level = mix.level + 20.0 * (gain(a) / gain(b)).log10();
            played += mix.swap_at() - landed;
            println!("JUDGED {:?}", rehearse(&mix, tone(b), level.clamp(-6.0, 6.0), [songs[now].clone(), songs[next].clone()], [gain(a), gain(b)]).map(|j| (j, j.whole())));
            println!("MIX {}", serde_json::json!({"out": paths[now], "inc": paths[next], "mv": format!("{:?}", mix.mv), "length": mix.length, "swap": mix.swap, "out_start": mix.out_start, "out_beat": mix.out_beat, "in_cue": mix.in_cue, "in_beat": mix.in_beat, "matched": mix.matched, "part": mix.part, "shift": mix.shift, "eased": mix.out_speed, "hold": mix.hold, "hands": format!("{:?}", mix.hands), "ride": mix.ride, "level": mix.level, "bpm": [a.bpm, b.bpm], "sure": [a.sure, b.sure], "took": took, "stay": mix.swap_at() - landed, "knobs": (0..=(mix.length as usize + 8)).map(|q| { let (x, y) = (crate::dj::plan::heard_of(&mix, false, q as f32), crate::dj::plan::heard_of(&mix, true, q as f32)); [x[1], y[1]] }).collect::<Vec<_>>()}));
            (landed, recent) = (mix.in_cue, [recent, vec![mix.mv]].concat());
            let parts: [PartsSlot; 2] = Default::default();
            if mix.hands.is_some() {
                ready_parts(&mix, &parts.each_ref().map(Arc::downgrade), [songs[now].clone(), songs[next].clone()], 48_000);
            }
            d.obey(Command::Queue { buffer: songs[next].clone(), gain: gain(b), duration: 0.0, mix: Some(Mixed { mix, tone: tone(b), trim: level.clamp(-6.0, 6.0), parts, fine: Default::default() }) });
            while d.queued.is_some() || d.blend.as_ref().is_some_and(|b| !b.marked) {
                let part = play(&mut d, 0.01);
                assert!(!part.is_empty());
                out.extend(part);
            }
            println!("AT {}", d.shared.switch_at.load(Ordering::Acquire) as f64 / 48_000.0);
            left.retain(|i| *i != next);
            now = next;
        }
        out.extend(play(&mut d, 30.0));
        keep(&std::env::var("MOCHY_SET").unwrap_or("set".into()), &out, 48_000);
    }
}
