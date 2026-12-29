// beat this! (francesco foscarin, jan schlüter and gerhard widmer, 2024), which counts a song's beats and says which of them start a bar, run here in plain rust so it's the same on every device
// it's shown half a minute at a time, 128 bands from 30 hz to 11 khz fifty times a second, and says for each of those moments how much of a beat and of a first beat it is

use super::hear::RATE;
use super::scnet::{by_rows, Flat, SIDE};
use super::split::hands;
use realfft::{num_complex::Complex32, RealFftPlanner, RealToComplex};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};

static MODEL: &[u8] = include_bytes!("../../assets/models/beats.bin");

// moments a second
pub const PACE: usize = 50;
const BANDS: usize = 128;
const WINDOW: usize = 1024;
const STEP: usize = RATE as usize / PACE;
// moments it's shown at once, and how many at each end it can't be sure about yet
const PIECE: usize = 1500;
const EDGE: usize = 6;
// every head looks at this many numbers of each moment
const HEAD: usize = 32;
const DEEP: usize = 512;

struct Page(&'static [u8]);

impl Page {
    fn floats(&mut self, n: usize) -> Vec<f32> {
        let (now, rest) = self.0.split_at(n * 4);
        self.0 = rest;
        now.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    fn flat(&mut self, into: usize, out: usize, add: bool) -> Flat {
        let scale = self.floats(out);
        let (now, rest) = self.0.split_at(into * out);
        self.0 = rest;
        let weights: Vec<f32> = now.chunks_exact(out).flat_map(|row| row.iter().zip(&scale).map(|(w, s)| f32::from(*w as i8) * s)).collect();
        let add = if add { self.floats(out) } else { Vec::new() };
        Flat::of(&weights, into, out, &add)
    }

    fn block(&mut self, deep: usize) -> Block {
        let heads = deep / HEAD;
        Block {
            before: self.floats(deep),
            ask: self.flat(deep, deep * 3, false),
            gate: self.flat(deep, heads, true),
            out: self.flat(deep, deep, false),
            between: self.floats(deep),
            wide: self.flat(deep, deep * 4, true),
            back: self.flat(deep * 4, deep, true),
        }
    }
}

// every moment looks at every other one, and is then thought over by itself, both added to what it was
struct Block {
    before: Vec<f32>,
    ask: Flat,
    gate: Flat,
    out: Flat,
    between: Vec<f32>,
    wide: Flat,
    back: Flat,
}

struct Net {
    level: (Vec<f32>, Vec<f32>),
    first: Flat,
    front: Vec<([Block; 2], Flat)>,
    join: Flat,
    blocks: Vec<Block>,
    last: Vec<f32>,
    head: Vec<f32>,
    add: Vec<f32>,
}

impl Net {
    fn load() -> Self {
        let mut p = Page(MODEL);
        Self {
            level: (p.floats(BANDS), p.floats(BANDS)),
            first: p.flat(12, 32, true),
            front: [32, 64, 128].map(|deep| ([p.block(deep), p.block(deep)], p.flat(6 * deep, 2 * deep, true))).into(),
            join: p.flat(1024, DEEP, true),
            blocks: (0..6).map(|_| p.block(DEEP)).collect(),
            last: p.floats(DEEP),
            head: p.floats(DEEP * 2),
            add: p.floats(2),
        }
    }
}

// e to the x for anything up to 0 and a little over, in a shape the compiler turns into wide instructions
#[inline(always)]
fn exp(x: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0;
    let x = x.max(-87.0);
    let whole = x * std::f32::consts::LOG2_E + ROUND;
    let n = whole - ROUND;
    let r = (x - n * 0.693_145_75) - n * 1.428_606_8e-6;
    let p = ((((8.333_334e-3 * r + 4.166_666_8e-2) * r + 0.166_666_67) * r + 0.5) * r + 1.0) * r + 1.0;
    p * f32::from_bits(((whole.to_bits() as i32 - ROUND.to_bits() as i32 + 127) as u32) << 23)
}

fn gelu(all: &mut [f32]) {
    for v in all {
        let x = *v;
        let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
        let t = 1.0 / (1.0 + 0.327_591_1 * z);
        let tail = ((((1.061_405_4 * t - 1.453_152) * t + 1.421_413_8) * t - 0.284_496_74) * t + 0.254_829_6) * t * exp(-z * z);
        let erf = (1.0 - tail).copysign(x);
        *v = 0.5 * x * (1.0 + erf);
    }
}

// each row brought to one length, then every number of it by its own amount
fn normed(x: &[f32], by: &[f32]) -> Vec<f32> {
    let deep = by.len();
    let mut out = Vec::with_capacity(x.len());
    for row in x.chunks_exact(deep) {
        let long = (deep as f32).sqrt() / row.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
        out.extend(row.iter().zip(by).map(|(v, g)| v * g * long));
    }
    out
}

fn through(flat: &Flat, rows: usize, a: &[f32]) -> Vec<f32> {
    let mut c = flat.begun(rows);
    let out = c.len() / rows;
    flat.add(0..a.len() / rows, rows, a, a.len() / rows, &mut c, out);
    c
}

// how much of its attention each moment gives to every other, all of a row together being one
fn shares(score: &mut [f32], len: usize) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // safety: the processor was just asked
        return unsafe { shares_wide(score, len) };
    }
    shares_any(score, len);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn shares_wide(score: &mut [f32], len: usize) {
    shares_any(score, len);
}

#[inline(always)]
fn shares_any(score: &mut [f32], len: usize) {
    let scale = 1.0 / (HEAD as f32).sqrt();
    for row in score.chunks_exact_mut(len) {
        // a few side by side, which is quicker and as exact
        let mut most = [f32::MIN; 16];
        let mut chunks = row.chunks_exact(16);
        chunks.by_ref().for_each(|c| most.iter_mut().zip(c).for_each(|(a, b)| *a = if *b > *a { *b } else { *a }));
        let most = most.iter().chain(chunks.remainder()).fold(f32::MIN, |a, b| a.max(*b));
        let mut sums = [0.0f32; 16];
        let mut chunks = row.chunks_exact_mut(16);
        chunks.by_ref().for_each(|c| c.iter_mut().zip(&mut sums).for_each(|(s, sum)| { *s = exp((*s - most) * scale); *sum += *s; }));
        let mut sum = sums.iter().sum::<f32>();
        chunks.into_remainder().iter_mut().for_each(|s| { *s = exp((*s - most) * scale); sum += *s; });
        let part = 1.0 / sum;
        row.iter_mut().for_each(|s| *s *= part);
    }
}

impl Block {
    // sequences of so many moments one after another, each looked at by itself
    fn run(&self, x: &mut [f32], len: usize) {
        let deep = self.before.len();
        let all = x.len() / (len * deep);
        let hands = hands();
        // a few long ones share out their heads, and many short ones are shared out themselves
        let heads = if all >= hands { 1 } else { hands };
        let each = all.div_ceil(hands);
        std::thread::scope(|s| {
            for part in x.chunks_mut(each * len * deep) {
                s.spawn(move || {
                    for x in part.chunks_mut(len * deep) {
                        self.look(x, len, heads);
                    }
                    // in pieces small enough to stay close by
                    for x in part.chunks_mut(96 * deep) {
                        let rows = x.len() / deep;
                        let mut wide = through(&self.wide, rows, &normed(x, &self.between));
                        gelu(&mut wide);
                        x.iter_mut().zip(through(&self.back, rows, &wide)).for_each(|(x, v)| *x += v);
                    }
                });
            }
        });
    }

    fn look(&self, x: &mut [f32], len: usize, hands: usize) {
        let deep = self.before.len();
        let heads = deep / HEAD;
        let calm = normed(x, &self.before);
        let (asked, gates) = (through(&self.ask, len, &calm), through(&self.gate, len, &calm));
        let gate_wide = gates.len() / len;
        let seen: Vec<Mutex<Vec<f32>>> = (0..heads).map(|_| Mutex::new(Vec::new())).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || loop {
            let h = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if h >= heads {
                break;
            }
            let part = |which: usize| -> Vec<f32> { asked.chunks_exact(deep * 3).flat_map(|row| row[which * deep + h * HEAD..][..HEAD].iter().copied()).collect() };
            let (mut q, mut k, v) = (part(0), part(1), part(2));
            turn(&mut q);
            turn(&mut k);
            let mut out = vec![0.0; len * HEAD];
            const ROWS: usize = 64;
            let mut score = vec![0.0; ROWS.min(len) * len];
            for (n, (q, out)) in q.chunks(ROWS * HEAD).zip(out.chunks_mut(ROWS * HEAD)).enumerate() {
                let rows = q.len() / HEAD;
                let score = &mut score[..rows * len];
                by_rows([rows, HEAD, len], q, &k, true, score);
                shares(score, len);
                by_rows([rows, len, HEAD], score, &v, false, out);
                for (i, row) in out.chunks_exact_mut(HEAD).enumerate() {
                    let gate = 1.0 / (1.0 + (-gates[(n * ROWS + i) * gate_wide + h]).exp());
                    row.iter_mut().for_each(|v| *v *= gate);
                }
            }
            *seen[h].lock().expect("nothing panics here") = out;
        };
        std::thread::scope(|s| {
            for _ in 1..hands.min(heads) {
                s.spawn(work);
            }
            work();
        });
        let mut joined = vec![0.0; len * deep];
        for (h, out) in seen.into_iter().enumerate() {
            let out = out.into_inner().expect("nothing panics here");
            joined.chunks_exact_mut(deep).zip(out.chunks_exact(HEAD)).for_each(|(row, part)| row[h * HEAD..(h + 1) * HEAD].copy_from_slice(part));
        }
        x.iter_mut().zip(through(&self.out, len, &joined)).for_each(|(x, v)| *x += v);
    }
}

// where each moment is, turned into the numbers themselves, pair by pair at speeds of their own
fn turn(rows: &mut [f32]) {
    let speed: [f32; HEAD / 2] = std::array::from_fn(|i| 1.0 / 10_000f32.powf(2.0 * i as f32 / HEAD as f32));
    for (n, row) in rows.chunks_exact_mut(HEAD).enumerate() {
        for (pair, speed) in row.chunks_exact_mut(2).zip(speed) {
            let (sin, cos) = (n as f32 * speed).sin_cos();
            (pair[0], pair[1]) = (pair[0] * cos - pair[1] * sin, pair[1] * cos + pair[0] * sin);
        }
    }
}

// a few bands at a time folded into one, each moment with the ones beside it, bands by moments by channels in and out
fn fold(x: &[f32], deep: usize, len: usize, step: usize, flat: &Flat, out_deep: usize) -> Vec<f32> {
    let bands = x.len() / (deep * len);
    let mut out = vec![0.0; bands / step * len * out_deep];
    for (f, out) in out.chunks_exact_mut(len * out_deep).enumerate() {
        let mut beside = Vec::with_capacity(len * step * deep);
        for t in 0..len {
            (0..step).for_each(|k| beside.extend_from_slice(&x[((f * step + k) * len + t) * deep..][..deep]));
        }
        flat.start(out);
        flat.threes(0, &beside, step * deep, out);
        gelu(out);
    }
    out
}

// bands by moments to moments by bands and back
fn swapped(x: &[f32], deep: usize, inner: usize) -> Vec<f32> {
    let outer = x.len() / (deep * inner);
    let mut out = Vec::with_capacity(x.len());
    for i in 0..inner {
        (0..outer).for_each(|o| out.extend_from_slice(&x[(o * inner + i) * deep..][..deep]));
    }
    out
}

impl Net {
    // how much of a beat and of a first beat each moment is, over 0 when it's more likely than not
    fn run(&self, look: &[f32]) -> Vec<[f32; 2]> {
        let len = look.len() / BANDS;
        let mut x = vec![0.0; look.len()];
        for (t, moment) in look.chunks_exact(BANDS).enumerate() {
            moment.iter().enumerate().for_each(|(f, v)| x[f * len + t] = v * self.level.0[f] + self.level.1[f]);
        }
        let mut x = fold(&x, 1, len, 4, &self.first, 32);
        let mut deep = 32;
        for ([over, along], down) in &self.front {
            let bands = x.len() / (len * deep);
            let mut by_moment = swapped(&x, deep, len);
            over.run(&mut by_moment, bands);
            x = swapped(&by_moment, deep, bands);
            along.run(&mut x, len);
            x = fold(&x, deep, len, 2, down, deep * 2);
            deep *= 2;
        }
        let bands = x.len() / (len * deep);
        let mut all = vec![0.0; len * deep * bands];
        for (t, row) in all.chunks_exact_mut(deep * bands).enumerate() {
            for f in 0..bands {
                x[(f * len + t) * deep..][..deep].iter().enumerate().for_each(|(c, v)| row[c * bands + f] = *v);
            }
        }
        let mut x = through(&self.join, len, &all);
        for block in &self.blocks {
            block.run(&mut x, len);
        }
        normed(&x, &self.last)
            .chunks_exact(DEEP)
            .map(|row| {
                let [a, b]: [f32; 2] = std::array::from_fn(|o| self.add[o] + row.iter().enumerate().map(|(i, v)| v * self.head[i * 2 + o]).sum::<f32>());
                [a + b, b]
            })
            .collect()
    }
}

// the picture it's shown, drawn as a song comes in
pub struct Look {
    held: Vec<f32>,
    begun: bool,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    // for every band the first of the bins it hears and how well it hears each
    bands: Vec<(usize, Vec<f32>)>,
    pub seen: Vec<f32>,
}

impl Default for Look {
    fn default() -> Self {
        // slaney's scale, even up to a khz and by the same factor from there on
        let (even, factor) = (200.0 / 3.0, 6.4f32.ln() / 27.0);
        let place = |hz: f32| if hz < 1000.0 { hz / even } else { 15.0 + (hz / 1000.0).ln() / factor };
        let hz = |p: f32| if p < 15.0 { p * even } else { 1000.0 * ((p - 15.0) * factor).exp() };
        let (from, to) = (place(30.0), place(11_000.0));
        let edge: Vec<f32> = (0..BANDS + 2).map(|i| hz(from + (to - from) * i as f32 / (BANDS + 1) as f32)).collect();
        let bins = WINDOW / 2 + 1;
        let bands = (0..BANDS)
            .map(|b| {
                let hears = |bin: usize| { let f = bin as f32 * RATE as f32 / WINDOW as f32; ((f - edge[b]) / (edge[b + 1] - edge[b])).min((edge[b + 2] - f) / (edge[b + 2] - edge[b + 1])).max(0.0) };
                let first = (0..bins).find(|b| hears(*b) > 0.0).unwrap_or(0);
                (first, (first..bins).map(hears).take_while(|v| *v > 0.0).collect())
            })
            .collect();
        Self { held: Vec::new(), begun: false, fft: RealFftPlanner::new().plan_fft_forward(WINDOW), window: (0..WINDOW).map(|i| 0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos()).collect(), bands, seen: Vec::new() }
    }
}

impl Look {
    pub fn feed(&mut self, samples: &[f32]) {
        self.held.extend_from_slice(samples);
        if !self.begun {
            if self.held.len() <= WINDOW / 2 {
                return;
            }
            // the first moment is looked at with the song's start mirrored before it
            self.begun = true;
            let before: Vec<f32> = self.held[1..=WINDOW / 2].iter().rev().copied().collect();
            self.held.splice(0..0, before);
        }
        let mut spectrum: Vec<Complex32> = self.fft.make_output_vec();
        let mut at = 0;
        while self.held.len() - at >= WINDOW {
            let mut real: Vec<f32> = self.held[at..at + WINDOW].iter().zip(&self.window).map(|(v, w)| v * w).collect();
            // only fails on wrong lengths, and these are the planner's own
            let _ = self.fft.process(&mut real, &mut spectrum);
            let size: Vec<f32> = spectrum.iter().map(|c| c.norm() / (WINDOW as f32).sqrt()).collect();
            self.seen.extend(self.bands.iter().map(|(first, hears)| (1.0 + 1000.0 * hears.iter().zip(&size[*first..]).map(|(a, b)| a * b).sum::<f32>()).ln()));
            at += STEP;
        }
        self.held.drain(..at);
    }

    // the whole song's beats and first beats, moment by moment
    pub fn count(self) -> Vec<[f32; 2]> {
        // the big tables are only in memory while they're used, and by one song at a time
        static BUSY: Mutex<()> = Mutex::new(());
        let _one = BUSY.lock();
        let net = Net::load();
        let len = self.seen.len() / BANDS;
        let mut out = vec![[f32::MIN; 2]; len];
        let step = PIECE - 2 * EDGE;
        let mut from = -(EDGE as isize);
        loop {
            // the last piece reaches back, so it isn't a short one that has little to go by
            let at = from.min(len as isize + EDGE as isize - PIECE as isize).max(-(EDGE as isize));
            let long = PIECE.min(len + 2 * EDGE);
            let mut look = vec![0.0; long * BANDS];
            for (t, row) in look.chunks_exact_mut(BANDS).enumerate() {
                if let Some(seen) = usize::try_from(at + t as isize).ok().and_then(|t| self.seen.get(t * BANDS..(t + 1) * BANDS)) {
                    row.copy_from_slice(seen);
                }
            }
            for (t, said) in net.run(&look).into_iter().enumerate().skip(EDGE).take(long - 2 * EDGE) {
                let t = (at + t as isize) as usize;
                if t < len && out[t][0] == f32::MIN {
                    out[t] = said;
                }
            }
            from += step as isize;
            if from + (EDGE as isize) >= len as isize {
                return out;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_a_made_up_song() {
        let song = crate::dj::hear::tests::made_up(RATE, 126.0, 60.0, 55.0, 0.1);
        let mut look = Look::default();
        song.chunks(4000).for_each(|c| look.feed(c));
        let began = std::time::Instant::now();
        let said = look.count();
        println!("a minute took {:?}", began.elapsed());
        let peaks = |which: usize| -> Vec<f32> { (3..said.len() - 3).filter(|t| said[*t][which] > 0.0 && (t - 3..=t + 3).all(|n| said[n][which] <= said[*t][which])).map(|t| t as f32 / PACE as f32).collect() };
        let (beats, firsts) = (peaks(0), peaks(1));
        let beat = 60.0 / 126.0;
        assert!((115..=130).contains(&beats.len()), "{}", beats.len());
        let off = beats.iter().map(|b| { let n = (b - 0.1) / beat; (n - n.round()).abs() * beat }).fold(0.0, f32::max);
        assert!(off < 0.05, "{off}");
        assert!((26..=33).contains(&firsts.len()), "{firsts:?}");
    }

    // against the numbers the python one gives for the same picture, kept in a file
    #[test]
    #[ignore = "needs a picture and its answers in MOCHY_COUNT"]
    fn the_same_as_the_original() {
        let file = |name: &str| -> Vec<f32> { std::fs::read(format!("{}/{name}", std::env::var("MOCHY_COUNT").unwrap())).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect() };
        let (look, beat, first) = (file("look.f32"), file("beat.f32"), file("down.f32"));
        let began = std::time::Instant::now();
        let said = Net::load().run(&look);
        println!("{} moments took {:?}", said.len(), began.elapsed());
        let off = |which: usize, right: &[f32]| said.iter().zip(right).map(|(a, b)| (a[which] - b).abs()).fold(0.0f32, f32::max);
        let same = |which: usize, right: &[f32]| said.iter().zip(right).filter(|(a, b)| (a[which] > 0.0) == (**b > 0.0)).count() as f32 / right.len() as f32;
        println!("furthest off {} {}, agree {} {}", off(0, &beat), off(1, &first), same(0, &beat), same(1, &first));
        assert!(same(0, &beat) > 0.98 && same(1, &first) > 0.98);
    }
}
