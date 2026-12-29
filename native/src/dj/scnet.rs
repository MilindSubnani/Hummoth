// scnet (weinan tong and others, 2024), which tells a song's voice, drums, bass and the rest apart all at once, run here in plain rust so it's the same on every device
// the picture it's given and the ones it gives back are bands by moments, each moment both sides' real and imaginary halves

use super::split::{hands, shared};
use realfft::num_complex::Complex32;
use realfft::RealFftPlanner;

static MODEL: &[u8] = include_bytes!("../../assets/models/scnet.bin");

pub const BANDS: usize = 2049;
// what one moment of a band is, going in and for each of the four coming out
pub const DEEP: usize = 4;
// the order they come out in
pub const DRUMS: usize = 0;
pub const BASS: usize = 1;
pub const VOICE: usize = 3;

const DIMS: [usize; 4] = [DEEP, 32, 64, 128];
// the low, middle and high bands are looked at more and more coarsely: every how many, and how many at a time
const STEPS: [usize; 3] = [1, 4, 16];
const REACH: [usize; 3] = [3, 4, 16];

// how many outputs are worked out side by side
pub(super) const SIDE: usize = 16;

// what every output wants of every input, kept in strips of a few outputs so they're read straight through, then what's added to each
// apple's own routine wants them the other way around, every output of an input together
pub(super) struct Flat {
    into: usize,
    strips: Vec<[f32; SIDE]>,
    add: Vec<f32>,
}

struct Norm(Vec<f32>, Vec<f32>);

// a small detour of its own for every band, added back to what went in
struct Detour {
    before: Norm,
    wide: Flat,
    own: [Vec<f32>; 3],
    add: Vec<f32>,
    after: Norm,
    back: Flat,
}

struct Down {
    bands: Vec<(Flat, Vec<Detour>)>,
    all: Flat,
}

struct Up {
    all: Flat,
    bands: [Flat; 3],
}

struct Memory {
    from: Flat,
    own: Flat,
}

struct Path {
    norm: Norm,
    ways: [Memory; 2],
    out: Flat,
}

pub struct Net {
    down: Vec<Down>,
    paths: Vec<[Path; 2]>,
    up: Vec<Up>,
}

fn half(b: u16) -> f32 {
    let (sign, exp, frac) = (u32::from(b >> 15) << 31, u32::from(b >> 10 & 31), u32::from(b & 1023));
    if exp == 0 {
        return (frac as f32 / 16_777_216.0).copysign(f32::from_bits(sign | 0x3f80_0000));
    }
    f32::from_bits(sign | (exp + 112) << 23 | frac << 13)
}

struct Page(&'static [u8]);

impl Page {
    fn take(&mut self, n: usize) -> Vec<f32> {
        let (now, rest) = self.0.split_at(n * 2);
        self.0 = rest;
        now.chunks_exact(2).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
    }

    fn flat(&mut self, into: usize, out: usize) -> Flat {
        let mut flat = self.strips(into, out);
        flat.add = self.take(out);
        flat
    }

    fn strips(&mut self, into: usize, out: usize) -> Flat {
        assert!(out.is_multiple_of(SIDE));
        let weights = self.take(into * out);
        let strips = if cfg!(target_vendor = "apple") {
            weights.chunks_exact(SIDE).map(|s| std::array::from_fn(|n| s[n])).collect()
        } else {
            (0..out / SIDE).flat_map(|s| weights.chunks_exact(out).map(move |all| std::array::from_fn(|n| all[s * SIDE + n]))).collect()
        };
        Flat { into, strips, add: Vec::new() }
    }

    fn norm(&mut self, n: usize) -> Norm {
        Norm(self.take(n), self.take(n))
    }
}

impl Net {
    pub fn load() -> Self {
        let mut p = Page(MODEL);
        let down = (0..3)
            .map(|e| {
                let (a, b) = (DIMS[e], DIMS[e + 1]);
                let h = b / 4;
                let bands = (0..3)
                    .map(|k| {
                        let first = p.flat(REACH[k] * a, b);
                        let detours = (0..3 - k).map(|_| Detour { before: p.norm(b), wide: p.flat(3 * b, 2 * h), own: [(); 3].map(|()| p.take(h)), add: p.take(h), after: p.norm(h), back: p.flat(h, b) }).collect();
                        (first, detours)
                    })
                    .collect();
                Down { bands, all: p.flat(9 * b, b) }
            })
            .collect();
        let paths = (0..6)
            .map(|i| {
                let c = DIMS[3] * if i % 2 == 1 { 2 } else { 1 };
                [(); 2].map(|()| Path { norm: p.norm(c), ways: [(); 2].map(|()| {
                    let (mut from, own) = (p.strips(c, c * 4), p.strips(c, c * 4));
                    from.add = p.take(c * 4);
                    Memory { from, own }
                }), out: p.flat(2 * c, c) })
            })
            .collect();
        let up = (0..3)
            .map(|d| {
                let (a, b) = (DIMS[3 - d], if d == 2 { DEEP * 4 } else { DIMS[2 - d] });
                Up { all: p.flat(9 * a, 2 * a), bands: REACH.map(|k| p.flat(k * a, b)) }
            })
            .collect();
        Self { down, paths, up }
    }
}

// bands by moments by channels, one after another
pub struct Sheet {
    pub bands: usize,
    pub moments: usize,
    pub deep: usize,
    pub data: Vec<f32>,
}

impl Sheet {
    pub fn empty(bands: usize, moments: usize, deep: usize) -> Self {
        Self { bands, moments, deep, data: vec![0.0; bands * moments * deep] }
    }

    fn row(&self) -> usize {
        self.moments * self.deep
    }

    fn band(&self, f: usize) -> &[f32] {
        &self.data[f * self.row()..(f + 1) * self.row()]
    }
}

// SIDE numbers as the processor holds them
// safety, for all of them: pointers must be good for SIDE numbers, and the processor must have the instructions
trait Lane: Copy {
    unsafe fn read(p: *const f32) -> Self;
    unsafe fn write(self, p: *mut f32);
    // self plus v times w
    unsafe fn plus(self, v: f32, w: Self) -> Self;
}

impl Lane for [f32; SIDE] {
    #[inline(always)]
    unsafe fn read(p: *const f32) -> Self {
        unsafe { p.cast::<Self>().read() }
    }
    #[inline(always)]
    unsafe fn write(self, p: *mut f32) {
        unsafe { p.cast::<Self>().write(self) }
    }
    #[inline(always)]
    unsafe fn plus(self, v: f32, w: Self) -> Self {
        std::array::from_fn(|n| self[n] + v * w[n])
    }
}

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::{__m256, _mm256_fmadd_ps, _mm256_loadu_ps, _mm256_set1_ps, _mm256_storeu_ps};

#[cfg(target_arch = "x86_64")]
impl Lane for [__m256; 2] {
    #[inline(always)]
    unsafe fn read(p: *const f32) -> Self {
        unsafe { [_mm256_loadu_ps(p), _mm256_loadu_ps(p.add(8))] }
    }
    #[inline(always)]
    unsafe fn write(self, p: *mut f32) {
        unsafe {
            _mm256_storeu_ps(p, self[0]);
            _mm256_storeu_ps(p.add(8), self[1]);
        }
    }
    #[inline(always)]
    unsafe fn plus(self, v: f32, w: Self) -> Self {
        unsafe {
            let v = _mm256_set1_ps(v);
            [_mm256_fmadd_ps(v, w[0], self[0]), _mm256_fmadd_ps(v, w[1], self[1])]
        }
    }
}

// a few rows and a strip's worth of outputs at once, which is as much as a processor keeps at hand
// safety: every row of a must have as many numbers as the strip, `apart` from the one before, and every row of c SIDE of them
#[inline(always)]
unsafe fn corner<L: Lane, const ROWS: usize>(a: *const f32, apart: usize, strip: &[[f32; SIDE]], c: *mut f32, c_apart: usize) {
    unsafe {
        let mut sums = [L::read(c); ROWS];
        for (r, sum) in sums.iter_mut().enumerate() {
            *sum = L::read(c.add(r * c_apart));
        }
        for (k, w) in strip.iter().enumerate() {
            let w = L::read(w.as_ptr());
            for (r, sum) in sums.iter_mut().enumerate() {
                *sum = sum.plus(*a.add(r * apart + k), w);
            }
        }
        for (r, sum) in sums.iter().enumerate() {
            sum.write(c.add(r * c_apart));
        }
    }
}

// safety: as above, for this many rows and all the strips' outputs
#[inline(always)]
unsafe fn corners<L: Lane>(rows: usize, a: *const f32, apart: usize, flat: &Flat, places: std::ops::Range<usize>, c: *mut f32, c_apart: usize) {
    for (s, strip) in flat.strips.chunks_exact(flat.into).enumerate() {
        let strip = &strip[places.clone()];
        let mut r = 0;
        while r < rows {
            unsafe {
                let (a, c) = (a.add(r * apart), c.add(r * c_apart + s * SIDE));
                r += match rows - r {
                    1 => { corner::<L, 1>(a, apart, strip, c, c_apart); 1 }
                    2 => { corner::<L, 2>(a, apart, strip, c, c_apart); 2 }
                    3 => { corner::<L, 3>(a, apart, strip, c, c_apart); 3 }
                    4 => { corner::<L, 4>(a, apart, strip, c, c_apart); 4 }
                    5 => { corner::<L, 5>(a, apart, strip, c, c_apart); 5 }
                    _ => { corner::<L, 6>(a, apart, strip, c, c_apart); 6 }
                };
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn corners_wide(rows: usize, a: *const f32, apart: usize, flat: &Flat, places: std::ops::Range<usize>, c: *mut f32, c_apart: usize) {
    unsafe { corners::<[__m256; 2]>(rows, a, apart, flat, places, c, c_apart) }
}

#[cfg(target_arch = "x86_64")]
fn wide() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
}

// an iphone has a part of its processor just for this, many times quicker than the rest of it, that only apple's own library reaches
#[cfg(target_vendor = "apple")]
#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn cblas_sgemm(order: i32, turn_a: i32, turn_b: i32, m: i32, n: i32, k: i32, alpha: f32, a: *const f32, lda: i32, b: *const f32, ldb: i32, beta: f32, c: *mut f32, ldc: i32);
}

// two tables of numbers by each other, `sizes` being the rows of the first, what they share and the columns of the result, the second lying on its side or not
pub(super) fn by_rows(sizes: [usize; 3], a: &[f32], b: &[f32], turned: bool, c: &mut [f32]) {
    let [rows, shared, wide] = sizes;
    assert!(a.len() >= rows * shared && b.len() >= shared * wide && c.len() >= rows * wide);
    #[cfg(target_vendor = "apple")]
    // safety: the lengths were just checked
    unsafe {
        let n = |n: usize| n as i32;
        cblas_sgemm(101, 111, if turned { 112 } else { 111 }, n(rows), n(wide), n(shared), 1.0, a.as_ptr(), n(shared), b.as_ptr(), n(if turned { shared } else { wide }), 0.0, c.as_mut_ptr(), n(wide));
    }
    #[cfg(not(target_vendor = "apple"))]
    // safety: the lengths were just checked
    unsafe {
        let (across, down) = if turned { (1, shared as isize) } else { (wide as isize, 1) };
        matrixmultiply::sgemm(rows, shared, wide, 1.0, a.as_ptr(), shared as isize, 1, b.as_ptr(), across, down, 0.0, c.as_mut_ptr(), wide as isize, 1);
    }
}

impl Flat {
    // from a table of every input's outputs, with room made up to a whole strip
    pub(super) fn of(weights: &[f32], into: usize, out: usize, add: &[f32]) -> Self {
        let wide = out.next_multiple_of(SIDE);
        let mut strips = vec![[0.0; SIDE]; into * wide / SIDE];
        for (i, row) in weights.chunks_exact(out).enumerate() {
            for (s, part) in row.chunks(SIDE).enumerate() {
                let at = if cfg!(target_vendor = "apple") { i * wide / SIDE + s } else { s * into + i };
                strips[at][..part.len()].copy_from_slice(part);
            }
        }
        let mut all = add.to_vec();
        all.resize(wide, 0.0);
        Self { into, strips, add: all }
    }

    // so many rows with nothing in them yet but what's always added
    pub(super) fn begun(&self, rows: usize) -> Vec<f32> {
        self.add.repeat(rows)
    }

    // adds to every row of c what these inputs of it, from the rows of a, make of it, the rows lying this far apart
    pub(super) fn add(&self, places: std::ops::Range<usize>, rows: usize, a: &[f32], apart: usize, c: &mut [f32], c_apart: usize) {
        let out = self.strips.len() / self.into * SIDE;
        assert!(rows > 0 && places.end <= self.into && a.len() >= (rows - 1) * apart + places.len() && c.len() >= (rows - 1) * c_apart + out && c_apart >= out);
        let (a, c) = (a.as_ptr(), c.as_mut_ptr());
        #[cfg(target_vendor = "apple")]
        // safety: the lengths were just checked
        unsafe {
            let n = |n: usize| n as i32;
            // it won't have rows that lie over each other, so those go a part at a time
            for from in places.clone().step_by(apart) {
                let weights = self.strips.as_ptr().cast::<f32>().add(from * out);
                // by rows, nothing turned
                cblas_sgemm(101, 111, 111, n(rows), n(out), n(apart.min(places.end - from)), 1.0, a.add(from - places.start), n(apart), weights, n(out), 1.0, c, n(c_apart));
            }
        }
        #[cfg(not(target_vendor = "apple"))]
        // safety: the lengths were just checked, and the processor is asked whether it has what the wide one needs
        unsafe {
            #[cfg(target_arch = "x86_64")]
            if wide() {
                return corners_wide(rows, a, apart, self, places, c, c_apart);
            }
            corners::<[f32; SIDE]>(rows, a, apart, self, places, c, c_apart);
        }
    }

    pub(super) fn start(&self, c: &mut [f32]) {
        c.chunks_exact_mut(self.add.len()).for_each(|c| c.copy_from_slice(&self.add));
    }

    // each moment with the one before and after it, for the third of the inputs that's this far in
    pub(super) fn threes(&self, skip: usize, a: &[f32], deep: usize, c: &mut [f32]) {
        let (n, out) = (a.len() / deep, self.add.len());
        self.add(skip + deep..skip + 3 * deep, 1, a, deep, c, out);
        self.add(skip..skip + 3 * deep, n - 2, a, deep, &mut c[out..], out);
        self.add(skip..skip + 2 * deep, 1, &a[(n - 2) * deep..], deep, &mut c[(n - 1) * out..], out);
    }
}

// tanh to within a few millionths, in a shape the compiler turns into wide instructions
#[inline(always)]
fn tanh(x: f32) -> f32 {
    let x = x.clamp(-7.9, 7.9);
    let q = x * x;
    let p = ((((((-2.760_768_5e-16 * q + 2.000_188e-13) * q - 8.604_672e-11) * q + 5.122_297e-8) * q + 1.485_722_4e-5) * q + 6.372_619_3e-4) * q + 4.893_524_6e-3) * x;
    p / (((1.198_258_4e-6 * q + 1.185_347_1e-4) * q + 2.268_434_6e-3) * q + 4.893_525e-3)
}

#[inline(always)]
fn share(x: f32) -> f32 {
    0.5 + 0.5 * tanh(0.5 * x)
}

// x times how likely a bell curve is to fall below it
#[inline(always)]
fn gelu(x: f32) -> f32 {
    let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let tail = ((((1.061_405_4 * t - 1.453_152) * t + 1.421_413_8) * t - 0.284_496_74) * t + 0.254_829_6) * t * (-z * z).exp();
    if x >= 0.0 { x * (1.0 - 0.5 * tail) } else { x * 0.5 * tail }
}

// the first half of every row, let through as far as the second half says
#[inline(always)]
fn gated(rows: &[f32], out: &mut [f32], deep: usize) {
    for (from, to) in rows.chunks_exact(deep * 2).zip(out.chunks_exact_mut(deep)) {
        let (a, b) = from.split_at(deep);
        to.iter_mut().zip(a.iter().zip(b)).for_each(|(o, (a, b))| *o = a * share(*b));
    }
}

impl Norm {
    // to no middle and a spread of one over everything there is, then each channel's own size and place
    fn run(&self, x: &mut [f32]) {
        let row = x.len().min(4096);
        let (mut sum, mut squares) = (0.0f64, 0.0f64);
        for part in x.chunks(row) {
            let (s, q) = part.iter().fold((0.0f32, 0.0f32), |(s, q), v| (s + v, q + v * v));
            sum += f64::from(s);
            squares += f64::from(q);
        }
        let mean = sum / x.len() as f64;
        let size = (1.0 / (squares / x.len() as f64 - mean * mean + 1e-5).sqrt()) as f32;
        let mean = mean as f32;
        for frame in x.chunks_exact_mut(self.0.len()) {
            frame.iter_mut().zip(self.0.iter().zip(&self.1)).for_each(|(v, (g, b))| *v = (*v - mean) * size * g + b);
        }
    }
}

impl Detour {
    fn run(&self, x: &mut [f32], deep: usize) {
        let (n, h) = (x.len() / deep, deep / 4);
        let mut y = x.to_vec();
        self.before.run(&mut y);
        let mut wide = vec![0.0; n * h * 2];
        self.wide.start(&mut wide);
        self.wide.threes(0, &y, deep, &mut wide);
        let mut thin = vec![0.0; n * h];
        gated(&wide, &mut thin, h);
        let mut near = vec![0.0; (n + 2) * h];
        near[h..(n + 1) * h].copy_from_slice(&thin);
        for (t, to) in thin.chunks_exact_mut(h).enumerate() {
            to.copy_from_slice(&self.add);
            for (k, own) in self.own.iter().enumerate() {
                to.iter_mut().zip(near[(t + k) * h..].iter().zip(own)).for_each(|(o, (a, b))| *o += a * b);
            }
        }
        self.after.run(&mut thin);
        thin.iter_mut().for_each(|v| *v *= share(*v));
        x.chunks_exact_mut(deep).for_each(|x| x.iter_mut().zip(&self.back.add).for_each(|(x, b)| *x += b));
        self.back.add(0..h, n, &thin, h, x, deep);
    }
}

// where the middle and the high bands begin
fn cuts(bands: usize) -> [usize; 4] {
    let at = |share: f64| (bands as f64 * share).ceil() as usize;
    [0, at(0.175), at(0.175 + 0.392), bands]
}

// a look at every place and the eight around it, half of what comes out saying how far the other half gets through when it's gated
fn around(x: &Sheet, l: &Flat, gate: bool) -> Sheet {
    let mut y = Sheet::empty(x.bands, x.moments, if gate { l.add.len() / 2 } else { l.add.len() });
    let row = y.row();
    shared(&mut y.data, row, |f, out| {
        let mut twice = if gate { vec![0.0; out.len() * 2] } else { Vec::new() };
        let line = if gate { &mut twice[..] } else { &mut out[..] };
        l.start(line);
        for ky in 0..3 {
            let Some(from) = (f + ky).checked_sub(1).filter(|b| *b < x.bands) else { continue };
            l.threes(ky * x.deep * 3, x.band(from), x.deep, line);
        }
        if gate {
            gated(&twice, out, l.add.len() / 2);
        }
    });
    y
}

impl Down {
    // the picture on its way down, what the way up will want of it, and how many bands each part had before and after
    fn run(&self, x: &Sheet) -> (Sheet, Sheet, [[usize; 2]; 3]) {
        let cut = cuts(x.bands);
        let out = self.all.add.len();
        let was = [0, 1, 2].map(|k| cut[k + 1] - cut[k]);
        let is = [0, 1, 2].map(|k| if STEPS[k] == 1 { was[k] } else { was[k].div_ceil(STEPS[k]) });
        let mut y = Sheet::empty(is.iter().sum(), x.moments, out);
        let row = y.row();
        shared(&mut y.data, row, |f, line| {
            let (k, f) = if f < is[0] { (0, f) } else if f < is[0] + is[1] { (1, f - is[0]) } else { (2, f - is[0] - is[1]) };
            let spare = if STEPS[k] == 1 { REACH[k] - 1 } else { is[k] * STEPS[k] - was[k] };
            let (first, detours) = &self.bands[k];
            first.start(line);
            for ky in 0..REACH[k] {
                let Some(from) = (f * STEPS[k] + ky).checked_sub(spare / 2).filter(|b| *b < was[k]) else { continue };
                first.add(ky * x.deep..(ky + 1) * x.deep, x.moments, x.band(cut[k] + from), x.deep, line, out);
            }
            detours.iter().for_each(|d| d.run(line, out));
            line.iter_mut().for_each(|v| *v = gelu(*v));
        });
        (around(&y, &self.all, false), y, [0, 1, 2].map(|k| [was[k], is[k]]))
    }
}

impl Up {
    fn run(&self, mut x: Sheet, kept: Sheet, sizes: &[[usize; 2]; 3]) -> Sheet {
        x.data.iter_mut().zip(&kept.data).for_each(|(a, b)| *a += b);
        drop(kept);
        let x = around(&x, &self.all, true);
        let out = self.bands[0].add.len();
        let mut y = Sheet::empty(sizes.iter().map(|s| s[0]).sum(), x.moments, out);
        let row = y.row();
        shared(&mut y.data, row, |f, line| {
            let (mut k, mut f, mut from) = (0, f, 0);
            while f >= sizes[k][0] {
                f -= sizes[k][0];
                from += sizes[k][1];
                k += 1;
            }
            let [was, is] = sizes[k];
            let l = &self.bands[k];
            l.start(line);
            // a little more comes out than went in, and it's taken off both ends
            let f = f + ((is - 1) * STEPS[k] + REACH[k] - was) / 2;
            for ky in 0..REACH[k] {
                let Some(b) = f.checked_sub(ky).filter(|b| b % STEPS[k] == 0 && b / STEPS[k] < is) else { continue };
                l.add(ky * x.deep..(ky + 1) * x.deep, x.moments, x.band(from + b / STEPS[k]), x.deep, line, out);
            }
        });
        y
    }
}

// what comes in at every step, its rows this far apart, and where the first row of a step begins
struct Steps<'a> {
    data: &'a [f32],
    apart: usize,
    step: usize,
}

impl Path {
    // reads the steps forwards and backwards with a memory for each way, many rows at once, and adds what it makes of them
    fn read(&self, x: &Steps, count: usize, rows: usize, out: &mut [f32], out_apart: usize, out_step: usize) {
        let deep = self.out.add.len();
        for s in 0..count {
            for r in 0..rows {
                out[s * out_step + r * out_apart..][..deep].iter_mut().zip(&self.out.add).for_each(|(o, b)| *o += b);
            }
        }
        for (w, way) in self.ways.iter().enumerate() {
            let (mut held, mut said) = (vec![0.0f32; rows * deep], vec![0.0f32; rows * deep]);
            let mut gates = vec![0.0f32; rows * deep * 4];
            for n in 0..count {
                let s = if w == 0 { n } else { count - 1 - n };
                way.from.start(&mut gates);
                way.from.add(0..deep, rows, &x.data[s * x.step..], x.apart, &mut gates, deep * 4);
                if n > 0 {
                    way.own.add(0..deep, rows, &said, deep, &mut gates, deep * 4);
                }
                remember(&gates, &mut held, &mut said, deep);
                self.out.add(w * deep..(w + 1) * deep, rows, &said, deep, &mut out[s * out_step..], out_apart);
            }
        }
    }
}

#[inline(always)]
fn remember_plainly(gates: &[f32], held: &mut [f32], said: &mut [f32], deep: usize) {
    for ((g, held), said) in gates.chunks_exact(deep * 4).zip(held.chunks_exact_mut(deep)).zip(said.chunks_exact_mut(deep)) {
        let (take, g) = g.split_at(deep);
        let (keep, g) = g.split_at(deep);
        let (new, say) = g.split_at(deep);
        for c in 0..deep {
            held[c] = share(keep[c]) * held[c] + share(take[c]) * tanh(new[c]);
            said[c] = share(say[c]) * tanh(held[c]);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn remember_wide(gates: &[f32], held: &mut [f32], said: &mut [f32], deep: usize) {
    remember_plainly(gates, held, said, deep);
}

fn remember(gates: &[f32], held: &mut [f32], said: &mut [f32], deep: usize) {
    #[cfg(target_arch = "x86_64")]
    if wide() {
        // safety: the processor was just asked whether it has these
        return unsafe { remember_wide(gates, held, said, deep) };
    }
    remember_plainly(gates, held, said, deep);
}

// every channel over time turned into the waves in it, or back
fn waves(x: &Sheet, back: bool, moments: usize) -> Sheet {
    let mut plans = RealFftPlanner::<f32>::new();
    let (there, home) = (plans.plan_fft_forward(moments), plans.plan_fft_inverse(moments));
    let size = 1.0 / (moments as f32).sqrt();
    let half = moments / 2 + 1;
    let mut y = if back { Sheet::empty(x.bands, moments, x.deep / 2) } else { Sheet::empty(x.bands, half, x.deep * 2) };
    let (row, deep) = (y.row(), x.deep.min(y.deep));
    shared(&mut y.data, row, |f, line| {
        let from = x.band(f);
        let (mut flat, mut wave) = (vec![0.0f32; moments], vec![Complex32::default(); half]);
        for c in 0..deep {
            if back {
                wave.iter_mut().enumerate().for_each(|(t, w)| *w = Complex32::new(from[t * deep * 2 + c], from[t * deep * 2 + deep + c]));
                (wave[0].im, wave[half - 1].im) = (0.0, 0.0);
                // only fails on wrong lengths, and these are the planner's own
                let _ = home.process(&mut wave, &mut flat);
                flat.iter().enumerate().for_each(|(t, v)| line[t * deep + c] = v * size);
            } else {
                flat.iter_mut().enumerate().for_each(|(t, v)| *v = from[t * deep + c]);
                let _ = there.process(&mut flat, &mut wave);
                wave.iter().enumerate().for_each(|(t, w)| (line[t * deep * 2 + c], line[t * deep * 2 + deep + c]) = (w.re * size, w.im * size));
            }
        }
    });
    y
}

impl Net {
    // a picture of an even number of moments in, the four parts of it out, none once nobody wants them
    pub fn run(&self, picture: Sheet, wanted: impl Fn() -> bool) -> Option<Sheet> {
        let moments = picture.moments;
        let (mut x, mut kept) = (picture, Vec::new());
        for down in &self.down {
            let (next, skip, sizes) = down.run(&x);
            kept.push((skip, sizes));
            x = next;
        }
        for (n, [across, along]) in self.paths.iter().enumerate() {
            if !wanted() {
                return None;
            }
            let (deep, row) = (x.deep, x.row());
            let mut y = x.data.clone();
            across.norm.run(&mut y);
            // over the bands, a share of the moments for each hand
            let share = x.moments.div_ceil(hands());
            let parts: Vec<Vec<f32>> = std::thread::scope(|s| {
                let going: Vec<_> = (0..x.moments).step_by(share).map(|t| {
                    let (y, bands, rows) = (&y, x.bands, share.min(x.moments - t));
                    s.spawn(move || {
                        let mut out = vec![0.0; bands * rows * deep];
                        across.read(&Steps { data: &y[t * deep..], apart: deep, step: row }, bands, rows, &mut out, deep, rows * deep);
                        out
                    })
                }).collect();
                going.into_iter().map(|h| h.join().unwrap_or_default()).collect()
            });
            let mut at = 0;
            for part in &parts {
                let wide = part.len() / x.bands;
                for (f, from) in part.chunks_exact(wide).enumerate() {
                    x.data[f * row + at..][..wide].iter_mut().zip(from).for_each(|(a, b)| *a += b);
                }
                at += wide;
            }
            // over the moments, a share of the bands for each hand
            y.copy_from_slice(&x.data);
            along.norm.run(&mut y);
            let (y, count, share) = (&y, x.moments, x.bands.div_ceil(hands()));
            std::thread::scope(|s| {
                for (k, out) in x.data.chunks_mut(share * row).enumerate() {
                    s.spawn(move || along.read(&Steps { data: &y[k * share * row..], apart: row, step: deep }, count, out.len() / row, out, row, deep));
                }
            });
            x = waves(&x, n % 2 == 1, moments);
        }
        for up in &self.up {
            let (skip, sizes) = kept.pop()?;
            x = up.run(x, skip, &sizes);
        }
        Some(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // against the original's own answer, made by pytorch from the same picture
    #[test]
    #[ignore = "needs /tmp/split/sc_in.f32 and sc_ref.f32"]
    fn the_same_as_the_original() {
        let read = |p: &str| -> Vec<f32> { std::fs::read(p).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect() };
        let (data, theirs) = (read("/tmp/split/sc_in.f32"), read("/tmp/split/sc_ref.f32"));
        let moments = data.len() / BANDS / DEEP;
        let net = Net::load();
        for _ in 0..2 {
            let began = std::time::Instant::now();
            let ours = net.run(Sheet { bands: BANDS, moments, deep: DEEP, data: data.clone() }, || true).unwrap();
            println!("{:.2} s for each second of song", began.elapsed().as_secs_f32() / (moments as f32 * 1024.0 / 44_100.0));
            for part in 0..4 {
                let (mut off, mut all) = (0.0f64, 0.0f64);
                for (a, b) in ours.data.chunks_exact(16).zip(theirs.chunks_exact(16)) {
                    for c in part * 4..part * 4 + 4 {
                        off += f64::from(a[c] - b[c]).powi(2);
                        all += f64::from(b[c]).powi(2);
                    }
                }
                println!("part {part}: off by {:.1} db", 10.0 * (off / all).log10());
                assert!(off < all * 1e-4);
            }
        }
    }

    #[test]
    fn the_quick_sums_are_the_plain_ones() {
        let mut n = 1u32;
        let mut some = |many: usize| -> Vec<f32> { (0..many).map(|_| { n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (n >> 16) as f32 / 65_536.0 - 0.5 }).collect() };
        let (into, out, places) = (9, 48, 2..7);
        let bytes: &'static [u8] = Vec::leak((0..into * out).flat_map(|i| (0x3800u16 + (i * 37 % 1024) as u16).to_le_bytes()).collect());
        let flat = Page(bytes).strips(into, out);
        let w = |k: usize, o: usize| half(0x3800 + ((k * out + o) * 37 % 1024) as u16);
        // rows with a gap between them, and ones that lie over each other
        for (rows, apart) in (1..14).flat_map(|rows| [(rows, 11), (rows, 2)]) {
            let (a, before) = (some(rows * 11), some(rows * 50));
            let mut c = before.clone();
            flat.add(places.clone(), rows, &a, apart, &mut c, 50);
            for (i, v) in c.iter().enumerate() {
                let (r, o) = (i / 50, i % 50);
                let sum: f32 = if o < out { places.clone().map(|k| a[r * apart + k - places.start] * w(k, o)).sum() } else { 0.0 };
                assert!((v - before[i] - sum).abs() < 1e-5, "{rows} rows, {r} {o}: {v}");
            }
        }
    }

    #[test]
    fn the_quick_curves_are_close() {
        for i in -900..900 {
            let x = i as f32 / 100.0;
            assert!((tanh(x) - x.tanh()).abs() < 2e-6, "{x}");
            assert!((share(x) - 1.0 / (1.0 + (-x).exp())).abs() < 2e-6, "{x}");
        }
        assert!((gelu(1.0) - 0.841_344_7).abs() < 1e-5 && (gelu(-1.0) + 0.158_655_3).abs() < 1e-5);
        assert_eq!((half(0x3c00), half(0xc000), half(0x0001), half(0x0000)), (1.0, -2.0, 5.960_464_5e-8, 0.0));
    }
}
