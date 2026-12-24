// what a dj decides, which song comes next, the part of it worth playing and the one hand-over that suits the two best (from the phone's CrossmixPlanner.kt, which only ever mixes ends into beginnings)

use super::hear::{key_steps, Grid, Heard};
use super::moves::{ramp, Knobs, Move, Use, PICKED};

// the next song may be bent this far to meet the beat, a little over one note's worth of tempo
const MOST_BEND: f64 = 0.08;
// and this far when both songs meet each other halfway
const SHARED_BEND: f64 = 0.12;
// score lost for every beat of two voices clearly heard at once, enough to outweigh any move
const CLASH: f32 = 0.35;
const LONGEST: f64 = 16_000.0;
const LONGEST_CALM: f64 = 24_000.0;
const LONGEST_LOOSE: f64 = 8_500.0;
// a hand-over nobody should notice takes its time
const LONGEST_SEAMLESS: f64 = 34_000.0;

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

    pub fn knobs(&self, incoming: bool, beat: f32) -> Knobs {
        let mut k = self.mv.knobs(incoming, beat, self.length, self.swap, self.quick);
        Move::part_voices(incoming, beat, self.length, self.swap, self.part, &mut k);
        k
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
}

fn voice(h: &Heard, from: f64, to: f64) -> f32 {
    let (a, b) = ((from.max(0.0) / 1000.0) as usize, (to.max(0.0) / 1000.0) as usize);
    let at = |s: usize| h.vocal.get(s).copied().unwrap_or(0.0) * 0.85;
    (a..=b.max(a)).map(at).sum::<f32>() / (b.max(a) - a + 1) as f32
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
    if !out.steady() || !inc.steady() {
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
            _ => None,
        };
    }
    if wish.seamless() {
        // the long even blend whenever the beats can be laid together, and a soft fade when they can't
        return match mv {
            Move::Seamless => Some(1.0),
            Move::SilkBlend if !matched => Some(0.5),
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
    (k.gain * k.mid * words * body).max(0.0)
}

// beats of two voices both clearly heard through the mix as it would play, and the share of it both sing
fn clash(mix: &Mix, out: &Heard, inc: &Heard) -> (f32, f32) {
    let (mut heard, mut shared) = (0.0, 0.0);
    for step in 0..=(mix.length as usize + mix.mv.tail()) {
        let beat = step as f32;
        let sings = |h: &Heard, ms: f64| h.vocal.get((ms.max(0.0) / 1000.0) as usize).copied().unwrap_or(0.0) * 0.85;
        let a = sings(out, mix.out_start + f64::from(beat) * mix.out_beat);
        let b = sings(inc, mix.in_cue + f64::from(beat - mix.swap) * mix.in_beat);
        if beat < mix.length && a > 0.5 && b > 0.5 {
            shared += 1.0;
        }
        heard += clarity(&mix.knobs(false, beat)) * clarity(&mix.knobs(true, beat)) * a * b;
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
                at += 4.0 * g.period;
            }
        }
    }
    found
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
            let worth = if wish.seamless() {
                let good = (inc.energy_around(*ms + 25_000.0, 50_000.0) - song_energy(inc)) * 0.9 - rise.abs() * 1.2;
                good - depth * if best { 0.08 } else { 0.45 }
            } else if best { moment(inc, *ms) * 1.5 - depth * 0.08 } else { moment(inc, *ms) * 0.5 - depth * 0.45 };
            (*ms, phrase + section + worth)
        })
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.truncate(if wish.seamless() { 28 } else { 12 });
    found.push((inc.starts_ms, if best { -0.6 } else { 0.7 }));
    found
}

// the one hand-over that suits these two best, always the same for the same two songs and wish
pub fn plan(out: &Heard, inc: &Heard, wish: &Wish) -> Mix {
    let seamless = wish.seamless();
    let tempo = tempo(out, inc, wish.bend());
    let shift = if seamless { key_shift(out, inc) } else { 0 };
    let keys = if shift == 0 { keys(out, inc) } else { Some(1) };
    let calm = tempo.is_some() && out.drive.max(inc.drive) < 0.45;
    let lands = landings(inc, wish);
    let rise = lands.iter().take(1).map(|(ms, _)| inc.energy_around(ms + 2500.0, 4000.0) - inc.energy_around(ms - 2500.0, 4000.0)).fold(0.0, f32::max);
    let lift = inc.drive - out.drive + if wish.parts { rise * 0.5 } else { 0.0 };
    let quick = out.bpm.is_some_and(|b| b >= 118.0);
    let mut best: Option<(f32, Mix)> = None;
    for (swap_ms, grid, phrase) in if out.steady() { exits(out, wish) } else { Vec::new() } {
        let singing = voice(out, swap_ms - 8000.0, swap_ms);
        // the music dropping away at the swap is a natural seam, and mid-line is a rude place to leave
        let falls = (out.energy_around(swap_ms - 3000.0, 4000.0) - out.energy_around(swap_ms + 3000.0, 4000.0)).clamp(-0.3, 0.5);
        let mut leaving = phrase as f32 / 8.0 * 0.9 + falls * 0.6 - voice(out, swap_ms - 500.0, swap_ms + 500.0) * 0.25;
        if seamless {
            // not while a line is being sung, and not where this song changes by itself
            let steps = (out.energy_around(swap_ms - 6000.0, 8000.0) - out.energy_around(swap_ms + 6000.0, 8000.0)).abs();
            leaving = phrase as f32 / 8.0 * 0.6 - voice(out, swap_ms - 6000.0, swap_ms + 6000.0) * 0.9 - steps * 0.6;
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
                let swap = mv.swap(length);
                let start = swap_ms - swap as f64 * grid.period;
                let end = start + length as f64 * grid.period;
                let whole = length as f64 * grid.period;
                if start < wish.earliest || end > out.ends_ms - 150.0 || (wish.urge == Some(Urge::Drop) && length > 8) {
                    continue;
                }
                if !mv.drops() && !overlap_fits(length, whole, tempo.is_some(), calm, mv == Move::Seamless || seamless) {
                    continue;
                }
                // calm songs breathe in long blends, busy ones in short ones, and clashing keys shouldn't share for long
                let mut long = (length as f32 / mv.lengths()[mv.lengths().len() - 1] as f32 - 0.5) * (0.6 - out.drive.max(inc.drive)) * 0.6;
                if seamless {
                    // the longer it takes the less there is to notice, unless the keys rub
                    long = if keys.is_some_and(|k| k >= 3) { -0.012 } else { 0.012 } * (whole / 1000.0) as f32;
                } else if keys.is_some_and(|k| k >= 3) && !mv.drops() && length > 8 {
                    long -= 0.3;
                }
                for (land, worth) in &lands {
                    let near = inc.grid(*land);
                    let locked = tempo.as_ref().zip(near).map(|(t, g)| (g.period / t.factor, g)).filter(|(beat, _)| (beat / grid.period - 1.0).abs() <= wish.bend() + 0.01);
                    if mv.needs_beat() && locked.is_none() {
                        continue;
                    }
                    let in_beat = locked.map_or(grid.period, |l| l.0);
                    let cue = locked.map_or(*land, |(_, g)| g.snap(*land));
                    let run_up = if mv.drops() { 0.0 } else { swap as f64 * in_beat };
                    if cue - run_up < 0.0 {
                        continue;
                    }
                    let mut mix = Mix { mv, length: length as f32, swap: swap as f32, quick, out_start: start, out_beat: grid.period, in_cue: cue, in_beat, matched: locked.is_some(), part: 0.0, out_speed: 1.0, shift };
                    if seamless && mix.matched {
                        // both meet halfway, each of them half as far from its own tempo
                        mix.out_speed = (grid.period / in_beat).sqrt() as f32;
                    }
                    // an instrumental run-up is what to bring in under one that sings
                    let under = if mv.drops() { 0.0 } else { voice(inc, cue - run_up, cue) * (0.25 + voice(out, start, swap_ms) * 0.9) };
                    let mut base = fit + leaving + long + worth - under - worn;
                    if seamless {
                        // the two should sound as full and as deep as each other where they meet, and without a shared beat they should have as little drumming as possible
                        let (here, there) = (swap_ms, cue + 4000.0);
                        let full = |h: &Heard, ms: f64| h.energy_around(ms, 12_000.0) * (0.5 + 0.5 * h.drive);
                        base -= (full(out, here) - full(inc, there)).abs() * 1.4 + (out.bass_around(here, 12_000.0) - inc.bass_around(there, 12_000.0)).abs() * 0.6;
                        if !mix.matched {
                            base -= out.bass_around(here, 8000.0).min(inc.bass_around(cue, 8000.0)) * 1.5 + full(out, here) * 0.6;
                        }
                    }
                    if best.as_ref().is_some_and(|(b, _)| base <= *b) {
                        continue;
                    }
                    let (beats, shared) = clash(&mix, out, inc);
                    let mut lost = beats * CLASH * if seamless { 1.0 / (length as f32 / 16.0).max(1.0) } else { 1.0 };
                    if lost > 0.08 && !mv.drops() && !matches!(mv, Move::FarAway | Move::Dampen) {
                        let apart = Mix { part: (shared / 0.5).clamp(0.35, 1.0), ..mix.clone() };
                        let parted = clash(&apart, out, inc).0 * CLASH * if seamless { 1.0 / (length as f32 / 16.0).max(1.0) } else { 1.0 } + 0.3;
                        if parted < lost {
                            (mix, lost) = (apart, parted);
                        }
                    }
                    if best.as_ref().is_none_or(|(b, _)| base - lost > *b) {
                        best = Some((base - lost, mix));
                    }
                }
            }
        }
    }
    best.map_or_else(|| loose(out, inc, wish, lands[0].0), |b| b.1)
}

// no beat to count on, this song sinks under a filter while the next comes up through it, where this one is quietest
fn loose(out: &Heard, inc: &Heard, wish: &Wish, land: f64) -> Mix {
    let (mv, beats) = (if wish.seamless() { Move::SilkBlend } else { Move::FilterSweep }, 16usize);
    let left = (out.ends_ms - wish.earliest).max(1000.0);
    let beat = LONGEST_LOOSE.min(left) / beats as f64;
    let swap = mv.swap(beats) as f64;
    let last = (out.ends_ms - beats as f64 * beat).max(wish.earliest);
    let (from, to) = ((wish.swap.0 - swap * beat).clamp(wish.earliest, last), (wish.swap.1 - swap * beat).clamp(wish.earliest, last));
    let start = if wish.urge.is_some() || to - from < 1000.0 {
        from
    } else {
        let tries = ((to - from) / 1000.0) as usize;
        let cost = |i: usize| out.energy_around(from + i as f64 * 1000.0 + swap * beat, 4000.0) + voice(out, from + i as f64 * 1000.0, from + i as f64 * 1000.0 + swap * beat) * 0.3;
        from + (0..=tries).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(0) as f64 * 1000.0
    };
    // with no bars to land on, the second where most happens will do
    let land = if inc.steady() || !(wish.parts || wish.urge.is_some()) {
        land
    } else {
        let last = ((inc.ends_ms - 50_000.0).min(inc.length_ms * 0.75) / 1000.0).max(0.0) as usize;
        (0..=last).max_by(|a, b| moment(inc, *a as f64 * 1000.0).total_cmp(&moment(inc, *b as f64 * 1000.0))).unwrap_or(0) as f64 * 1000.0
    };
    Mix { mv, length: beats as f32, swap: swap as f32, quick: false, out_start: start, out_beat: beat, in_cue: land.max(inc.starts_ms + swap * beat), in_beat: beat, matched: false, part: 0.0, out_speed: 1.0, shift: 0 }
}

// how full of energy the set should be this far through it (0 to 1), warming up, building, peaking and coming down, moved up or down by the slider
pub fn arc(progress: f32, wild: f32) -> f32 {
    const SHAPE: [(f32, f32); 6] = [(0.0, 0.35), (0.25, 0.5), (0.5, 0.65), (0.75, 0.95), (0.88, 1.0), (1.0, 0.5)];
    let p = progress.clamp(0.0, 1.0);
    let at = SHAPE.windows(2).find(|w| p <= w[1].0).map_or(0.5, |w| w[0].1 + (w[1].1 - w[0].1) * ramp(p, w[0].0, w[1].0));
    (0.12 + 0.68 * wild + (at - 0.65) * 0.7).clamp(0.05, 1.0)
}

// how well a song follows this one at this point of the set
pub fn follows(out: &Heard, inc: &Heard, energy: f32, tricks: bool) -> f32 {
    let bend = if tricks { MOST_BEND } else { SHARED_BEND };
    let beat = match (out.bpm, inc.bpm, tempo(out, inc, bend)) {
        (Some(a), Some(b), Some(t)) => 1.0 - (a / (b * t.factor as f32) - 1.0).abs() / bend as f32 * 0.4,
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
        Wish { earliest: swap.0 - 15_000.0, swap, parts, wild: 0.6, tricks: true, urge: None, recent: Vec::new() }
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
        assert_eq!(plan(&a, &heard(97.0, 120.0, 65.4, 0.0), &calm).mv, Move::SilkBlend);
        assert!(plan(&a, &b, &Wish { urge: Some(Urge::Drop), ..calm }).mv.drops());
    }

    #[test]
    fn a_set_warms_up_peaks_and_comes_down() {
        let at: Vec<f32> = [0.0, 0.4, 0.85, 1.0].iter().map(|p| arc(*p, 0.6)).collect();
        assert!(at[0] < at[1] && at[1] < at[2] && at[3] < at[2]);
        assert!(arc(0.5, 1.0) > arc(0.5, 0.0) + 0.4);
        let now = heard(124.0, 60.0, 55.0, 0.0);
        let (close, far) = (heard(126.0, 60.0, 55.0, 0.0), heard(97.0, 60.0, 58.27, 0.0));
        assert!(follows(&now, &close, close.drive, true) > follows(&now, &far, far.drive, true) + 0.4 && follows(&now, &close, 0.5, false) > follows(&now, &far, 0.5, false) + 0.8);
    }
}
