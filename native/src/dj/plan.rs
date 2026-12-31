// what a dj decides, which song comes next, the part of it worth playing and the one hand-over that suits the two best (from the phone's CrossmixPlanner.kt, which only ever mixes ends into beginnings)

use super::hands::{Hands, Sung, Turn};
use super::hear::{key_steps, Beat, Grid, Heard};
use super::known::Blends;
use super::lines::{in_tune, manner, Line, Manner};
use super::moves::{ramp, smooth, Deck, Knobs, Move, Use, PICKED};
use super::split::VOICE;
use std::sync::Arc;

// the next song may be bent this far to meet the beat, a little over one note's worth of tempo
const MOST_BEND: f64 = 0.08;
// and this far when both songs meet each other halfway
const SHARED_BEND: f64 = 0.16;
// score lost for every beat of two voices clearly heard at once, enough to outweigh any move
const CLASH: f32 = 0.35;
const LONGEST: f64 = 16_000.0;
const LONGEST_CALM: f64 = 24_000.0;
const LONGEST_LOOSE: f64 = 8_500.0;
// a hand-over nobody should notice takes its time
const LONGEST_SEAMLESS: f64 = 34_000.0;

// how many of the likeliest pairings are laid over each other beat by beat, and how many songs get that far
const TRIED: usize = 320;
const SONGS_TRIED: usize = 6;
// how many ways to do the same hand-over are kept, to be tried out before one is picked
const VERSIONS: usize = 3;
// how much a hand-over that sounds right counts beside the song simply being a good one to follow with
const MEETING: f32 = 0.8;

// one hand-over, counted in this song's beats from the moment it begins, all times in milliseconds of each song's own
#[derive(Clone, Debug)]
pub struct Mix {
    pub mv: Move,
    pub length: f32,
    pub swap: f32,
    pub quick: bool,
    pub out_start: f64,
    pub out_beat: f64,
    // where the next song is when it takes over, on the swap
    pub in_cue: f64,
    // how much of the next song goes by in one of this one's beats
    pub in_beat: f64,
    pub matched: bool,
    // how far the two voices are kept apart
    pub part: f32,
    // the tempo this song has eased to by the time the move begins, so each is bent only half the way
    pub out_speed: f32,
    // semitones the next song is moved by to share this one's key, eased away once it's alone
    pub shift: i8,
    // this song goes round a few beats of itself instead of playing on: the beat that starts and how many
    pub hold: Option<(f32, f32)>,
    // db the two are brought up or down together on each beat, so the whole keeps one level
    pub ride: Vec<f32>,
    // how much louder this song is than the next one where they meet, in db
    pub level: f32,
    // the voice, drums, bass and the rest each going over at their own moment, once both songs have been taken apart
    pub hands: Option<Hands>,
    // beats in a bar of this song
    pub bar: f64,
    // how far off its even beat the next song has to be at each of this one's beats to fall on the drums, in milliseconds of its own, empty when both keep perfect time
    pub lean: Vec<f32>,
    // how many beats this song's singer goes on for past the end, over nothing but the next song
    pub carry: f32,
    // the beats of a drop this song's singer is kept out of whatever is done to the band, once it has been taken apart
    pub spare: Option<(f32, f32)>,
    // what the singing loses by it, 0 for nothing at all
    pub rude: f32,
    // when whole songs are blended and both sing, the beat this song's singer is out of the way by and the one the next one's is let in on
    pub hush: Option<(f32, f32)>,
    // the lines around it in this song and the next, in milliseconds of each
    pub sung: [Vec<Line>; 2],
}

impl Mix {
    // how fast the next song runs while the two are together
    pub fn speed(&self) -> f32 {
        if self.matched { (self.in_beat / self.out_beat) as f32 } else { 1.0 }
    }

    pub fn pitch(&self) -> f32 {
        2f32.powf(f32::from(self.shift) / 12.0)
    }

    pub fn swap_at(&self) -> f64 {
        self.out_start + f64::from(self.swap) * self.out_beat
    }

    // the same hand-over for songs that couldn't be taken apart in time
    pub fn whole(&self) -> Self {
        // the voices were going to be kept apart by their parts, so now it's done by stepping one back
        Self { part: if self.hands.is_some() { 0.6 } else { self.part }, hands: None, carry: 0.0, spare: None, ride: Vec::new(), hush: None, ..self.clone() }.hushed()
    }

    // finds when that has to be from the lines both sing
    fn hushed(mut self) -> Self {
        self.hush = None;
        if self.hands.is_some() || self.mv.drops() {
            return self;
        }
        let lead = |all: Vec<Sung>| all.into_iter().filter(|l| l.lead > 0.45).collect::<Vec<_>>();
        let [ours, theirs] = sung(&self, &self.sung, None).map(lead);
        let beats = || (0..=self.length as usize).map(|b| b as f32);
        let sings = |all: &[Sung], b: f32| all.iter().any(|l| l.from < b + 1.0 && l.to > b);
        let meet = beats().any(|b| sings(&ours, b) && sings(&theirs, b) && clarity(&self.knobs(false, b)) * clarity(&self.knobs(true, b)) > 0.08);
        let gone = beats().find(|b| clarity(&self.knobs(false, *b)) < 0.4).unwrap_or(self.length);
        // the same choice as for songs in parts: the line that's on is finished and the next singer waits for one of their own
        let turn = Turn::between(&ours, &theirs, gone, 0.0, self.out_beat as f32);
        self.hush = meet.then_some((turn.leaves.1, turn.comes.1));
        self
    }

    // how much of each singer is heard at a beat, this song's and the next one's
    pub fn singers(&self, beat: f32) -> [f32; 2] {
        if let Some(h) = &self.hands {
            return [h.gains(false, beat)[super::split::VOICE], h.gains(true, beat)[super::split::VOICE]];
        }
        let after = f32::from(u8::from(beat >= self.length));
        match self.spare {
            Some((_, until)) => [f32::from(u8::from(beat < until)), after],
            None if self.mv.drops() => [1.0 - after, after],
            None => [clarity(&self.knobs(false, beat)), clarity(&self.knobs(true, beat))],
        }
    }

    pub fn knobs(&self, incoming: bool, beat: f32) -> Knobs {
        if self.hands.is_some() {
            // the parts do the work before the knobs are reached, which only see to it that nothing is left at the end
            let mut k = Knobs::default();
            if !incoming {
                k.gain = 1.0 - ramp(beat, self.length + self.carry - 0.5, self.length + self.carry);
                if !self.matched {
                    // only enough of a room to carry the last chord over the gap, any more is louder than the song
                    k.reverb = 0.07 * smooth(ramp(beat, self.swap * 0.5, self.swap)) * k.gain;
                    k.reverb_size = 0.9;
                }
            }
            return k;
        }
        let mut k = self.mv.knobs(incoming, beat, self.length, self.swap, self.quick);
        Move::part_voices(incoming, beat, self.length, self.swap, self.part, &mut k);
        if let Some((leaves, comes)) = self.hush {
            // a voice is in the middle of the picture and of the sound, so that's what goes
            let gone = if incoming { 1.0 - smooth(ramp(beat, comes - 0.4, comes)) } else { smooth(ramp(beat, leaves - 0.5, leaves + 0.1)) };
            k.centre = k.centre.max(gone);
            k.mid *= 1.0 - 0.75 * gone;
        }
        if let Some((from, beats)) = self.hold.filter(|h| !incoming && beat >= h.0) {
            k.deck = Deck::Hold(beats, from);
        }
        k
    }

    // the beat of this song that's really heard, which goes round while a loop is held
    fn out_at(&self, beat: f32) -> f32 {
        match self.hold {
            Some((from, beats)) if beat >= from => from + (beat - from).rem_euclid(beats),
            _ => beat,
        }
    }

    pub fn leaning(&self, beat: f64) -> f64 {
        let at = |i: usize| f64::from(self.lean.get(i).or(self.lean.last()).copied().unwrap_or(0.0));
        let beat = beat.max(0.0);
        at(beat as usize) + (at(beat as usize + 1) - at(beat as usize)) * beat.fract()
    }

    // how much both are turned up together at a beat
    pub fn riding(&self, beat: f32) -> f32 {
        let at = |i: usize| self.ride.get(i).copied().unwrap_or(0.0);
        let beat = beat.max(0.0);
        let db = at(beat as usize) + (at(beat as usize + 1) - at(beat as usize)) * beat.fract();
        if db == 0.0 { 1.0 } else { 10f32.powf(db / 20.0) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urge {
    // on to the next song, nicely but soon
    Next,
    // the next song's biggest moment, on the next bar
    Drop,
}

// what the set needs from this hand-over
#[derive(Clone, Debug)]
pub struct Wish {
    // the move can't begin before this, and hands over somewhere in here
    pub earliest: f64,
    pub swap: (f64, f64),
    // only the best parts, or songs from start to end
    pub parts: bool,
    // 0 calm to 1 wild
    pub wild: f32,
    // moves meant to be heard are welcome, otherwise nobody should notice the song has changed
    pub tricks: bool,
    pub urge: Option<Urge>,
    // the moves used lately, newest last, so a set doesn't repeat itself
    pub recent: Vec<Move>,
    // the moment from which songs can be taken apart in time for a mix, none when they can't be
    pub apart_from: Option<f64>,
    // the kinds of hand-over this person likes
    pub likes: Blends,
}

fn voice(h: &Heard, from: f64, to: f64) -> f32 {
    h.sung(from, to) * 0.85
}

fn song_energy(h: &Heard) -> f32 {
    h.energy.iter().sum::<f32>() / h.energy.len().max(1) as f32
}

// how much of a moment it is when the song gets here, what follows being its loud part and arriving with a jump
fn moment(h: &Heard, ms: f64) -> f32 {
    let after = h.energy_around(ms + 20_000.0, 40_000.0) - song_energy(h);
    let rise = h.energy_around(ms + 2500.0, 4000.0) - h.energy_around(ms - 2500.0, 4000.0);
    let bass = h.bass_around(ms + 2500.0, 4000.0) - h.bass_around(ms - 2500.0, 4000.0);
    after * 1.6 + rise.clamp(-0.3, 0.7) * 1.2 + bass.clamp(-0.3, 0.5) * 0.5
}

// the biggest moment of a song between two others, for a build up to land on, with nobody singing on the way there unless the singer is kept out of it
pub fn peak(h: &Heard, from: f64, until: f64, spared: bool) -> Option<Grid> {
    let run_up = |g: &Grid| (spared || voice(h, g.first - 16.0 * g.period, g.first) < 0.1) && g.first - 16.0 * g.period > from;
    let bars = h.bar_starts().into_iter().enumerate().filter(|(i, ms)| h.phrase(*i) >= 4 && (from..until).contains(ms));
    bars.filter_map(|(_, ms)| { let g = h.grid(ms)?; Some((moment(h, ms), Grid { first: g.snap(ms), period: g.period })) }).filter(|(m, g)| *m > 0.3 && run_up(g)).max_by(|a, b| a.0.total_cmp(&b.0)).map(|p| p.1)
}

struct Tempo {
    factor: f64,
}

impl Wish {
    fn seamless(&self) -> bool {
        !self.tricks && self.urge != Some(Urge::Drop)
    }

    fn bend(&self) -> f64 {
        if self.seamless() { SHARED_BEND } else { MOST_BEND }
    }
}

// whether one song's beats can be laid on the other's, half and double time included
fn tempo(out: &Heard, inc: &Heard, bend: f64) -> Option<Tempo> {
    // three against four can't be laid on each other, whatever their speed
    if !out.steady() || !inc.steady() || out.meter() != inc.meter() {
        return None;
    }
    let (a, b) = (f64::from(out.bpm?), f64::from(inc.bpm?));
    [1.0, 2.0, 0.5].into_iter().find(|f| (a / (b * f) - 1.0).abs() <= bend).map(|factor| Tempo { factor })
}

fn keys(out: &Heard, inc: &Heard) -> Option<u32> {
    (out.key_sure > 0.3 && inc.key_sure > 0.3).then(|| Some(key_steps(out.key?, inc.key?))).flatten()
}

// the semitone up or down that brings the next song into this one's key, 0 when it's close already or neither would
fn key_shift(out: &Heard, inc: &Heard) -> i8 {
    let (Some(a), Some((root, minor))) = (out.key, inc.key) else { return 0 };
    if out.key_sure < 0.5 || inc.key_sure < 0.5 || key_steps(a, (root, minor)) < 2 {
        return 0;
    }
    [-1i8, 1].into_iter().find(|s| key_steps(a, ((i16::from(root) + i16::from(*s)).rem_euclid(12) as u8, minor)) < 2).unwrap_or(0)
}

// whether one song's beat can carry straight on into the other's without either being bent far
pub fn locks(out: &Heard, inc: &Heard) -> bool {
    tempo(out, inc, SHARED_BEND).is_some()
}

// how far two songs could pass for one piece, which asks for a long blend with the beat never stopping
fn alike(out: &Heard, inc: &Heard, matched: bool, keys: Option<u32>) -> f32 {
    if !matched {
        return 0.0;
    }
    let energy = 1.0 - ((inc.drive - out.drive).abs() / 0.35).clamp(0.0, 1.0);
    let key = match keys {
        None => 0.6,
        Some(0 | 1) => 1.0,
        Some(2) => 0.5,
        _ => 0.0,
    };
    energy * 0.35 + out.dance.min(inc.dance) * 0.3 + key * 0.25 + (1.0 - (inc.bass_weight - out.bass_weight).abs()) * 0.1
}

// how well a move suits these two, or none when it has no business here
fn suits(mv: Move, out: &Heard, inc: &Heard, wish: &Wish, matched: bool, keys: Option<u32>, lift: f32, singing: f32) -> Option<f32> {
    let dance = out.dance.min(inc.dance);
    let calm = 1.0 - out.drive.max(inc.drive);
    let clash = keys.is_some_and(|k| k >= 3);
    let loose = if matched { 0.0 } else { 1.0 };
    let sharp = 0.35 - 0.33 * wish.wild;
    if wish.urge == Some(Urge::Drop) {
        return match mv {
            Move::LoopRoll => Some(0.7 + dance * 0.4),
            Move::DropCut => Some(0.6 + dance * 0.4),
            Move::ThunderDrop => Some(0.7 + out.bass_weight * 0.3),
            Move::Backspin => Some(0.5 + out.drive * 0.3),
            Move::HighPassLift => Some(0.5),
            // the one that lets a word ring on when somebody is singing and can't be waited for
            Move::EchoOut => Some(0.15 + singing * 0.6),
            _ => None,
        };
    }
    if wish.seamless() {
        // the long even blend whenever the beats can be laid together, and a soft fade when they can't
        return match mv {
            Move::Seamless => Some(1.0),
            // two beats that can't meet mustn't be heard at once, and with hardly any beat a slow fade is softer
            Move::Dissolve if !matched => Some(0.3 + dance * 0.25),
            Move::SilkBlend if !matched => Some(0.5 - dance * 0.6),
            _ => None,
        };
    }
    match mv.when() {
        Use::Lift if wish.wild < 0.25 || lift < sharp => return None,
        Use::Fall if wish.wild < 0.25 || -lift < sharp => return None,
        _ => {}
    }
    let together = alike(out, inc, matched, keys);
    let mut score = match mv {
        Move::Seamless => 0.5 + dance * 0.4 + together * 1.4 + calm * 0.3,
        Move::Dissolve => 0.35 + loose * 0.5 + calm * 0.2 - together * 0.6,
        Move::SilkBlend => 0.55 + dance * 0.3 + calm * 0.2 + loose * 0.25 + together,
        Move::BassSwap => 0.4 + dance * 1.4 + out.bass_weight * 0.4 + together * 1.6,
        Move::FilterSweep => 0.5 + dance * 0.2 + loose * 0.3 + if clash { 0.3 } else { 0.0 } + together * 0.5,
        Move::HarmonicGlide => 0.2 + if keys.is_some_and(|k| k <= 1) { 1.1 } else { -0.8 } + dance * 0.3 + together * 1.6,
        Move::FarAway => 0.05 + singing * 1.5 + calm * 0.5 + (1.0 - dance) * 0.2 - together * 0.4,
        Move::Dampen => 0.05 + singing * 1.4 + dance * 0.1 - together * 0.4,
        Move::EchoOut => 0.38 + loose * 0.3 + (-lift).max(0.0) * 0.4 + singing * 0.3 - together * 0.4,
        Move::VocalHandoff => -0.4 + singing * 2.0 + loose * 0.3 - together * 0.4,
        Move::DropCut => 0.1 + dance * 0.9 + inc.drive * 0.5 + lift.max(0.0) * 0.4 - together * 1.3,
        Move::HighPassLift => 0.3 + lift * 1.4 + dance * 0.3,
        Move::Backspin => 0.2 + out.drive * 0.5 + lift * 0.6,
        Move::LoopRoll => 0.2 + dance * 0.9 + lift * 0.6,
        Move::RiserBuild => 0.1 + lift * 1.6 + dance * 0.4,
        Move::ThunderDrop => 0.1 + lift * 1.3 + out.bass_weight * 0.4,
        Move::TapeStop => 0.2 - lift * 0.6 + out.drive * 0.3,
        Move::PowerDown => 0.15 - lift * 0.9 + if out.key.is_some_and(|k| k.1) { 0.2 } else { 0.0 },
        Move::Downlifter => 0.15 - lift * 1.3,
        Move::BuildUp => return None,
    };
    if mv.when() != Use::Everyday {
        // the wilder the night the more of these are welcome
        score += wish.wild * 1.6 - together * 1.3;
    }
    if !mv.drops() && clash && mv != Move::FilterSweep {
        score -= 0.6;
    }
    Some(score)
}

fn overlap_fits(length: usize, ms: f64, matched: bool, calm: bool, seamless: bool) -> bool {
    if seamless {
        return (6000.0..=if matched { LONGEST_SEAMLESS } else { 12_000.0 }).contains(&ms);
    }
    let longest = if !matched { LONGEST_LOOSE } else if calm { LONGEST_CALM } else { LONGEST };
    // quick beats are over in a blink, so they need more of them
    let shortest = if 60_000.0 * length as f64 / ms >= 140.0 { 6000.0 } else { 3500.0 };
    (shortest..=longest).contains(&ms) && (length < 32 || calm)
}

// how clearly a voice comes through, by level, band and words
fn clarity(k: &Knobs) -> f32 {
    let words = ((k.high_cut / 400.0).ln() / (3500.0f32 / 400.0).ln()).clamp(0.0, 1.0);
    let body = 1.0 - ((k.low_cut.max(20.0) / 900.0).ln() / (3200.0f32 / 900.0).ln()).clamp(0.0, 1.0);
    (k.gain * k.mid * words * body * (1.0 - 0.75 * k.centre)).max(0.0)
}

// beats of two voices both clearly heard through the mix as it would play, and the share of it both sing
fn clash(mix: &Mix, out: &Heard, inc: &Heard) -> (f32, f32) {
    let (mut heard, mut shared) = (0.0, 0.0);
    for step in 0..=(mix.length as usize + mix.mv.tail()) {
        let beat = step as f32;
        let sings = |h: &Heard, ms: f64| h.sings(ms) * 0.85;
        let a = sings(out, mix.out_start + f64::from(mix.out_at(beat)) * mix.out_beat);
        let b = sings(inc, mix.in_cue + f64::from(beat - mix.swap) * mix.in_beat);
        if beat < mix.length && a > 0.5 && b > 0.5 {
            shared += 1.0;
        }
        let voices = mix.hands.map_or(1.0, |h| h.gains(false, beat)[VOICE] * h.gains(true, beat)[VOICE]);
        heard += clarity(&mix.knobs(false, beat)) * clarity(&mix.knobs(true, beat)) * a * b * voices;
    }
    (heard, shared / mix.length)
}

// where this song can hand over, its bars in the window, each on the beats fitted around it
fn exits(out: &Heard, wish: &Wish) -> Vec<(f64, Grid, usize)> {
    let mut found: Vec<(f64, Grid, usize)> = out
        .bar_starts()
        .iter()
        .enumerate()
        .filter(|(_, ms)| (wish.swap.0..=wish.swap.1).contains(*ms))
        .filter_map(|(i, ms)| out.grid(*ms).map(|g| (g.snap(*ms), g, out.phrase(i))))
        .collect();
    // a window the bars don't reach is counted on from the nearest beats
    if found.is_empty() {
        if let Some(g) = out.grid(wish.swap.0) {
            let mut at = g.snap(wish.swap.0);
            while at <= wish.swap.1 {
                if at >= wish.swap.0 {
                    found.push((at, g, 1));
                }
                at += out.meter() as f64 * g.period;
            }
        }
    }
    found
}

// the share of a stretch where the music falls away, which is where a set would sag
fn sags(h: &Heard, from: f64, to: f64) -> f32 {
    let floor = song_energy(h) - 0.28;
    let (a, b) = ((from.max(0.0) / 1000.0) as usize, ((to / 1000.0) as usize).min(h.energy.len()));
    if a >= b { 0.0 } else { h.energy[a..b].iter().filter(|e| **e < floor).count() as f32 / (b - a) as f32 }
}

// how much is worth hearing in the minute that starts here: the part people remember, soon and for a while, with nothing in it that lets the set drop
fn minute(h: &Heard, ms: f64) -> f32 {
    let soon = (0..4).map(|i| h.hook_over(ms + f64::from(i) * 8000.0, ms + f64::from(i) * 8000.0 + 16_000.0)).fold(0.0, f32::max);
    h.hook_over(ms, ms + 60_000.0) * 2.6 + soon * 1.0 - sags(h, ms, ms + 45_000.0) * 1.3
}

// the places in the next song worth landing on, best first enough to matter
fn landings(inc: &Heard, wish: &Wish) -> Vec<(f64, f32)> {
    let best = wish.parts || wish.urge == Some(Urge::Drop);
    let latest = if best { (inc.ends_ms - 50_000.0).min(inc.length_ms * 0.75) } else { (inc.length_ms / 4.0).min(120_000.0) };
    let mut found: Vec<(f64, f32)> = inc
        .bar_starts()
        .iter()
        .enumerate()
        .filter(|(_, ms)| **ms >= inc.starts_ms && **ms <= latest.max(inc.starts_ms + 1000.0))
        // nor anywhere the music stops soon after, for a word or for nothing
        .filter(|(_, ms)| inc.stops(**ms - 4000.0, **ms + 45_000.0).is_none())
        .map(|(i, ms)| {
            let phrase = match inc.phrase(i) {
                8 => 0.8,
                4 => 0.4,
                _ => 0.0,
            };
            let section = if inc.sections.contains(&i) { 0.3 } else { 0.0 };
            // from start to end, going deeper in costs, and the best part is worth going in for
            let depth = ((*ms - inc.starts_ms) / 60_000.0) as f32;
            // when nobody should notice, it comes in where it already sounds the way it will, not where something big happens
            let rise = inc.energy_around(*ms + 2500.0, 4000.0) - inc.energy_around(*ms - 8000.0, 12_000.0);
            let worth = match (best, wish.seamless()) {
                (true, true) => minute(inc, *ms) - rise.abs() * 0.5 - depth * 0.05,
                (true, false) => minute(inc, *ms) + moment(inc, *ms) * 0.9 - depth * 0.05,
                (false, true) => -sags(inc, *ms, *ms + 30_000.0) * 0.5 - rise.abs() * 0.8 - depth * 0.45,
                (false, false) => moment(inc, *ms) * 0.5 - depth * 0.45,
            };
            (*ms, phrase + section + worth)
        })
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.truncate(if wish.urge == Some(Urge::Drop) { 12 } else { 40 });
    found.push((inc.starts_ms, if best { -0.6 } else { 0.7 }));
    found
}

fn decibels(power: f32) -> f32 {
    10.0 * (power + 1e-9).log10()
}

// what's left of the bass, body and air of a song with its knobs like this
fn left_of(k: &Knobs) -> [f32; 3] {
    let through = |hz: f32| (hz / k.low_cut.max(1.0)).min(1.0).powi(2) * (k.high_cut / hz).min(1.0).powi(2);
    [k.gain * k.low * (1.0 - k.bass_cut) * through(90.0), k.gain * k.mid * (1.0 - 0.4 * k.centre) * through(700.0), k.gain * k.high * through(6000.0)]
}

// the same through a mix, where a part that has gone takes its share of each band with it
pub(crate) fn heard_of(mix: &Mix, incoming: bool, beat: f32) -> [f32; 3] {
    let k = left_of(&mix.knobs(incoming, beat));
    let Some(hands) = &mix.hands else { return k };
    let [voice, drums, bass, rest] = hands.gains(incoming, beat);
    [k[0] * (bass * 0.65 + drums * 0.35), k[1] * (rest * 0.6 + voice * 0.4), k[2] * (drums * 0.6 + rest * 0.4)]
}

// two sets of notes at once: how much they share, less how much of one sits right beside the other, where it rubs
pub(super) fn chord(a: &Beat, b: &Beat, shift: i8) -> f32 {
    let at = |i: usize| b.notes[(i as i32 - i32::from(shift)).rem_euclid(12) as usize];
    (0..12).map(|i| a.notes[i] * (at(i) - 0.5 * (at((i + 1) % 12) + at((i + 11) % 12)))).sum()
}

// whether the two will be taken apart for this one
fn splits(mv: Move, start: f64, wish: &Wish) -> bool {
    matches!(mv, Move::Seamless | Move::Dissolve) && wish.apart_from.is_some_and(|from| start >= from)
}

// how long a singer may go on past the end of a mix, in beats, and less when the next song's beat isn't theirs
pub fn most_over(mix: &Mix) -> f32 {
    (if mix.matched { 4200.0 } else { 1100.0 } / mix.out_beat).min(8.0) as f32
}

// the lines around a stretch of a song, made up from the seconds it's sung in when that's all there is
fn lines_around(h: &Heard, from: f64, to: f64) -> Vec<Line> {
    if !h.lines.is_empty() || h.voiced {
        let first = h.lines.partition_point(|l| l.to <= from);
        return h.lines[first..].iter().take_while(|l| l.from < to).copied().collect();
    }
    let mut out: Vec<Line> = Vec::new();
    for s in (from.max(0.0) / 1000.0) as usize..=(to.max(0.0) / 1000.0) as usize {
        if h.vocal.get(s).is_some_and(|v| *v > 0.4) {
            let at = s as f64 * 1000.0;
            match out.last_mut().filter(|l| l.to == at) {
                Some(last) => last.to += 1000.0,
                None => out.push(Line { from: at, to: at + 1000.0, lead: 1.0, ..Line::default() }),
            }
        }
    }
    out
}

// both songs' lines in beats of the mix, and how sour each would be over the other song's notes
pub fn sung(mix: &Mix, lines: &[Vec<Line>; 2], songs: Option<[&Heard; 2]>) -> [Vec<Sung>; 2] {
    let ours = |ms: f64| ((ms - mix.out_start) / mix.out_beat) as f32;
    let theirs = |ms: f64| mix.swap + ((ms - mix.in_cue) / mix.in_beat) as f32;
    let place = |incoming: bool, l: &Line| {
        let (from, to) = if incoming { (theirs(l.from), theirs(l.to)) } else { (ours(l.from), ours(l.to)) };
        let sour = songs.map_or(0.0, |[out, inc]| {
            let (a, b) = (from.max(0.0), to.min(mix.length));
            if b <= a {
                return 0.0;
            }
            let under = |h: &Heard, start: f64| { let first = h.beat_at(start); h.sound.get(first..(first + (b - a).ceil() as usize).min(h.sound.len())).unwrap_or_default().to_vec() };
            let fits = if incoming { in_tune(l, &under(out, mix.out_start + f64::from(a) * mix.out_beat), -mix.shift) } else { in_tune(l, &under(inc, mix.in_cue + f64::from(a - mix.swap) * mix.in_beat), mix.shift) };
            ((0.12 - fits) * 2.0).clamp(0.0, 0.6)
        });
        Sung { from, to, lead: l.lead, runs_on: l.runs_on, sour }
    };
    [lines[0].iter().map(|l| place(false, l)).collect(), lines[1].iter().map(|l| place(true, l)).collect()]
}

// a line cut in two is what people hear first in a drop, however well the rest of it fits
const TORN: f32 = 1.8;

// what a song loses when a drop comes at this moment of it: the rest of a line, or its words under what's done to the band in the beats before
fn drop_cuts(mv: Move, out: &Heard, swap: f64, length: usize, beat: f64) -> f32 {
    let busy = match mv {
        Move::EchoOut | Move::VocalHandoff | Move::DropCut => 1,
        Move::Backspin | Move::TapeStop | Move::ThunderDrop => 2,
        Move::LoopRoll | Move::PowerDown => 4,
        _ => length / 2,
    };
    let hurt = if matches!(mv, Move::LoopRoll | Move::Backspin | Move::TapeStop | Move::PowerDown) { 0.8 } else { 0.35 };
    // a word that rings on in an echo sounds meant, and one that's gone sounds like a mistake
    let gone = if matches!(mv, Move::EchoOut | Move::VocalHandoff) { 0.55 } else { 1.0 };
    let cut = out.torn(swap) * gone;
    cut + voice(out, swap - busy as f64 * beat, swap) * hurt
}

// gives the parts their moments, the singers' between two lines, and what that costs in singing left out
fn take_hands(mix: &mut Mix, out: &Heard, inc: &Heard) -> f32 {
    let lines = around(mix, out, inc);
    let [ours, theirs] = sung(mix, &lines, Some([out, inc]));
    turn_over(mix, &ours, &theirs).cost
}

fn around(mix: &Mix, out: &Heard, inc: &Heard) -> [Vec<Line>; 2] {
    let over = most_over(mix);
    [
        lines_around(out, mix.out_start - 500.0, mix.out_start + f64::from(mix.length + over) * mix.out_beat),
        lines_around(inc, mix.in_cue - f64::from(mix.swap) * mix.in_beat - 500.0, mix.in_cue + f64::from(mix.length + over - mix.swap) * mix.in_beat),
    ]
}

// lets the singers change where their lines end and begin, and gives the last one the time to finish
pub fn turn_over(mix: &mut Mix, ours: &[Sung], theirs: &[Sung]) -> Turn {
    let turn = Turn::between(ours, theirs, mix.length, most_over(mix), mix.out_beat as f32);
    let hands = if mix.matched { Hands::locked } else { Hands::apart }(mix.length, mix.swap, turn);
    mix.carry = (hands.sung_until() + 0.3 - mix.length).max(0.0);
    mix.hands = Some(hands);
    turn
}

// what whole songs lose in a blend: a line that's heard to begin and then sinks, or one that comes up halfway through
fn blend_cuts(mix: &Mix, out: &Heard, inc: &Heard) -> f32 {
    let lines = around(mix, out, inc);
    let [ours, theirs] = sung(mix, &lines, None).map(|lines| {
        let mut whole: Vec<Sung> = Vec::with_capacity(lines.len());
        for l in lines {
            match whole.last_mut().filter(|_| l.runs_on) {
                Some(last) => (last.to, last.lead) = (l.to, last.lead.max(l.lead)),
                None => whole.push(l),
            }
        }
        whole
    });
    let heard = |incoming: bool, beat: f32| if beat < 0.0 { f32::from(u8::from(!incoming)) } else { clarity(&mix.knobs(incoming, beat)) };
    let lost: f32 = ours.iter().map(|l| ((heard(false, l.from) - heard(false, l.to)) - 0.3).max(0.0) * 2.0 * l.lead).sum::<f32>() + theirs.iter().map(|l| ((heard(true, l.to) - heard(true, l.from)) - 0.5).max(0.0) * l.lead * 0.5).sum::<f32>();
    (lost * 0.45).min(1.1)
}

// a drop may leave the singer out of it all, to finish the line over the next song, when that has been taken apart in time
fn spare_singer(mix: &mut Mix, out: &Heard, inc: &Heard) -> Option<f32> {
    if matches!(mix.mv, Move::Backspin | Move::TapeStop | Move::PowerDown) {
        return None;
    }
    let mut lines = around(mix, out, inc);
    lines[1].clear();
    let [ours, _] = sung(mix, &lines, Some([out, inc]));
    let ours: Vec<&Sung> = ours.iter().filter(|l| l.lead > 0.2 && l.to > 0.0 && l.from < mix.length - 0.1).collect();
    let last = ours.last()?;
    let over = (last.to - mix.length).max(0.0);
    if over > most_over(mix) * 0.6 {
        return None;
    }
    // two singers at once is worse than a line cut short
    if over > 0.4 && inc.sung(mix.in_cue, mix.in_cue + f64::from(over) * mix.in_beat) > 0.12 {
        return None;
    }
    mix.spare = Some((0.0, last.to.max(mix.length * 0.5)));
    mix.carry = (last.to + (300.0 / mix.out_beat) as f32 - mix.length).max(0.0);
    Some(0.05 + over * 0.12 + if over > 0.4 { last.sour } else { 0.0 })
}

// people drift around the beat when they play, so the next song is led by each beat as it really comes and not by an even count
fn lean(mix: &Mix, out: &Heard, inc: &Heard) -> Vec<f32> {
    // under this nobody can tell, and following would only add the wobble of the listening itself
    const HEARD: f32 = 12.0;
    if !mix.matched || mix.hold.is_some() || mix.mv.drops() {
        return Vec::new();
    }
    let off = |h: &Heard, ms: f64| h.beat_near(ms).map(|b| b - ms);
    let found: Option<Vec<f64>> = (0..=mix.length as usize + 1)
        .map(|q| {
            let q = q as f64;
            let ours = off(out, mix.out_start + q * mix.out_beat)? * mix.in_beat / mix.out_beat;
            Some(off(inc, mix.in_cue + (q - f64::from(mix.swap)) * mix.in_beat)? - ours)
        })
        .collect();
    let Some(found) = found else { return Vec::new() };
    let smooth: Vec<f32> = (0..found.len()).map(|i| { let near = &found[i.saturating_sub(1)..(i + 2).min(found.len())]; (near.iter().sum::<f64>() / near.len() as f64) as f32 }).collect();
    let most = smooth.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    let quickest = smooth.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    // a jump means the count was lost, and an even count is better than a wrong one
    if most < HEARD || most > mix.in_beat as f32 * 0.35 || quickest > mix.in_beat as f32 * 0.045 { Vec::new() } else { smooth }
}

// how two moments sound together
struct Meeting {
    notes: f32,
    groove: f32,
    // db the whole would still dip or swell by once it's been ridden, and how far apart in level the two sides of it are
    uneven: f32,
    step: f32,
    ride: Vec<f32>,
    shift: i8,
}

// lays this song's beats over the next one's the way the mix would play them, as if listening ahead in the headphones
fn meet(mix: &Mix, out: &Heard, inc: &Heard, shifts: &[i8]) -> Option<Meeting> {
    if out.sound.is_empty() || inc.sound.is_empty() {
        return None;
    }
    let beats = mix.length as usize;
    let trim = 10f32.powf(mix.level / 10.0);
    let mut notes = [0.0f32; 5];
    let (mut together, mut hit, mut own, mut theirs) = (1e-6f32, 0.0f32, 1e-6f32, 1e-6f32);
    let mut level = Vec::with_capacity(beats);
    let ours = |q: f32| out.beat_at(mix.out_start + f64::from(q) * mix.out_beat);
    let others = |q: f32| inc.beat_at(mix.in_cue + f64::from(q - mix.swap) * mix.in_beat);
    for q in 0..beats {
        let at = q as f32;
        let (a, b) = (&out.sound[ours(mix.out_at(at))], &inc.sound[others(at)]);
        let (x, y) = (heard_of(mix, false, at + 0.5), heard_of(mix, true, at + 0.5));
        let both = x[1] * y[1];
        together += both;
        for (sum, shift) in notes.iter_mut().zip(shifts) {
            *sum += chord(a, b, *shift) * both;
        }
        for i in 0..8 {
            let (p, r) = (a.hits[i].min(6.0), b.hits[i].min(6.0));
            (hit, own, theirs) = (hit + p * r, own + p * p, theirs + r * r);
        }
        level.push((0..3).map(|i| a.power[i] * x[i] * x[i] + b.power[i] * y[i] * y[i] * trim).sum::<f32>());
    }
    let whole = |p: [f32; 3]| decibels(p.iter().sum());
    let first = ours(0.0);
    let (before, after) = (whole(out.power_over(first.saturating_sub(16), 16)), whole(inc.power_over(others(mix.length), 16)) + mix.level);
    // one chord or drum hit isn't a change in level, so it's taken over a bar
    let off: Vec<f32> = (0..beats)
        .map(|q| {
            let near = &level[q.saturating_sub(2)..(q + 3).min(beats)];
            decibels(near.iter().sum::<f32>() / near.len() as f32) - (before + (after - before) * q as f32 / beats as f32)
        })
        .collect();
    let ride: Vec<f32> = off.iter().enumerate().map(|(q, d)| (-d * 0.85).clamp(-2.5, 4.0) * ramp(q as f32, 0.0, 3.0) * ramp((beats - q) as f32, 0.0, 3.0)).collect();
    let uneven = off.iter().zip(&ride).map(|(d, r)| (d + r).abs()).fold(0.0, f32::max);
    // moving a song's pitch can be heard in a voice, so it has to be worth it
    let (at, best) = shifts.iter().zip(notes).map(|(s, n)| (*s, n / together)).max_by(|a, b| (a.1 - 0.07 * f32::from(a.0.abs())).total_cmp(&(b.1 - 0.07 * f32::from(b.0.abs()))))?;
    Some(Meeting { notes: best, groove: hit / (own * theirs).sqrt(), uneven, step: (after - before).abs(), ride, shift: at })
}

// with nothing heard together, how well the chords after a drop answer the ones before it
fn follows_on(mix: &Mix, out: &Heard, inc: &Heard) -> f32 {
    const NEAR: usize = 8;
    let (last, first) = (out.beat_at(mix.swap_at()), inc.beat_at(mix.in_cue));
    if last < NEAR || first + NEAR > inc.sound.len() || last > out.sound.len() {
        return 0.0;
    }
    (0..NEAR).map(|i| chord(&out.sound[last - NEAR + i], &inc.sound[first + i], 0)).sum::<f32>() / NEAR as f32
}

// db that brings the next song level with this one where they meet, but never so far that its loud parts shout or its quiet ones vanish
fn level(out: &Heard, inc: &Heard, swap: f64, cue: f64) -> f32 {
    let overall = out.loud_db - inc.loud_db;
    let here = if out.sound.is_empty() || inc.sound.is_empty() {
        out.level_around(swap, 12_000.0) - inc.level_around(cue + 3000.0, 12_000.0)
    } else {
        let whole = |p: [f32; 3]| decibels(p.iter().sum());
        whole(out.power_over(out.beat_at(swap).saturating_sub(16), 24)) - whole(inc.power_over(inc.beat_at(cue), 32))
    };
    here.clamp(overall - 3.0, overall + 2.0)
}

// the one hand-over that suits these two best, always the same for the same two songs and wish
#[cfg(test)]
pub fn plan(out: &Heard, inc: &Heard, wish: &Wish) -> Mix {
    judged(out, inc, wish).remove(0).1
}

// the best hand-overs, none too much like another, and how good each is, to be held against other songs' best
fn judged(out: &Heard, inc: &Heard, wish: &Wish) -> Vec<(f32, Mix)> {
    let seamless = wish.seamless();
    let tempo = tempo(out, inc, wish.bend());
    let shift = if seamless { key_shift(out, inc) } else { 0 };
    let keys = if shift == 0 { keys(out, inc) } else { Some(1) };
    let calm = tempo.is_some() && out.drive.max(inc.drive) < 0.45;
    let lands = landings(inc, wish);
    let rise = lands.iter().take(1).map(|(ms, _)| inc.energy_around(ms + 2500.0, 4000.0) - inc.energy_around(ms - 2500.0, 4000.0)).fold(0.0, f32::max);
    let lift = inc.drive - out.drive + if wish.parts { rise * 0.5 } else { 0.0 };
    let quick = out.bpm.is_some_and(|b| b >= 118.0);
    let how = manner(out);
    // whether each place to land is halfway through somebody's line, a word or two before the bar being how singers start
    let begun: Vec<f32> = lands.iter().map(|(ms, _)| inc.through(*ms).map_or(0.0, |(l, _)| if ms - l.from < 900.0 { 0.35 } else { 0.8 } * l.lead)).collect();
    let mut likely: Vec<(f32, Mix)> = Vec::new();
    for (swap_ms, grid, phrase) in if out.steady() { exits(out, wish) } else { Vec::new() } {
        let singing = voice(out, swap_ms - 8000.0, swap_ms);
        // the music dropping away at the swap is a natural seam, and mid-line is a rude place to leave
        let falls = (out.energy_around(swap_ms - 3000.0, 4000.0) - out.energy_around(swap_ms + 3000.0, 4000.0)).clamp(-0.3, 0.5);
        let mut leaving = phrase as f32 / 8.0 * 0.9 + falls * 0.6 - voice(out, swap_ms - 500.0, swap_ms + 500.0) * 0.25;
        if seamless {
            // not while a line is being sung, not where this song is about to grow, and rather once it has said what people came to hear than right before
            let grows = out.energy_around(swap_ms + 6000.0, 8000.0) - out.energy_around(swap_ms - 6000.0, 8000.0);
            let said = out.hook_over(swap_ms - 18_000.0, swap_ms - 1000.0) - out.hook_over(swap_ms + 1000.0, swap_ms + 12_000.0);
            leaving = phrase as f32 / 8.0 * 0.8 - voice(out, swap_ms - 3000.0, swap_ms + 5000.0) * 0.7 - grows.max(0.0) * 0.8 - (-grows).max(0.0) * 0.25 + said * 0.3;
        }
        if matches!(how, Manner::Song | Manner::Spoken | Manner::Free) {
            // a song is left where it takes a break itself, after a verse or a chorus and not between two lines of one
            leaving += 0.8 * (out.quiet_for(swap_ms) / 9000.0).min(1.0) as f32;
        }
        if wish.urge.is_some() {
            let hurry = if wish.urge == Some(Urge::Drop) { 0.3 } else { 0.12 };
            leaving = leaving * 0.4 - (swap_ms - wish.earliest) as f32 / 1000.0 * hurry;
        } else if !wish.parts {
            leaving -= (out.audible_secs(swap_ms, out.ends_ms) - 4.0).max(0.0) * 0.06;
        }
        for mv in PICKED {
            if mv.needs_beat() && tempo.is_none() {
                continue;
            }
            let Some(fit) = suits(mv, out, inc, wish, tempo.is_some(), keys, lift, singing) else { continue };
            let worn = if seamless { 0.0 } else { 1.0 } * wish.recent.iter().rev().take(3).zip([0.7, 0.45, 0.25]).filter(|(r, _)| **r == mv).map(|(_, cost)| cost).sum::<f32>();
            for &length in mv.lengths() {
                // as many bars of three as there would be of four
                let length = length * out.meter() / 4;
                let swap = mv.swap(length);
                let start = swap_ms - swap as f64 * grid.period;
                let whole = length as f64 * grid.period;
                if start < wish.earliest || (wish.urge == Some(Urge::Drop) && length > 8) {
                    continue;
                }
                if !mv.drops() && !overlap_fits(length, whole, tempo.is_some(), calm, mv == Move::Seamless || seamless) {
                    continue;
                }
                // calm songs breathe in long blends, busy ones in short ones, and clashing keys shouldn't share for long
                let mut long = (length as f32 / mv.lengths()[mv.lengths().len() - 1] as f32 - 0.5) * (0.6 - out.drive.max(inc.drive)) * 0.6;
                if seamless {
                    // the longer it takes the less there is to notice, unless the keys rub
                    long = if keys.is_some_and(|k| k >= 3) { 0.15 } else { 0.55 } * (1.0 - (-(whole / 1000.0 - 6.0) / 9.0).exp()) as f32;
                    // across 1,557 real sets (kim and others, 2020) hand-overs last a whole number of phrases of 32 beats far more often than anything else
                    long += if length % 32 == 0 { 0.14 } else { 0.0 };
                    // words that come this fast leave no room for a slow change, and a voice over a beat has all the time there is
                    long += match how {
                        Manner::Spoken if length > 16 => -0.3,
                        Manner::Club if length >= 32 => 0.1,
                        _ => 0.0,
                    };
                } else if keys.is_some_and(|k| k >= 3) && !mv.drops() && length > 8 {
                    long -= 0.3;
                }
                // a dj out of clean music to leave on goes round the last clean bars instead
                let mut holds = vec![None];
                let apart = splits(mv, start, wish);
                if mv == Move::Seamless && !apart && out.meter() == 4 {
                    holds.extend([(0, 8), (0, 16), (swap, 8), (swap, 16)].into_iter().filter(|(from, beats)| from + beats < length).map(|(f, b)| Some((f as f32, b as f32))));
                }
                for hold in holds {
                    let last = hold.map_or(length as f32, |(from, beats)| from + beats);
                    if start + f64::from(last) * grid.period > out.ends_ms - 150.0 {
                        continue;
                    }
                    let mut held = 0.0;
                    if let Some((from, beats)) = hold {
                        let at = |beat: f32| start + f64::from(beat) * grid.period;
                        // it has to lead back into itself, and nobody can be singing in it
                        let turn = match (out.sound.get(out.beat_at(at(from))), out.sound.get(out.beat_at(at(from + beats)))) {
                            (Some(a), Some(b)) => 1.0 - chord(a, b, 0).max(0.0),
                            _ => 1.0,
                        };
                        held = 0.3 + turn * 0.35 + voice(out, at(from), at(from + beats)) * 0.7;
                    }
                    let torn = if mv.drops() { drop_cuts(mv, out, swap_ms, length, grid.period) } else { 0.0 };
                    for ((land, worth), begun) in lands.iter().zip(&begun) {
                        let near = inc.grid(*land);
                        let locked = tempo.as_ref().zip(near).map(|(t, g)| (g.period / t.factor, g)).filter(|(beat, _)| (beat / grid.period - 1.0).abs() <= wish.bend() + 0.01);
                        if mv.needs_beat() && locked.is_none() {
                            continue;
                        }
                        let in_beat = locked.map_or(grid.period, |l| l.0);
                        let cue = near.map_or(*land, |g| g.snap(*land));
                        let run_up = if mv.drops() { 0.0 } else { swap as f64 * in_beat };
                        if cue - run_up < 0.0 {
                            continue;
                        }
                        let mut mix = Mix { mv, length: length as f32, swap: swap as f32, quick, out_start: start, out_beat: grid.period, in_cue: cue, in_beat, matched: locked.is_some(), part: 0.0, out_speed: 1.0, shift, hold, ride: Vec::new(), level: 0.0, hands: None, bar: out.meter() as f64, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() };
                        if seamless && mix.matched {
                            // both meet halfway, each of them half as far from its own tempo
                            mix.out_speed = (grid.period / in_beat).sqrt() as f32;
                        }
                        // an instrumental run-up is what to bring in under one that sings
                        let singer = hold.map_or_else(|| voice(out, start, swap_ms), |(from, beats)| if from == 0.0 { voice(out, start, start + f64::from(beats) * grid.period) } else { voice(out, start, swap_ms) });
                        let under = if mv.drops() { 0.0 } else { voice(inc, cue - run_up, cue) * (0.25 + singer * 0.9) };
                        // a singer either side can be left out or left on their own once the songs are taken apart
                        let mut base = fit + leaving + long + worth - if apart { under * 0.3 } else { under } - worn - held;
                        if mv.drops() {
                            // whoever presses drop wants it soon, but after the singer is done and not over them
                            base -= torn * if wish.urge == Some(Urge::Drop) { 5.0 } else { TORN } + begun;
                        }
                        if seamless {
                            // the two should sound as deep as each other where they meet
                            base -= (out.bass_around(swap_ms, 12_000.0) - inc.bass_around(cue + 4000.0, 12_000.0)).abs() * 0.4 + (mix.speed() - 1.0).abs() * 1.5;
                        }
                        likely.push((base, mix));
                    }
                }
            }
        }
    }
    if likely.len() > TRIED {
        likely.select_nth_unstable_by(TRIED, |a, b| b.0.total_cmp(&a.0));
        likely.truncate(TRIED);
    }
    // real djs hardly ever move a song's key, and then by a semitone
    let shifts: &[i8] = if seamless { &[0, -1, 1] } else { &[0] };
    let mut best: Vec<(f32, Mix)> = Vec::new();
    for (mut score, mut mix) in likely {
        mix.level = level(out, inc, mix.swap_at(), mix.in_cue);
        mix.sung = around(&mix, out, inc);
        let mut cut = 0.0;
        if splits(mix.mv, mix.out_start, wish) {
            cut = take_hands(&mut mix, out, inc);
            mix.rude = cut;
        } else if !mix.mv.drops() {
            mix = mix.hushed();
            cut = blend_cuts(&mix, out, inc);
            mix.rude = cut;
            // someone who asked for the next song would still rather wait a moment than hear a word cut in two
        } else {
            let torn = drop_cuts(mix.mv, out, mix.swap_at(), mix.length as usize, mix.out_beat);
            mix.rude = torn;
            if torn > 0.1 && wish.apart_from.is_some_and(|from| mix.out_start >= from) {
                if let Some(kept) = spare_singer(&mut mix, out, inc).filter(|kept| *kept < torn) {
                    // it was held against it before anyone knew the singer could be spared
                    score += (torn - kept) * TORN;
                    mix.rude = kept;
                }
            }
        }
        let easing = if seamless { 1.0 / (mix.length / 16.0).max(1.0) } else { 1.0 };
        let (beats, shared) = clash(&mix, out, inc);
        let mut lost = beats * CLASH * easing + if mix.mv.drops() { cut } else { cut * TORN };
        if mix.hands.is_none() && lost > 0.08 && !mix.mv.drops() && !matches!(mix.mv, Move::FarAway | Move::Dampen) {
            let apart = Mix { part: (shared / 0.5).clamp(0.35, 1.0), ..mix.clone() };
            let parted = clash(&apart, out, inc).0 * CLASH * easing + 0.2 + cut * TORN;
            if parted < lost {
                (mix, lost) = (apart, parted);
            }
        }
        score -= lost;
        if mix.mv.drops() {
            score += follows_on(&mix, out, inc) * 1.4;
        } else {
            if let Some(met) = meet(&mix, out, inc, shifts) {
                score += (met.notes - 0.12) * 2.4 + if mix.matched { (met.groove - 0.6) * 1.0 } else { 0.0 } - met.uneven * 0.12 - (met.step - 2.0).max(0.0) * 0.1 - 0.24 * f32::from(met.shift.abs());
                (mix.shift, mix.ride) = (met.shift, met.ride);
            }
        }
        score += wish.likes.like(&mix);
        best.push((score, mix));
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<(f32, Mix)> = Vec::new();
    for (score, mix) in best {
        let another = |k: &Mix| (k.swap_at() - mix.swap_at()).abs() > 3000.0 || (k.in_cue - mix.in_cue).abs() > 3000.0 || k.length != mix.length || k.mv != mix.mv;
        if kept.iter().all(|(_, k)| another(k)) {
            kept.push((score, mix));
            if kept.len() == VERSIONS {
                break;
            }
        }
    }
    if kept.is_empty() {
        kept.push((-0.5, loose(out, inc, wish, lands[0].0)));
    }
    kept.iter_mut().for_each(|(_, mix)| mix.lean = lean(mix, out, inc));
    kept
}

// one song that could follow, how well it would, and the ways to bring it in, best first
#[derive(Clone, Debug)]
pub struct Pick {
    pub at: usize,
    pub score: f32,
    pub mixes: Vec<Mix>,
}

impl Pick {
    // out of a hundred, for people
    pub fn match_score(&self) -> u32 {
        // a pair that shares nothing scores about nothing, and the best pairs in real sets about seven
        (45.0 + 54.0 * (1.0 - (-(self.score + 0.6).max(0.0) / 3.2).exp())).round() as u32
    }
}

// two ways to go from one song to the other that people could prefer one of, as unlike each other as they come
pub fn two_ways(out: &Heard, inc: &Heard, wish: &Wish) -> Option<[Mix; 2]> {
    let mut all: Vec<(f32, Mix)> = judged(out, inc, wish);
    all.extend(judged(out, inc, &Wish { tricks: true, ..wish.clone() }).into_iter().take(2));
    let unlike = |a: &Mix, b: &Mix| super::known::apart(a, b);
    let mut best: Option<(f32, usize, usize)> = None;
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            let u = unlike(&all[i].1, &all[j].1);
            if u > 0.5 && best.is_none_or(|b| u > b.0) {
                best = Some((u, i, j));
            }
        }
    }
    best.map(|(_, i, j)| [all[i].1.clone(), all[j].1.clone()])
}

// why one song follows another, the way a friend would put it
pub fn reason(out: &Heard, inc: &Heard, mix: &Mix) -> [&'static str; 2] {
    let notes = match keys(out, inc) {
        _ if mix.shift != 0 => "Moved a touch in pitch to fit.",
        Some(0) => "In the same key.",
        Some(1) => "They share almost every note.",
        Some(2) => "Their notes get along.",
        None => "Hardly any notes to clash.",
        _ => "The notes are kept apart.",
    };
    let (speed, climb) = (mix.speed() / mix.out_speed.max(0.5) / mix.out_speed.max(0.5), inc.drive - out.drive);
    let pace = if !mix.matched {
        "Its own beat, so it comes in on a soft fade."
    } else if climb > 0.12 {
        "It lifts the night."
    } else if climb < -0.12 {
        "A moment to breathe."
    } else if inc.hook_over(mix.in_cue, mix.in_cue + 20_000.0) > 0.62 {
        "Comes in on its best part."
    } else if (speed - 1.0).abs() < 0.015 {
        "Almost the same speed."
    } else {
        "The beat carries straight on."
    };
    [notes, pace]
}

// the song to follow with and how
#[cfg(test)]
pub fn choose(out: &Heard, songs: &[(Arc<Heard>, f32)], energy: f32, wish: &Wish) -> Option<(usize, Mix)> {
    rank(out, songs, &[], energy, wish).into_iter().next().map(|p| (p.at, p.mixes[0].clone()))
}

// the songs to follow with, best first, every likely one tried against this one, extra being what else speaks for or against each
// later are songs that could come after that, so it never paints itself into a corner
pub fn rank(out: &Heard, songs: &[(Arc<Heard>, f32)], later: &[Heard], energy: f32, wish: &Wish) -> Vec<Pick> {
    let mut order: Vec<(usize, f32)> = songs.iter().enumerate().map(|(i, (h, extra))| (i, follows(out, h, energy, wish.tricks) + extra + 0.35 * onward(i, songs, later, energy, wish.tricks))).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    order.truncate(SONGS_TRIED);
    let mut picks: Vec<Pick> = order
        .into_iter()
        .map(|(at, follow)| {
            let found = judged(out, &songs[at].0, wish);
            Pick { at, score: follow + found[0].0 * MEETING, mixes: found.into_iter().map(|f| f.1).collect() }
        })
        .collect();
    picks.sort_by(|a, b| b.score.total_cmp(&a.score));
    picks
}

// how good the two songs after this one could be, a song that leads nowhere being a poor choice however well it fits now
fn onward(from: usize, songs: &[(Arc<Heard>, f32)], later: &[Heard], energy: f32, tricks: bool) -> f32 {
    let all: Vec<&Heard> = songs.iter().map(|s| &*s.0).chain(later).collect();
    let step = |from: usize, not: usize| all.iter().enumerate().filter(|(i, _)| *i != from && *i != not).map(|(i, h)| (i, follows(all[from], h, energy, tricks))).max_by(|a, b| a.1.total_cmp(&b.1));
    let Some((next, one)) = step(from, from) else { return 0.0 };
    // against the best there is, so it only tells the choices apart
    (one + 0.5 * step(next, from).map_or(0.0, |s| s.1)) / 1.5 - 2.0
}

// how well a song would follow going only by the little that's kept of every song ever heard
pub fn suits_next(out: &Heard, inc: &Heard, energy: f32, tricks: bool) -> f32 {
    follows(out, inc, energy, tricks)
}

// no beat to count on, this song sinks under a filter while the next comes up through it, where this one is quietest
fn loose(out: &Heard, inc: &Heard, wish: &Wish, land: f64) -> Mix {
    // two sets of drums that can't be lined up aren't left to run into each other
    let drums = out.dance.min(inc.dance) > 0.3;
    let (mv, beats) = (if !wish.seamless() { Move::FilterSweep } else if drums || wish.apart_from.is_some() { Move::Dissolve } else { Move::SilkBlend }, 16usize);
    let left = (out.ends_ms - wish.earliest).max(1000.0);
    let beat = LONGEST_LOOSE.min(left) / beats as f64;
    let swap = mv.swap(beats) as f64;
    let last = (out.ends_ms - beats as f64 * beat).max(wish.earliest);
    let (from, to) = ((wish.swap.0 - swap * beat).clamp(wish.earliest, last), (wish.swap.1 - swap * beat).clamp(wish.earliest, last));
    let start = if wish.urge.is_some() || to - from < 1000.0 {
        from
    } else {
        let tries = ((to - from) / 1000.0) as usize;
        let cost = |i: usize| out.energy_around(from + i as f64 * 1000.0 + swap * beat, 4000.0) + voice(out, from + i as f64 * 1000.0, from + i as f64 * 1000.0 + swap * beat) * 0.3 + out.through(from + i as f64 * 1000.0 + swap * beat).map_or(0.0, |(l, _)| l.lead * 0.35);
        from + (0..=tries).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(0) as f64 * 1000.0
    };
    // with no bars to land on, it's where someone is about to sing and the music then holds up
    let land = if inc.steady() || !(wish.parts || wish.urge.is_some()) {
        land
    } else {
        let last = ((inc.ends_ms - 50_000.0).min(inc.length_ms * 0.75) / 1000.0).max(0.0) as usize;
        let worth = |s: usize| {
            let ms = s as f64 * 1000.0;
            let sings = voice(inc, ms, ms + 12_000.0) * 0.8 - voice(inc, ms - 4000.0, ms) * 0.4;
            sings - sags(inc, ms, ms + 45_000.0) * 1.3 + if wish.seamless() { 0.0 } else { moment(inc, ms) }
        };
        (0..=last).max_by(|a, b| worth(*a).total_cmp(&worth(*b))).unwrap_or(0) as f64 * 1000.0
    };
    let in_cue = land.max(inc.starts_ms + swap * beat);
    let level = level(out, inc, start + swap * beat, in_cue);
    let mut mix = Mix { mv, length: beats as f32, swap: swap as f32, quick: false, out_start: start, out_beat: beat, in_cue, in_beat: beat, matched: false, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level, hands: None, bar: out.meter() as f64, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() };
    mix.sung = around(&mix, out, inc);
    if !splits(mv, start, wish) {
        mix = mix.hushed();
    }
    mix.rude = if splits(mv, start, wish) { take_hands(&mut mix, out, inc) } else { blend_cuts(&mix, out, inc) };
    mix
}

// how full of energy the set should be this far through it (0 to 1), warming up, building, peaking and coming down, moved up or down by the slider
// or following the line drawn for it
pub fn arc(progress: f32, wild: f32, night: &[f32]) -> f32 {
    let at = night_at(if night.len() > 1 { night } else { &NIGHT }, progress);
    (0.12 + 0.68 * wild + (at - 0.65) * 0.7).clamp(0.05, 1.0)
}

// a night nobody drew, warming up in waves to a peak and a big ending
pub const NIGHT: [f32; 13] = [0.35, 0.42, 0.5, 0.6, 0.52, 0.65, 0.8, 0.9, 0.7, 0.85, 1.0, 0.95, 0.9];

pub fn night_at(night: &[f32], progress: f32) -> f32 {
    let x = progress.clamp(0.0, 1.0) * (night.len() - 1) as f32;
    let i = (x as usize).min(night.len() - 2);
    night[i] + (night[i + 1] - night[i]) * (x - i as f32)
}

// what it costs to spend a song now when a later part of the night is where it belongs
pub fn saved_for_later(drive: f32, progress: f32, wild: f32, night: &[f32]) -> f32 {
    let off = |p: f32| (drive - arc(p, wild, night)).abs();
    let later = (1..=10).map(|i| progress + (1.0 - progress) * i as f32 / 10.0).map(off).fold(f32::MAX, f32::min);
    (off(progress) - later).max(0.0) * 1.2
}

// how well a song follows this one at this point of the set
fn follows(out: &Heard, inc: &Heard, energy: f32, tricks: bool) -> f32 {
    let bend = if tricks { MOST_BEND } else { SHARED_BEND };
    let beat = match (out.bpm, inc.bpm, tempo(out, inc, bend)) {
        (Some(a), Some(b), Some(t)) => {
            // in those sets six songs in seven are bent less than five in a hundred
            let off = (a / (b * t.factor as f32) - 1.0).abs();
            1.0 - off / bend as f32 * 0.4 - (off - 0.05).max(0.0) * 6.0
        }
        _ => 0.0,
    };
    let key = match keys(out, inc) {
        Some(0 | 1) => 0.5,
        Some(_) if !tricks && key_shift(out, inc) != 0 => 0.35,
        None => 0.25,
        Some(2) => 0.2,
        _ => 0.0,
    };
    if tricks {
        return beat + key - (inc.drive - energy).abs() * 1.8;
    }
    // a shared beat and key matter most, then sounding alike, and the set's rise and fall comes after
    let apart = (inc.drive - out.drive).abs() * 1.2 + (inc.bass_weight - out.bass_weight).abs() * 0.5 + (inc.brightness - out.brightness).abs() * 0.5;
    beat * 1.8 + key * 1.6 - apart - (inc.drive - energy).abs() * 0.8
}

// a song's own bass and treble moved a little toward the middle, in db
pub fn tone(h: &Heard) -> (f32, f32) {
    (((0.45 - h.bass_weight) * 5.0).clamp(-2.0, 2.0), ((0.35 - h.brightness) * 5.0).clamp(-2.0, 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dj::hear::tests::heard;

    fn wish(out: &Heard, parts: bool) -> Wish {
        let swap = if parts { (40_000.0, 90_000.0) } else { (out.ends_ms - 30_000.0, out.ends_ms) };
        Wish { earliest: swap.0 - 15_000.0, swap, parts, wild: 0.6, tricks: true, urge: None, recent: Vec::new(), apart_from: None, likes: Default::default() }
    }

    #[test]
    fn close_tempos_lock_and_land_on_the_big_moment() {
        // the made-up songs come alive on bar 8 and rest from bar 24 to 32
        let (a, b) = (heard(124.0, 120.0, 55.0, 0.0), heard(128.0, 130.0, 55.0, 0.2));
        let mix = plan(&a, &b, &wish(&a, true));
        assert!(mix.matched && (mix.speed() - 124.0 / 128.0).abs() < 0.01, "{mix:?} {}", mix.speed());
        let bar = 60_000.0 / 128.0 * 4.0;
        let landed = (mix.in_cue - 200.0) / bar;
        assert!((landed - landed.round()).abs() < 0.05, "lands off the bar: {landed}");
        assert!([8.0, 32.0].iter().any(|b| (landed - b).abs() < 1.1), "lands at bar {landed}");
        // it hands over on this song's bar too, inside the window
        let left = mix.swap_at() / (60_000.0 / 124.0 * 4.0);
        assert!((left - left.round()).abs() < 0.05 && (40_000.0..=90_000.0).contains(&mix.swap_at()), "{left} {}", mix.swap_at());
        // from start to end it stays near both ends
        let whole = plan(&a, &b, &wish(&a, false));
        assert!(whole.swap_at() > a.ends_ms - 31_000.0 && whole.in_cue < b.length_ms / 4.0 + 1.0, "{whole:?}");
    }

    #[test]
    fn songs_that_cannot_lock_still_mix() {
        let (a, b) = (heard(124.0, 120.0, 55.0, 0.0), heard(97.0, 120.0, 65.4, 0.0));
        let mix = plan(&a, &b, &wish(&a, true));
        assert!(!mix.matched && mix.speed() == 1.0 && !mix.mv.needs_beat());
        // one with no beat at all, faded wherever there's room
        let flat = Heard { length_ms: 100_000.0, ends_ms: 100_000.0, energy: vec![0.6; 100], ..Heard::default() };
        for (x, y) in [(&flat, &b), (&a, &flat), (&flat, &flat)] {
            let mix = plan(x, y, &wish(x, true));
            assert!(mix.out_start >= 25_000.0 && mix.out_start + f64::from(mix.length) * mix.out_beat <= x.ends_ms + 1.0 && mix.in_cue >= f64::from(mix.swap) * mix.in_beat - 1.0 || mix.mv.drops(), "{mix:?}");
        }
    }

    #[test]
    fn the_drop_button_is_quick_and_the_same_move_isnt_used_twice_running() {
        let (a, b) = (heard(124.0, 120.0, 55.0, 0.0), heard(126.0, 120.0, 55.0, 0.0));
        let now = Wish { earliest: 50_000.0, swap: (51_000.0, 60_000.0), urge: Some(Urge::Drop), ..wish(&a, true) };
        let mix = plan(&a, &b, &now);
        assert!(mix.mv.drops() && mix.length <= 8.0 && mix.out_start >= 50_000.0 && mix.swap_at() < 57_000.0, "{mix:?}");
        let first = plan(&a, &b, &wish(&a, true)).mv;
        let second = plan(&a, &b, &Wish { recent: vec![first], ..wish(&a, true) }).mv;
        let third = plan(&a, &b, &Wish { recent: vec![first, second], ..wish(&a, true) }).mv;
        assert!(second != first || third != first, "{first:?} {second:?} {third:?}");
    }

    #[test]
    fn nobody_should_notice_unless_tricks_are_wanted() {
        // ten percent apart and a semitone apart, which each takes half of and a semitone puts right
        let (a, b) = (heard(120.0, 150.0, 55.0, 0.0), heard(131.0, 150.0, 58.27, 0.0));
        let calm = Wish { tricks: false, ..wish(&a, true) };
        let mix = plan(&a, &b, &calm);
        assert!(mix.mv == Move::Seamless && mix.matched && mix.length >= 32.0, "{mix:?}");
        let each = (mix.out_speed, mix.out_speed * mix.speed());
        assert!((each.0 - 1.0).abs() < 0.06 && (each.1 - 1.0).abs() < 0.06 && (each.0 * each.1 - 1.0).abs() < 0.005, "{each:?}");
        assert!(mix.out_start >= calm.earliest && (40_000.0..=90_000.0).contains(&mix.swap_at()));
        if key_steps(a.key.unwrap(), b.key.unwrap()) >= 2 {
            assert_eq!(mix.shift, -1, "{:?} {:?}", a.key_name(), b.key_name());
        }
        // it comes in where the music is already as full as what it takes over from
        assert!((a.energy_around(mix.swap_at(), 6000.0) - b.energy_around(mix.in_cue + 3000.0, 6000.0)).abs() < 0.2);
        // songs whose beats can't meet get a soft fade, and the drop button still drops
        assert_eq!(plan(&a, &heard(97.0, 120.0, 65.4, 0.0), &calm).mv, Move::Dissolve);
        assert!(plan(&a, &b, &Wish { urge: Some(Urge::Drop), ..calm }).mv.drops());
    }

    #[test]
    fn it_lands_so_the_chorus_is_what_people_hear() {
        use crate::dj::hear::{tests::with_a_chorus, Listener, RATE};
        let mut listener = Listener::default();
        listener.feed(&with_a_chorus(RATE, 122.0));
        let (a, b) = (heard(120.0, 150.0, 55.0, 0.0), listener.finish().unwrap());
        let mix = plan(&a, &b, &Wish { tricks: false, ..wish(&a, true) });
        let part = 60_000.0 / 122.0 * 32.0;
        // the first two times round the chorus starts 1 and 3 parts in, and the blend should be done by the end of it
        assert!([1.0, 3.0].iter().any(|c| (-0.6..=0.6).contains(&(mix.in_cue / part - c))), "lands {:.2} parts in, {mix:?}", mix.in_cue / part);
    }

    #[test]
    fn it_leaves_on_chords_that_agree_and_keeps_one_level() {
        let (a, b) = (heard(120.0, 150.0, 55.0, 0.0), heard(124.0, 150.0, 55.0, 0.0));
        let calm = Wish { tricks: false, ..wish(&a, true) };
        let mix = plan(&a, &b, &calm);
        let met = meet(&mix, &a, &b, &[0]).unwrap();
        // four chords over and over: a bar out and nothing agrees, so it should have lined them up
        let off = meet(&Mix { in_cue: mix.in_cue + mix.in_beat * 4.0, ..mix.clone() }, &a, &b, &[0]).unwrap();
        assert!(met.notes > off.notes + 0.1 && met.uneven < 3.0, "{} {} {}", met.notes, off.notes, met.uneven);
        // the best of several songs is chosen by how it meets this one, and always the same way
        let songs = [(Arc::new(heard(97.0, 120.0, 58.27, 0.0)), 0.0), (Arc::new(b), 0.0)];
        assert_eq!(choose(&a, &songs, 0.6, &calm).unwrap().0, 1);
        assert_eq!(choose(&a, &songs, 0.6, &calm).unwrap().1.in_cue, choose(&a, &songs, 0.6, &calm).unwrap().1.in_cue);
    }

    #[test]
    fn a_set_warms_up_peaks_and_comes_down() {
        let at: Vec<f32> = [0.0, 0.4, 0.85, 1.0].iter().map(|p| arc(*p, 0.6, &[])).collect();
        assert!(at[0] < at[1] && at[1] < at[2] && at[3] < at[2]);
        assert!(arc(0.5, 1.0, &[]) > arc(0.5, 0.0, &[]) + 0.4);
        // a drawn night is followed, and a wild song waits for where it was drawn wildest
        let drawn = [1.0, 0.0, 0.0, 1.0];
        assert!(arc(0.0, 0.6, &drawn) > arc(0.5, 0.6, &drawn) + 0.4);
        assert!(saved_for_later(0.9, 0.4, 0.6, &drawn) > 0.3 && saved_for_later(0.9, 1.0, 0.6, &drawn) < 0.01);
        let now = heard(124.0, 60.0, 55.0, 0.0);
        let (close, far) = (heard(126.0, 60.0, 55.0, 0.0), heard(97.0, 60.0, 58.27, 0.0));
        assert!(follows(&now, &close, close.drive, true) > follows(&now, &far, far.drive, true) + 0.4 && follows(&now, &close, 0.5, false) > follows(&now, &far, 0.5, false) + 0.8);
    }

    // two people who sing without a break, in every way one can follow the other: nobody ever hears both, nor the next one before their song
    #[test]
    fn only_one_singer_is_heard_at_a_time() {
        let nonstop = |bpm: f64, long: f64, breath: f64| {
            let h = heard(bpm, 200.0, 55.0, 0.0);
            let lines = (0..((190_000.0 / (long + breath)) as usize)).map(|n| Line { from: 5000.0 + n as f64 * (long + breath), to: 5000.0 + n as f64 * (long + breath) + long, lead: 1.0, notes: [0.28; 12], runs_on: breath < 300.0 }).collect();
            Heard { lines, voiced: true, ..h }
        };
        for (ours, theirs) in [((82.0, 2600.0, 400.0), (85.0, 2300.0, 450.0)), ((82.0, 2900.0, 60.0), (85.0, 3300.0, 60.0)), ((124.0, 3800.0, 700.0), (90.0, 2100.0, 350.0)), ((125.0, 3000.0, 1500.0), (126.0, 5000.0, 900.0))] {
            let (out, inc) = (nonstop(ours.0, ours.1, ours.2), nonstop(theirs.0, theirs.1, theirs.2));
            for (tricks, urge, split) in [(false, None, true), (false, None, false), (true, None, true), (false, Some(Urge::Next), false), (false, Some(Urge::Drop), false)] {
                let wish = Wish { earliest: 40_000.0, swap: (60_000.0, 110_000.0), parts: true, wild: 0.6, tricks, urge, recent: Vec::new(), apart_from: split.then_some(0.0), likes: Default::default() };
                let planned = plan(&out, &inc, &wish);
                // and the same with parts that weren't ready in time
                for m in [planned.whole(), planned] {
                    let sings = |h: &Heard, ms: f64| h.line_at(ms).is_some();
                    let both = (0..((m.length + m.carry + 2.0) * 10.0) as usize).filter(|n| {
                        let b = *n as f32 / 10.0;
                        let [a, t] = m.singers(b);
                        a * t > 0.12 && sings(&out, m.out_start + f64::from(b) * m.out_beat) && sings(&inc, m.in_cue + f64::from(b - m.swap) * m.in_beat)
                    }).count();
                    assert!(both < 6, "{both} tenths of a beat, {ours:?} into {theirs:?}, {tricks} {urge:?} {split}: {:?} {} {:?} {:?}", m.mv, m.length, m.hands, m.hush);
                }
            }
        }
    }

    // two songs somebody named, from what was kept of them, and where their singers meet in every way of mixing them
    #[test]
    #[ignore = "needs MOCHY_OUT and MOCHY_IN, two kept hearings"]
    fn the_singers_of_two_kept_songs() {
        let read = |v: &str| -> Heard { serde_json::from_slice(&std::fs::read(std::env::var(v).unwrap()).unwrap()).unwrap() };
        let (out, inc) = (read("MOCHY_OUT"), read("MOCHY_IN"));
        for (wild, urge, split) in [(0.6, None, true), (0.6, None, false), (0.6, Some(Urge::Next), false)] {
            for from in [60_000.0, 90_000.0, 120_000.0, 150_000.0] {
                let wish = Wish { earliest: from, swap: (from + 5000.0, from + 55_000.0), parts: true, wild, tricks: false, urge, recent: Vec::new(), apart_from: split.then_some(0.0), likes: Default::default() };
                let m = plan(&out, &inc, &wish);
                let voice = |incoming: bool, b: f32| m.hands.map_or_else(|| clarity(&m.knobs(incoming, b)), |h| h.gains(incoming, b)[super::super::split::VOICE]);
                let row = |incoming: bool| (0..=m.length as usize + m.carry as usize).map(|b| { let b = b as f32; let ms = if incoming { m.in_cue + f64::from(b - m.swap) * m.in_beat } else { m.out_start + f64::from(b) * m.out_beat }; (voice(incoming, b) * if incoming { inc.sings(ms) } else { out.sings(ms) } * 9.0).round().clamp(0.0, 9.0).to_string() }).collect::<String>();
                println!("{urge:?} split {split}: {:?} {} beats at {:.0} s into {:.0} s, swap {}, rude {:.2} matched {}\n  ours   {}\n  theirs {}", m.mv, m.length, m.out_start / 1000.0, m.in_cue / 1000.0, m.swap, m.rude, m.matched, row(false), row(true));
            }
        }
    }
}
