// hands on the music: scratching, echo, and the voice, drums, bass and music turned off and on, all fitted to the beat
// it sits right before the speaker, so what a finger does is heard at once

use super::decode::WIDE;
use crate::dj::deck::limit;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

// each frame on its way to the speaker carries the parts after its channels, whether they're known, and the beat it's on
pub(crate) const EXTRA: usize = WIDE - 2 + 1;
const FRAME: usize = WIDE + 1;
// frames that have the parts, and ones that already had everything done to them in a mix
pub(crate) const WHOLE: f32 = 0.0;
pub(crate) const DONE: f32 = 2.0;
// how far ahead of the speaker a push on the record can reach
const REACH_SECS: f32 = 0.35;

// what the screen asks for and what the speaker answers
pub(crate) struct Touch {
    on: AtomicBool,
    parts: AtomicU32,
    singer: AtomicU32,
    hold: AtomicBool,
    spin: AtomicU32,
    echo: AtomicU32,
    beat_secs: AtomicU32,
    // the voice, drums, bass and music as loud as the person likes them, and the only ones heard while they want to know what one is
    levels: [AtomicU32; 4],
    alone: AtomicU32,
    // how much of each part comes through right now, how loud it is, and the beat, for the picture
    heard: AtomicU32,
    loud: AtomicU32,
    beat: AtomicU32,
}

impl Default for Touch {
    fn default() -> Self {
        Self { on: AtomicBool::new(false), parts: AtomicU32::new(0b1111), singer: bits(1.0), hold: AtomicBool::new(false), spin: bits(0.0), echo: bits(0.0), beat_secs: bits(0.5), levels: std::array::from_fn(|_| bits(1.0)), alone: AtomicU32::new(0b1111), heard: AtomicU32::new(u32::MAX), loud: AtomicU32::new(0), beat: bits(-1.0) }
    }
}

fn bits(v: f32) -> AtomicU32 {
    AtomicU32::new(v.to_bits())
}

fn read(v: &AtomicU32) -> f32 {
    f32::from_bits(v.load(Ordering::Relaxed))
}

fn write(v: &AtomicU32, to: f32) {
    if to.is_finite() {
        v.store(to.to_bits(), Ordering::Relaxed);
    }
}

impl Touch {
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn turn(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            self.rest();
        }
    }

    // nobody sings or plays along
    pub fn rest(&self) {
        self.want([true; 4]);
        self.sing(1.0);
        self.hand(None);
        self.ring(0.0);
    }

    // the voice, drums, bass and music, each heard or not from the next beat on
    pub fn want(&self, parts: [bool; 4]) {
        self.parts.store(parts.iter().enumerate().map(|(i, on)| u32::from(*on) << i).sum(), Ordering::Relaxed);
    }

    // how much of the singer stays, 0 to 1
    pub fn sing(&self, much: f32) {
        write(&self.singer, much.clamp(0.0, 1.0));
    }

    // each part's own loudness, 1 being as it was made, and which ones may be heard at all
    pub fn level(&self, parts: [f32; 4], alone: [bool; 4]) {
        self.levels.iter().zip(parts).for_each(|(l, v)| write(l, v.clamp(0.0, 2.0)));
        self.alone.store(alone.iter().enumerate().map(|(i, on)| u32::from(*on) << i).sum(), Ordering::Relaxed);
    }

    fn liked(&self) -> [f32; 4] {
        let alone = self.alone.load(Ordering::Relaxed);
        std::array::from_fn(|p| if alone >> p & 1 == 1 { read(&self.levels[p]) } else { 0.0 })
    }

    // how loud the voice, drums, bass and music are in the song itself, nothing while they aren't known
    pub fn loud(&self) -> [f32; 4] {
        self.loud.load(Ordering::Relaxed).to_le_bytes().map(|v| f32::from(v) / 255.0)
    }

    // a hand on the record and how fast it's turning it, 1 being the song's own speed
    pub fn hand(&self, speed: Option<f32>) {
        write(&self.spin, speed.unwrap_or(0.0).clamp(-5.0, 5.0));
        self.hold.store(speed.is_some(), Ordering::Relaxed);
    }

    pub fn ring(&self, echo: f32) {
        write(&self.echo, echo.clamp(0.0, 1.0));
    }

    pub fn tempo(&self, beat_secs: f32) {
        write(&self.beat_secs, beat_secs.clamp(0.25, 1.2));
    }

    pub fn heard(&self) -> [f32; 4] {
        self.heard.load(Ordering::Relaxed).to_le_bytes().map(|v| f32::from(v) / 255.0)
    }

    // the beat that's playing, none while it isn't known
    pub fn beat(&self) -> Option<f32> {
        Some(read(&self.beat)).filter(|b| *b >= 0.0)
    }

    // each part's gain once it has settled, for a mix that has to be made ahead
    pub fn gains(&self) -> [f32; 4] {
        let (parts, liked) = (self.parts.load(Ordering::Relaxed), self.liked());
        std::array::from_fn(|p| if parts >> p & 1 == 1 { liked[p] * if p == 0 { read(&self.singer) } else { 1.0 } } else { 0.0 })
    }
}

type Frame = [f32; FRAME];

pub(crate) struct Hands {
    rate: f32,
    // how much of the way to go is left after a frame, for a switch, a hand and a singer, and the share of a frame that's under the kick
    ease: [f32; 3],
    step: f32,
    // the last few seconds and the moment to come, by the frame's number since the speaker opened
    past: Vec<Frame>,
    from: u64,
    until: u64,
    active: bool,
    idle: f32,
    gains: [f32; 4],
    to: [f32; 4],
    singer: f32,
    liked: [f32; 4],
    loud: [f32; 4],
    // the hand's own place in the song, how fast it goes, and how much of it is heard
    place: f64,
    speed: f32,
    held: f32,
    held_to: f32,
    gate: f32,
    last_beat: i64,
    last_half: i64,
    // everything under this belongs to the beat while a song's parts aren't known
    low: [[f32; 2]; 2],
    low_held: [[f32; 2]; 2],
    feed: f32,
    echo: Vec<[f32; 2]>,
    echo_at: usize,
    echo_long: usize,
    tone: [f32; 2],
}

impl Hands {
    pub fn new(rate: u32) -> Self {
        let r = rate as f32;
        Self {
            rate: r,
            ease: [0.004, 0.014, 0.22].map(|secs: f32| (-1.0 / (secs * r)).exp()),
            step: 1.0 - (-std::f32::consts::TAU * 170.0 / r).exp(),
            past: vec![[0.0; FRAME]; (rate as usize * 5 / 2).next_power_of_two()],
            from: 0,
            until: 0,
            active: false,
            idle: 0.0,
            gains: [1.0; 4],
            to: [1.0; 4],
            singer: 1.0,
            liked: [1.0; 4],
            loud: [0.0; 4],
            place: 0.0,
            speed: 0.0,
            held: 0.0,
            held_to: 0.0,
            gate: 1.0,
            last_beat: -1,
            last_half: -1,
            low: Default::default(),
            low_held: Default::default(),
            feed: 0.0,
            echo: vec![[0.0; 2]; r as usize],
            echo_at: 0,
            echo_long: (r * 0.375) as usize,
            tone: [0.0; 2],
        }
    }

    // how many more frames it would like to look at than are played, none when there's nothing to do
    pub fn begin(&mut self, touch: &Touch) -> Option<usize> {
        let on = touch.on();
        if !on && !self.active {
            return None;
        }
        if on && !self.active {
            (self.from, self.until) = (u64::MAX, 0);
        }
        self.active = on || self.idle < 4.0 * self.rate;
        if on {
            self.idle = 0.0;
        }
        if !self.active {
            touch.heard.store(u32::MAX, Ordering::Relaxed);
            touch.loud.store(0, Ordering::Relaxed);
            return None;
        }
        Some((self.rate * REACH_SECS) as usize)
    }

    // the queue was emptied, so nothing kept from before it is the song's any more
    pub fn forget(&mut self) {
        (self.from, self.until) = (u64::MAX, 0);
        (self.last_beat, self.last_half) = (-1, -1);
    }

    // takes in what's waiting for the speaker, the first of it being frame number `first`
    pub fn look(&mut self, first: u64, frames: usize, frame: impl Fn(usize) -> Frame) {
        if self.from == u64::MAX {
            (self.from, self.until) = (first, first);
        }
        let mask = self.past.len() as u64 - 1;
        for n in self.until.max(first)..first + frames as u64 {
            self.past[(n & mask) as usize] = frame((n - first) as usize);
        }
        self.until = self.until.max(first + frames as u64);
        // room is left behind the oldest frame, so a slow turn back never runs into the newest
        self.from = self.from.max(self.until.saturating_sub(self.past.len() as u64 - 8));
    }

    fn at(&self, place: f64) -> Frame {
        let place = place.clamp(self.from as f64, self.until.saturating_sub(2).max(self.from) as f64);
        let mask = self.past.len() as u64 - 1;
        let (i, f) = (place as u64, place.fract() as f32);
        let (a, b) = (self.past[(i & mask) as usize], self.past[((i + 1) & mask) as usize]);
        // the last two only say something about the frame, so they aren't between anything
        std::array::from_fn(|c| if c < 8 && i + 1 < self.until { a[c] + (b[c] - a[c]) * f } else { a[c] })
    }

    // the voice and the music, then the drums and the bass, at these gains
    fn apart(f: &Frame, gains: [f32; 4], low: &mut [[f32; 2]; 2], step: f32) -> ([f32; 2], [f32; 2], bool) {
        let known = f[8] > 0.5 && f[8] < 1.5;
        let mut top = [0.0; 2];
        let mut under = [0.0; 2];
        for side in 0..2 {
            let whole = f[side];
            low[0][side] += step * (whole - low[0][side]);
            low[1][side] += step * (low[0][side] - low[1][side]);
            if known {
                let (voice, drums, bass) = (f[2 + side], f[4 + side], f[6 + side]);
                top[side] = voice * gains[0] + (whole - voice - drums - bass) * gains[3];
                under[side] = drums * gains[1] + bass * gains[2];
            } else {
                top[side] = whole - low[1][side];
                under[side] = low[1][side];
            }
        }
        (top, under, known)
    }

    // how much of each part comes through, with everything that has a say in it
    fn through(&self) -> [f32; 4] {
        std::array::from_fn(|p| self.gains[p] * self.liked[p] * if p == 0 { self.singer } else { 1.0 })
    }

    // one frame of the song at this place, with everything the hands do to it
    pub fn frame(&mut self, touch: &Touch, place: f64, pace: f32) -> [f32; 2] {
        let ([quick, hand, slow], step) = (self.ease, self.step);
        let glide = |now: f32, to: f32, k: f32| to + (now - to) * k;
        let f = self.at(place);
        self.idle += 1.0;
        let beat = f[9];
        let holding = touch.hold.load(Ordering::Relaxed);
        let parts = touch.parts.load(Ordering::Relaxed);
        let (whole, half) = if beat >= 0.0 { (beat as i64, (beat * 2.0) as i64) } else { (-1, -1) };
        if whole < 0 || whole != self.last_beat {
            // parts come and go on the beat
            self.last_beat = whole;
            self.to = std::array::from_fn(|p| (parts >> p & 1) as f32);
        }
        if holding {
            if self.held_to == 0.0 && self.held < 0.01 {
                (self.place, self.speed, self.low_held) = (place, 0.0, self.low);
            }
            self.held_to = 1.0;
        } else if half < 0 || half != self.last_half {
            // the song takes over again on the next half beat, right where it would have been
            self.held_to = 0.0;
        }
        self.last_half = half;
        self.held = glide(self.held, self.held_to, quick);
        self.speed = glide(self.speed, if holding { read(&touch.spin) } else { 1.0 }, hand);
        // a scratch is chopped into sixteenths, so it's always in time
        self.gate = glide(self.gate, if beat < 0.0 || (beat * 4.0).fract() < 0.8 { 1.0 } else { 0.0 }, quick);
        self.singer = glide(self.singer, read(&touch.singer), slow);
        for p in 0..4 {
            self.gains[p] = glide(self.gains[p], self.to[p], quick);
        }
        let liked = touch.liked();
        for p in 0..4 {
            self.liked[p] = glide(self.liked[p], liked[p], hand);
        }
        let gains = self.through();
        if f[8] > 0.5 && f[8] < 1.5 {
            let parts = [f[2] + f[3], f[4] + f[5], f[6] + f[7], f[0] + f[1] - (2..8).map(|c| f[c]).sum::<f32>()];
            for p in 0..4 {
                self.loud[p] = parts[p].abs().max(self.loud[p] * slow);
            }
        }
        let (mut top, under, known) = Self::apart(&f, gains, &mut self.low, step);
        if self.held > 0.001 {
            let q = self.at(self.place);
            let mut low = self.low_held;
            let (turned, _, _) = Self::apart(&q, [self.singer, 0.0, 0.0, 1.0], &mut low, step);
            self.low_held = low;
            // a record that's hardly moving is hardly heard
            let loud = self.held * self.gate * (self.speed.abs() * 1.6).min(1.0) * 1.25;
            top = std::array::from_fn(|s| top[s] * (1.0 - self.held) + turned[s] * loud);
            self.place = (self.place + f64::from(self.speed * pace)).clamp(self.from as f64, self.until.max(self.from + 1) as f64 - 1.0);
        }
        let want = read(&touch.echo);
        self.feed = glide(self.feed, want, quick);
        if want == 0.0 && self.feed < 1e-3 && self.tone.iter().all(|t| t.abs() < 1e-4) {
            self.echo_long = ((read(&touch.beat_secs) * 0.75 * self.rate / pace.max(0.25)) as usize).clamp(64, self.echo.len() - 1);
        }
        let read_at = (self.echo_at + self.echo.len() - self.echo_long) % self.echo.len();
        let back = self.echo[read_at];
        let mut out = [0.0; 2];
        for side in 0..2 {
            // each repeat swaps sides and loses some of its top
            self.tone[side] += (back[1 - side] - self.tone[side]) * 0.42 + 1e-20;
            let into = top[side] + if known { f[4 + side] * gains[1] * 0.3 } else { 0.0 };
            self.echo[self.echo_at][side] = into * self.feed * [1.0, 0.7][side] + self.tone[side] * 0.66;
            let v = top[side] * (1.0 - self.feed * 0.3) + under[side] + back[side] * 0.9;
            out[side] = if v.is_finite() { limit(v) } else { 0.0 };
        }
        self.echo_at = (self.echo_at + 1) % self.echo.len();
        out
    }

    // tells the screen what's heard
    pub fn tell(&self, touch: &Touch, place: f64) {
        let f = self.at(place);
        let done = if f[8] > 1.5 { touch.gains() } else { self.through() };
        touch.heard.store(u32::from_le_bytes(done.map(|g| (g.clamp(0.0, 1.0) * 255.0) as u8)), Ordering::Relaxed);
        let known = f[8] > 0.5 && f[8] < 1.5;
        touch.loud.store(u32::from_le_bytes(self.loud.map(|l| if known { (l.sqrt().min(1.0) * 255.0) as u8 } else { 0 })), Ordering::Relaxed);
        write(&touch.beat, f[9]);
    }
}
