// the moves a dj hands over with, each filled in from the beat alone so it always sounds the same (the phone's CrossmixStyles.kt, the ones it picks by itself)

use std::f32::consts::PI;

pub const OPEN: f32 = 20_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deck {
    Live,
    // length and the beat it began on, in beats
    Loop(f32, f32),
    // the same, but going round for as long as it's wanted, and only once its own beats have played
    Hold(f32, f32),
    SpinBack(f32),
    TapeStop(f32),
}

// every knob at one moment, the defaults being the song untouched
#[derive(Clone, Copy, Debug)]
pub struct Knobs {
    pub gain: f32,
    pub low_cut: f32,
    pub high_cut: f32,
    pub resonance: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    // 1 is the bass gone, for the side that doesn't own the low end
    pub bass_cut: f32,
    pub echo: f32,
    pub echo_beats: f32,
    pub echo_again: f32,
    pub echo_tone: f32,
    pub reverb: f32,
    pub reverb_size: f32,
    pub pan: f32,
    pub width: f32,
    // how far whatever sits in the middle of the body, which is mostly the singer, is taken out
    pub centre: f32,
    pub noise: f32,
    pub noise_hz: f32,
    pub deck: Deck,
}

impl Default for Knobs {
    fn default() -> Self {
        Self { gain: 1.0, low_cut: 0.0, high_cut: OPEN, resonance: 0.707, low: 1.0, mid: 1.0, high: 1.0, bass_cut: 0.0, echo: 0.0, echo_beats: 0.75, echo_again: 0.45, echo_tone: 0.6, reverb: 0.0, reverb_size: 0.84, pan: 0.0, width: 1.0, centre: 0.0, noise: 0.0, noise_hz: 1000.0, deck: Deck::Live }
    }
}

// when a move may be picked, any time or only into a rise or a fall in energy
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Everyday,
    Lift,
    Fall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    // long and even, the one nobody should notice
    Seamless,
    // for beats that can't meet, this one's drums go first and the rest rings away as the next comes up on its own bar
    Dissolve,
    SilkBlend,
    BassSwap,
    FilterSweep,
    HarmonicGlide,
    FarAway,
    Dampen,
    EchoOut,
    VocalHandoff,
    DropCut,
    HighPassLift,
    Backspin,
    LoopRoll,
    RiserBuild,
    ThunderDrop,
    TapeStop,
    PowerDown,
    Downlifter,
    // one song by itself, wound up over sixteen beats and let go
    BuildUp,
}

use Move::*;

pub const PICKED: [Move; 19] = [Seamless, Dissolve, SilkBlend, BassSwap, FilterSweep, HarmonicGlide, FarAway, Dampen, EchoOut, VocalHandoff, DropCut, HighPassLift, Backspin, LoopRoll, RiserBuild, ThunderDrop, TapeStop, PowerDown, Downlifter];

impl Move {
    pub fn name(self) -> &'static str {
        match self {
            Seamless => "Seamless blend",
            Dissolve => "Dissolve",
            SilkBlend => "Smooth blend",
            BassSwap => "Bass swap",
            FilterSweep => "Filter sweep",
            HarmonicGlide => "Harmonic blend",
            FarAway => "Drift away",
            Dampen => "Step back",
            EchoOut => "Echo out",
            VocalHandoff => "Vocal hand-over",
            DropCut => "Drop",
            HighPassLift => "Lift",
            Backspin => "Backspin",
            LoopRoll => "Loop roll",
            RiserBuild => "Riser",
            ThunderDrop => "Big drop",
            TapeStop => "Tape stop",
            PowerDown => "Power down",
            Downlifter => "Come down",
            BuildUp => "Build up",
        }
    }

    // only for songs whose beats lock together
    pub fn needs_beat(self) -> bool {
        matches!(self, Seamless | BassSwap | HarmonicGlide | DropCut)
    }

    // brings the next song in once this one is gone, a drop
    pub fn drops(self) -> bool {
        matches!(self, EchoOut | VocalHandoff | DropCut | HighPassLift | Backspin | LoopRoll | RiserBuild | ThunderDrop | TapeStop | PowerDown)
    }

    // lengths that suit it, in beats
    pub fn lengths(self) -> &'static [usize] {
        match self {
            Seamless => &[16, 32, 64],
            BassSwap => &[8, 16, 32],
            HarmonicGlide | RiserBuild => &[16, 32],
            EchoOut | VocalHandoff | Backspin | TapeStop => &[4, 8],
            PowerDown => &[8],
            BuildUp => &[16],
            _ => &[8, 16],
        }
    }

    // beats the outgoing song keeps ringing after it has handed over
    pub fn tail(self) -> usize {
        match self {
            EchoOut | ThunderDrop => 12,
            Dissolve => 6,
            VocalHandoff | PowerDown | Downlifter | FarAway => 8,
            Dampen => 6,
            RiserBuild => 4,
            _ => 0,
        }
    }

    pub fn when(self) -> Use {
        match self {
            HighPassLift | Backspin | LoopRoll | RiserBuild | ThunderDrop | BuildUp => Use::Lift,
            TapeStop | PowerDown | Downlifter => Use::Fall,
            _ => Use::Everyday,
        }
    }

    // the beat the bass changes hands and the next song's landing is heard
    pub fn swap(self, length: usize) -> usize {
        if self.drops() {
            length
        } else if matches!(self, Seamless | Dissolve) {
            length / 2
        } else {
            length - (length / 2).min(8)
        }
    }

    pub fn knobs(self, incoming: bool, beat: f32, length: f32, swap: f32, quick: bool) -> Knobs {
        let mut k = Knobs::default();
        let p = (beat / length).clamp(0.0, 1.0);
        let share = (swap / length).clamp(0.1, 1.0);
        // sends stop the moment the song has gone, only what's already ringing carries on
        let fed = || cut_at(beat, length + 0.01).max(0.0);
        match (self, incoming) {
            (Seamless, _) => {
                // each part of the sound changes hands on its own, hats first and then the body, and what one song gives up the other takes, so the whole never gets louder, quieter or thinner
                let (high, body) = (smooth(ramp(p, 0.0, 0.6)), smooth(ramp(p, 0.2, 0.8)));
                let hand = if incoming { fade_in } else { fade_out };
                (k.high, k.mid, k.low) = (hand(high), hand(body), hand(smooth(ramp(p, 0.3, 0.7))));
                if !incoming {
                    k.gain = 1.0 - ramp(beat, length - 0.5, length);
                }
            }
            (Dissolve, false) => {
                let gone = smooth(ramp(p, 0.0, 0.42));
                (k.high, k.low) = (fade_out(gone), fade_out(gone));
                k.high_cut = sweep(ramp(p, 0.1, 0.8), OPEN, 1100.0);
                k.reverb = 0.4 * smooth(ramp(p, 0.08, 0.5)) * fed();
                k.reverb_size = 0.9;
                k.gain = fade_out(smooth(ramp(p, 0.3, 0.95)));
            }
            (Dissolve, true) => {
                k.gain = fade_in(smooth(ramp(p, 0.12, 0.55)));
                k.high = fade_in(smooth(ramp(p, 0.2, 0.5)));
            }
            (SilkBlend, false) => {
                k.gain = if beat <= swap { 1.0 } else { fade_out(ramp(beat, swap, length)) };
                k.high_cut = sweep(ramp(beat, swap, length).powf(0.8), OPEN, 1600.0);
            }
            (SilkBlend, true) => {
                k.gain = fade_in(ramp(beat, 0.0, swap));
                k.low_cut = entry_cut(p, 900.0, 0.8 * share);
            }
            (BassSwap, false) => {
                k.gain = if beat <= swap { 1.0 } else { fade_out(ramp(beat, swap, length)) };
                k.high_cut = sweep(ramp(p, 0.3, 1.0), OPEN, 2200.0);
            }
            (BassSwap, true) => {
                k.gain = fade_in(ramp(beat, 0.0, swap));
                k.low_cut = entry_cut(p, 520.0, 0.9 * share);
            }
            (FilterSweep, false) => {
                k.high_cut = sweep(p.powf(0.6), OPEN, 300.0);
                k.resonance = 0.707 + 0.15 * (PI * p).sin();
                k.gain = fade_out(ramp(p, 0.6, 1.0));
            }
            (FilterSweep, true) => {
                k.low_cut = entry_cut(p, 1200.0, 0.6);
                k.gain = fade_in(ramp(p, 0.0, 0.5));
            }
            (HarmonicGlide, false) => {
                k.mid = 1.0 - 0.4 * ramp(p, 0.3, 0.7);
                k.high_cut = sweep(ramp(p, 0.4, 1.0), OPEN, 8000.0);
                k.gain = if beat <= swap { 1.0 } else { fade_out(ramp(beat, swap, length)) };
            }
            (HarmonicGlide, true) => {
                k.mid = 0.5 + 0.5 * ramp(p, 0.3, 0.7);
                k.gain = fade_in(ramp(beat, 0.0, swap));
                k.low_cut = entry_cut(p, 320.0, 0.8 * share);
            }
            (FarAway, false) => {
                k.recede(smooth(ramp(p, 0.0, 0.8)), if quick { 1.0 } else { -1.0 }, 1.0);
                k.gain *= fade_out(ramp(p, 0.55, 1.0));
            }
            (FarAway, true) => {
                k.gain = fade_in(ramp(p, 0.0, 0.3));
                k.low_cut = entry_cut(p, 700.0, 0.5);
            }
            (Dampen, false) => {
                k.recede(0.85 * smooth(ramp(p, 0.0, 0.35)), 0.0, 0.6);
                k.gain *= fade_out(ramp(p, 0.4, 1.0));
            }
            (Dampen, true) => {
                k.gain = fade_in(ramp(p, 0.0, 0.3));
                k.low_cut = entry_cut(p, 500.0, 0.4);
            }
            (EchoOut, false) => {
                k.echo_beats = 1.0;
                k.echo = ramp(beat, length - 1.0, length - 0.05) * fed();
                k.echo_tone = 0.55;
                k.high_cut = sweep(ramp(beat, length - 1.0, length), OPEN, 9000.0);
                k.gain = cut_at(beat, length);
            }
            (EchoOut, true) => {
                k.gain = entry(beat, length, 0.5);
                k.low_cut = sweep(ramp(beat, length, length + 2.0), 420.0, 0.0);
            }
            (VocalHandoff, false) => {
                k.reverb = 0.7 * ramp(beat, length - 1.0, length) * cut_at(beat, length + 1.0).max(0.0);
                k.reverb_size = 0.88;
                k.gain = cut_at(beat, length + 0.5);
                k.high_cut = sweep(ramp(beat, length - 1.0, length + 0.5), OPEN, 3000.0);
            }
            (VocalHandoff, true) => {
                k.gain = entry(beat, length, 1.0);
                k.low_cut = sweep(ramp(beat, length, length + 2.0), 300.0, 0.0);
            }
            (DropCut, false) => {
                k.low_cut = sweep(ramp(beat, length - 2.0, length), 20.0, 650.0);
                k.gain = cut_at(beat, length);
            }
            (DropCut, true) => k.gain = entry(beat, length, 0.03),
            (HighPassLift, false) => {
                k.low_cut = sweep(p.powf(1.4), 20.0, 1900.0);
                k.resonance = 0.9;
                k.reverb = 0.25 * p;
                k.gain = cut_at(beat, length);
            }
            (HighPassLift, true) => k.gain = entry(beat, length, 0.25),
            (Backspin, false) => {
                let t = ramp(beat, length - if quick { 1.5 } else { 2.0 }, length);
                if t > 0.0 {
                    k.deck = Deck::SpinBack(t);
                }
                k.high_cut = sweep(t, OPEN, 2400.0);
                k.gain = cut_at(beat, length);
            }
            (Backspin | TapeStop, true) => k.gain = entry(beat, length, 0.12),
            (LoopRoll, false) => {
                k.deck = roll(beat, length - 4.0);
                k.low_cut = sweep(ramp(beat, length - 8.0, length), 20.0, 1300.0);
                k.gain = cut_at(beat, length);
            }
            (LoopRoll, true) => k.gain = entry(beat, length, 0.06),
            (RiserBuild, false) => {
                k.noise = 0.3 * ramp(p, 0.2, 1.0).powf(1.6) * cut_at(beat, length);
                k.noise_hz = sweep(ramp(p, 0.2, 1.0), 350.0, 9000.0);
                k.low_cut = sweep(ramp(p, 0.3, 1.0), 20.0, 850.0);
                k.reverb = 0.35 * ramp(p, 0.4, 1.0) * fed();
                k.gain = cut_at(beat, length);
            }
            (RiserBuild, true) => {
                k.gain = entry(beat, length, 0.03);
                k.low = 1.0 + 0.18 * (1.0 - ramp(beat, length, length + 1.0));
            }
            (ThunderDrop, false) => {
                k.low = 1.0 - ramp(beat, length - 2.0, length - 1.0);
                k.echo = 0.7 * ramp(beat, length - 2.0, length - 0.5) * fed();
                k.echo_again = 0.55;
                k.reverb = 0.45 * ramp(beat, length - 2.0, length) * fed();
                k.gain = cut_at(beat, length);
            }
            (ThunderDrop, true) => {
                k.gain = entry(beat, length, 0.03);
                k.low = 1.0 + 0.25 * (1.0 - ramp(beat, length, length + 1.0));
            }
            (TapeStop, false) => {
                let t = ramp(beat, length - if quick { 3.0 } else { 2.0 }, length);
                if t > 0.0 {
                    k.deck = Deck::TapeStop(t);
                }
                k.high_cut = sweep(t, OPEN, 1600.0);
                k.gain = cut_at(beat, length);
            }
            (PowerDown, false) => {
                let t = ramp(beat, length - 4.0, length);
                if t > 0.0 {
                    k.deck = Deck::TapeStop(t);
                }
                k.high_cut = sweep(t, OPEN, 900.0);
                k.reverb = 0.5 * t * fed();
                k.gain = cut_at(beat, length);
            }
            (PowerDown, true) => {
                k.gain = entry(beat, length, 2.0);
                k.low_cut = sweep(ramp(beat, length, length + 4.0), 650.0, 0.0);
            }
            (Downlifter, false) => {
                k.noise = 0.22 * (1.0 - ramp(p, 0.05, 0.6)) * ramp(p, 0.0, 0.05);
                k.noise_hz = sweep(ramp(p, 0.0, 0.6), 7000.0, 280.0);
                k.high_cut = sweep(ramp(p, 0.0, 0.8), OPEN, 600.0);
                k.reverb = 0.45 * ramp(p, 0.1, 0.7);
                k.gain = fade_out(ramp(p, 0.2, 1.0));
            }
            (Downlifter, true) => {
                k.gain = fade_in(ramp(p, 0.3, 1.0));
                k.high_cut = sweep(ramp(p, 0.3, 1.0), 1800.0, OPEN);
            }
            (BuildUp, _) if beat < length => {
                k.noise = 0.26 * p.powf(1.6);
                k.noise_hz = sweep(p, 350.0, 9000.0);
                // under somebody's words only the kick is taken away, and nothing is chopped
                k.low_cut = sweep(p, 20.0, if quick { 210.0 } else { 700.0 });
                k.reverb = 0.25 * ramp(p, 0.4, 1.0);
                if !quick {
                    k.deck = roll(beat, length - 4.0);
                }
            }
            (BuildUp, _) => k.low = 1.0 + 0.2 * (1.0 - ramp(beat, length, length + 2.0)),
        }
        if self == BuildUp {
            return k;
        }
        // only one kick at a time, the low end changes hands over the half beat that ends on the swap
        if !self.drops() {
            // and over a whole bar when nobody should notice
            let handed = if self == Seamless { ramp(beat, swap - 2.0, swap + 2.0) } else if self == Dissolve && !incoming { ramp(p, 0.1, 0.35) } else { ramp(beat, swap - 0.5, swap) };
            k.bass_cut = if incoming { 1.0 - handed } else { handed };
        }
        if incoming && beat < 0.0 {
            return Knobs { gain: 0.0, ..k };
        }
        if !incoming {
            let feed = cut_at(beat, length + 1.0);
            (k.echo, k.reverb, k.noise) = (k.echo * feed, k.reverb * feed, k.noise * feed);
        }
        k
    }

    // where two songs would sing over each other their voices get bands of their own, as far as amount says they do
    pub fn part_voices(incoming: bool, beat: f32, length: f32, swap: f32, amount: f32, k: &mut Knobs) {
        let a = amount.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let p = (beat / length).clamp(0.0, 1.0);
        if !incoming {
            // only the singer steps back, the band around them plays on
            k.centre = 0.85 * a * smooth(ramp(beat, 0.0, swap * 0.9));
            k.high_cut = k.high_cut.min(sweep(a * smooth(ramp(p, 0.2, 0.7)), OPEN, 3500.0));
            k.gain *= 1.0 - a * smooth(ramp(beat, swap, swap + (length - swap) * 0.6));
        } else if beat >= 0.0 {
            let open_by = (swap / length).clamp(0.1, 1.0);
            k.centre = 0.85 * a * (1.0 - smooth(ramp(p, open_by * 0.6, open_by)));
        }
    }
}

impl Knobs {
    // smaller, darker and further off
    fn recede(&mut self, d: f32, side: f32, room: f32) {
        if d <= 0.0 {
            return;
        }
        self.gain *= 10f32.powf(-0.6 * d.powf(1.25));
        self.high_cut = self.high_cut.min(sweep(d.powf(0.85), OPEN, 950.0));
        self.resonance += (0.62 - self.resonance) * d;
        self.mid *= 1.0 - 0.4 * d;
        self.width *= 1.0 - 0.8 * d;
        self.pan = side * 0.6 * d;
        self.reverb = self.reverb.max(0.3 * room * d);
    }
}

// a beat, then half, quarter and eighth beats, speeding up into the drop
fn roll(beat: f32, from: f32) -> Deck {
    if beat < from {
        return Deck::Live;
    }
    let step = ((beat - from) as i32).clamp(0, 3);
    Deck::Loop(1.0 / (1 << step) as f32, from + step as f32)
}

pub(super) fn ramp(x: f32, a: f32, b: f32) -> f32 {
    if b <= a { f32::from(x >= b) } else { ((x - a) / (b - a)).clamp(0.0, 1.0) }
}

pub fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

pub fn fade_out(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * PI / 2.0).cos()
}

pub fn fade_in(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * PI / 2.0).sin()
}

// full until then, gone a sixteenth of a beat later, so it lands on the beat but never clicks
fn cut_at(beat: f32, at: f32) -> f32 {
    1.0 - ramp(beat, at - 0.0625, at)
}

fn entry(beat: f32, at: f32, over: f32) -> f32 {
    fade_in(ramp(beat, at, at + over))
}

// the next song's hats and air first, its body let in quickly toward the end
fn entry_cut(p: f32, top: f32, open_by: f32) -> f32 {
    let left = 1.0 - ramp(p, 0.0, open_by);
    if left <= 0.0 { 0.0 } else { 20.0 * (top / 20.0).powf(left.powf(0.35)) }
}

// the way ears hear a filter move
fn sweep(t: f32, from: f32, to: f32) -> f32 {
    if t <= 0.0 {
        return from;
    }
    if t >= 1.0 || (to <= 0.0 && t >= 0.98) {
        return to;
    }
    let (a, b) = (from.max(20.0), to.max(20.0));
    a * (b / a).powf(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_move_hands_over() {
        for mv in PICKED {
            for length in mv.lengths() {
                let (l, s) = (*length as f32, mv.swap(*length) as f32);
                for quick in [false, true] {
                    let at = |incoming, beat| mv.knobs(incoming, beat, l, s, quick);
                    // this song whole at the start and gone at the end, the next one the other way round
                    assert!(at(false, 0.0).gain > 0.95 && at(true, -0.1).gain == 0.0, "{mv:?}");
                    assert!(at(false, l + 0.6).gain < 0.01, "{mv:?} {}", at(false, l + 0.6).gain);
                    let end = at(true, l + 8.0);
                    assert!(end.gain > 0.99 && end.low_cut < 21.0 && end.high_cut > 19_000.0 && end.bass_cut == 0.0 && end.echo == 0.0, "{mv:?} {end:?}");
                    // never two kicks at once, and never neither for long
                    for step in 0..(length * 8) {
                        let beat = step as f32 / 8.0;
                        let bass = |k: Knobs| k.gain * (1.0 - k.bass_cut);
                        assert!(bass(at(false, beat)).min(bass(at(true, beat))) < 0.55, "{mv:?} at {beat}");
                        assert!(at(false, beat).gain.is_finite() && at(true, beat).high_cut >= 20.0);
                    }
                }
            }
        }
        // a build up leaves the song playing as it was
        let after = BuildUp.knobs(false, 18.5, 16.0, 16.0, false);
        assert!(after.gain == 1.0 && after.low == 1.0 && after.deck == Deck::Live && after.noise == 0.0);
    }
}
