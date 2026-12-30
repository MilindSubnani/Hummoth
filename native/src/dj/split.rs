// tells a song's voice, drums and bass apart with scnet, and where in it someone sings with the voice half of deezer's spleeter model (both mit, see assets/models)
// what's left over is the rest of the band, so all four together are always exactly the song

use super::lines::Moment;
use super::scnet;
use realfft::num_complex::Complex32;
use realfft::RealFftPlanner;
use std::sync::atomic::{AtomicU32, Ordering};

static MODEL: &[u8] = include_bytes!("../../assets/models/voice.bin");

pub const VOICE: usize = 0;
pub const DRUMS: usize = 1;
pub const BASS: usize = 2;
pub const REST: usize = 3;

// the one that hears voices looks at 1024 bands up to 11 khz, 512 moments at a time, the ones either side only giving it something to go by
const BANDS: usize = 1024;
const MOMENTS: usize = 512;
const EDGE: usize = 64;
// the one that takes a song apart needs fewer, and twice as many hardly make it better
const PICTURE: usize = 256;
const BESIDE: usize = 16;
// what one picture is worth, in moments
const PIECE: usize = PICTURE - BESIDE * 2;
// a piece comes back with this many more at both ends, to lean into the ones beside it
const LEAN: usize = 2;
// its own look at the sound, in seconds, so any sample rate shows it the same picture
const LOOK_SECS: f64 = 4096.0 / 44_100.0;
const KERNEL: usize = 5;
const WIDTHS: [usize; 6] = [16, 32, 64, 128, 256, 512];

// the numbers of one layer, still as small as they're stored, since all of them unpacked would take four times the memory
struct Layer {
    into: usize,
    out: usize,
    size: usize,
    scale: Vec<f32>,
    add: Vec<f32>,
    // what the batch norm after an upward layer does
    after: Option<(Vec<f32>, Vec<f32>)>,
    weights: &'static [i8],
}

impl Layer {
    fn unpacked(&self) -> Vec<f32> {
        // squared on the way in, so the small ones that do most of the work stay exact
        let wide = self.weights.len() / self.scale.len();
        let mut out = Vec::with_capacity(self.weights.len());
        (0..wide).for_each(|row| out.extend(self.weights[row * self.out..(row + 1) * self.out].iter().zip(&self.scale).map(|(w, s)| f32::from(*w) * f32::from(w.unsigned_abs()) * s)));
        out
    }
}

struct Net {
    down: Vec<Layer>,
    up: Vec<Layer>,
    last: Layer,
}

struct Page(&'static [u8]);

impl Page {
    fn floats(&mut self, n: usize) -> Vec<f32> {
        let (now, rest) = self.0.split_at(n * 4);
        self.0 = rest;
        now.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    fn layer(&mut self, into: usize, out: usize, size: usize, after: bool) -> Layer {
        let (scale, add) = (self.floats(out), self.floats(out));
        let after = after.then(|| (self.floats(out), self.floats(out)));
        let (now, rest) = self.0.split_at(into * out * size * size);
        self.0 = rest;
        Layer { into, out, size, scale, add, after, weights: bytemuck::cast_slice(now) }
    }
}

fn voice_net() -> Net {
    let mut page = Page(MODEL);
    let down = (0..6).map(|l| page.layer(if l == 0 { 2 } else { WIDTHS[l - 1] }, WIDTHS[l], KERNEL, false)).collect();
    let up = (0..6).map(|l| page.layer(if l == 0 { WIDTHS[5] } else { WIDTHS[5 - l] * 2 }, if l == 5 { 1 } else { WIDTHS[4 - l] }, KERNEL, true)).collect();
    Net { down, up, last: page.layer(1, 2, 4, false) }
}

// moments by bands by channels, one after another
struct Sheet {
    tall: usize,
    wide: usize,
    deep: usize,
    data: Vec<f32>,
}

fn elu(v: f32) -> f32 {
    if v >= 0.0 { v } else { v.exp_m1() }
}

// a times b, a being rows by into and b into by out
fn times(rows: usize, into: usize, out: usize, a: &[f32], b: &[f32], c: &mut [f32]) {
    assert!(a.len() >= rows * into && b.len() >= into * out && c.len() >= rows * out);
    // safety: the lengths were just checked against the strides
    unsafe { matrixmultiply::sgemm(rows, into, out, 1.0, a.as_ptr(), into as isize, 1, b.as_ptr(), out as isize, 1, 0.0, c.as_mut_ptr(), out as isize, 1) }
}

// half the processor at most, since a song is playing and a screen is drawing
pub(super) fn hands() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4))
}

// shares the rows of a result out between a few threads
pub(super) fn shared(out: &mut [f32], row: usize, each: impl Fn(usize, &mut [f32]) + Sync) {
    let rows = out.len() / row;
    let hands = hands().min(rows);
    std::thread::scope(|s| {
        for (n, part) in out.chunks_mut(rows.div_ceil(hands) * row).enumerate() {
            let each = &each;
            s.spawn(move || part.chunks_mut(row).enumerate().for_each(|(i, line)| each(n * rows.div_ceil(hands) + i, line)));
        }
    });
}

// half as tall and wide, or the same size with every other place looked at for the last layer
fn conv(x: &Sheet, l: &Layer) -> Sheet {
    let (step, spread, before) = if l.size == 4 { (1, 2, 3) } else { (2, 1, 1) };
    let (tall, wide) = (x.tall / step, x.wide / step);
    let weights = l.unpacked();
    let patch = l.size * l.size * l.into;
    let mut data = vec![0.0; tall * wide * l.out];
    shared(&mut data, wide * l.out, |t, line| {
        let mut patches = vec![0.0f32; wide * patch];
        for ky in 0..l.size {
            let Some(y) = (t * step + ky * spread).checked_sub(before).filter(|y| *y < x.tall) else { continue };
            for (w, into) in patches.chunks_exact_mut(patch).enumerate() {
                for kx in 0..l.size {
                    let Some(at) = (w * step + kx * spread).checked_sub(before).filter(|at| *at < x.wide) else { continue };
                    let (to, from) = ((ky * l.size + kx) * l.into, (y * x.wide + at) * l.into);
                    into[to..to + l.into].copy_from_slice(&x.data[from..from + l.into]);
                }
            }
        }
        times(wide, patch, l.out, &patches, &weights, line);
        line.chunks_exact_mut(l.out).for_each(|v| v.iter_mut().zip(&l.add).for_each(|(v, a)| *v += a));
    });
    Sheet { tall, wide, deep: l.out, data }
}

// twice as tall and wide
fn deconv(x: &Sheet, l: &Layer) -> Sheet {
    let (tall, wide) = (x.tall * 2, x.wide * 2);
    let weights = l.unpacked();
    // the weights of one kernel row at a time, into by across and out
    let across = l.size * l.out;
    let rows: Vec<Vec<f32>> = (0..l.size).map(|ky| (0..l.into).flat_map(|i| weights[(i * l.size + ky) * across..(i * l.size + ky + 1) * across].iter().copied()).collect()).collect();
    let mut data = vec![0.0; tall * wide * l.out];
    shared(&mut data, wide * l.out, |t, line| {
        let mut made = vec![0.0f32; x.wide * across];
        for (ky, weights) in rows.iter().enumerate() {
            // the row above that lands here through this row of the kernel
            let Some(double) = (t + 1).checked_sub(ky).filter(|d| d % 2 == 0 && d / 2 < x.tall) else { continue };
            let from = double / 2 * x.wide * l.into;
            times(x.wide, l.into, across, &x.data[from..from + x.wide * l.into], weights, &mut made);
            for (w, piece) in made.chunks_exact(across).enumerate() {
                for kx in 0..l.size {
                    let Some(at) = (w * 2 + kx).checked_sub(1).filter(|at| *at < wide) else { continue };
                    line[at * l.out..(at + 1) * l.out].iter_mut().zip(&piece[kx * l.out..]).for_each(|(a, b)| *a += b);
                }
            }
        }
        let none = (vec![1.0; l.out], vec![0.0; l.out]);
        let (gain, add) = l.after.as_ref().unwrap_or(&none);
        line.chunks_exact_mut(l.out).for_each(|v| (0..l.out).for_each(|i| v[i] = elu(v[i] + l.add[i]) * gain[i] + add[i]));
    });
    Sheet { tall, wide, deep: l.out, data }
}

impl Net {
    // how loud its part is at every moment and band
    fn run(&self, x: &Sheet) -> Vec<f32> {
        let mut kept: Vec<Sheet> = Vec::new();
        for (n, l) in self.down.iter().enumerate() {
            let next = match kept.last_mut() {
                None => conv(x, l),
                Some(last) => {
                    let lit = Sheet { data: last.data.iter().map(|v| elu(*v)).collect(), ..*last };
                    conv(&lit, l)
                }
            };
            debug_assert_eq!(next.deep, WIDTHS[n]);
            kept.push(next);
        }
        let mut h = kept.pop().unwrap_or(Sheet { tall: 0, wide: 0, deep: 0, data: Vec::new() });
        for l in &self.up {
            h = deconv(&h, l);
            if let Some(skip) = kept.pop() {
                let data = skip.data.chunks_exact(skip.deep).zip(h.data.chunks_exact(h.deep)).flat_map(|(a, b)| a.iter().chain(b).copied()).collect();
                h = Sheet { deep: skip.deep + h.deep, data, ..h };
            }
        }
        conv(&h, &self.last).data.iter().zip(&x.data).map(|(v, x)| x / (1.0 + (-v).exp())).collect()
    }
}

// a sound taken to bands over time
struct Looks {
    size: usize,
    hop: usize,
    // moments, each both sides' bands
    all: Vec<[Vec<Complex32>; 2]>,
}

impl Looks {
    // soft looks fade in and out, as the one that hears voices was taught, the other one's begin and end at once
    fn take(stereo: &[f32], rate: u32, soft: bool) -> Self {
        let hop = hop(rate);
        let size = hop * 4;
        let window: Vec<f32> = (0..size).map(|i| if soft { 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos() } else { 1.0 }).collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let frames = stereo.len() / 2;
        let all = (0..frames.div_ceil(hop) + 3)
            .map(|m| {
                std::array::from_fn(|side| {
                    let mut real: Vec<f32> = (0..size).map(|i| (m * hop + i).checked_sub(size - hop).filter(|at| *at < frames).map_or(0.0, |at| stereo[at * 2 + side]) * window[i]).collect();
                    let mut bands = fft.make_output_vec();
                    // only fails on wrong lengths, and these are the planner's own
                    let _ = fft.process(&mut real, &mut bands);
                    bands
                })
            })
            .collect();
        Self { size, hop, all }
    }

    // the picture the one that hears voices sees from the start, empty after the end
    fn picture(&self) -> Sheet {
        let mut data = vec![0.0; MOMENTS * BANDS * 2];
        // the model was taught on looks of 4096 samples, whatever length they are here
        let scale = 4096.0 / self.size as f32;
        for (t, sides) in self.all.iter().take(MOMENTS).enumerate() {
            for (side, bands) in sides.iter().enumerate() {
                bands.iter().take(BANDS).enumerate().for_each(|(b, v)| data[(t * BANDS + b) * 2 + side] = v.norm() * scale);
            }
        }
        Sheet { tall: MOMENTS, wide: BANDS, deep: 2, data }
    }

    // the pictures that go through the whole sound, equally long, where each begins and the moments of it that count
    fn all_of_it(&self) -> Vec<(isize, std::ops::Range<usize>)> {
        let each = self.all.len().div_ceil(self.all.len().div_ceil(PIECE));
        (0..self.all.len()).step_by(each).map(|from| (from as isize - BESIDE as isize, BESIDE..BESIDE + each)).collect()
    }

    fn at(&self, from: isize, t: usize) -> Option<(usize, &[Vec<Complex32>; 2])> {
        usize::try_from(from + t as isize).ok().and_then(|m| Some((m, self.all.get(m)?)))
    }
}

// seconds of work for a second of song on this device, a careful guess until one has been done
pub fn pace() -> f32 {
    match PACE.load(Ordering::Relaxed) {
        0 => 0.5,
        n => n as f32 / 1000.0,
    }
}

static PACE: AtomicU32 = AtomicU32::new(0);
// the model runs for one thing at a time, a phone has other work to do
static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());

// voice, drums and bass, each interleaved stereo as long as the song, none when nobody wants it any more
pub fn split(stereo: &[f32], rate: u32, wanted: impl Fn() -> bool) -> Option<[Vec<f32>; 3]> {
    let looks = Looks::take(stereo, rate, false);
    take_apart(&looks, stereo.len() / 2, &looks.all_of_it(), stereo.len() as f32 / 2.0 / rate as f32, wanted)
}

fn hop(rate: u32) -> usize {
    (LOOK_SECS * f64::from(rate) / 4.0).round() as usize
}

// for going through a song a picture at a time: the frames of one piece, the frames it needs to hear before it, and all it needs to hear
pub fn piece_frames(rate: u32) -> (usize, usize, usize) {
    (PIECE * hop(rate), BESIDE * hop(rate), PICTURE * hop(rate))
}

// how far a piece reaches into the ones beside it, in frames
pub fn lean_frames(rate: u32) -> usize {
    LEAN * hop(rate)
}

// one piece from exactly the sound it needs, with what leans into its neighbours
pub fn piece(stereo: &[f32], rate: u32, wanted: impl Fn() -> bool) -> Option<[Vec<f32>; 3]> {
    let (long, before, all) = piece_frames(rate);
    assert_eq!(stereo.len(), all * 2);
    // a moment is heard over the three before it as well
    let kept = BESIDE - LEAN..PICTURE - BESIDE + LEAN + 3;
    let parts = take_apart(&Looks::take(stereo, rate, false), all, &[(0, kept)], long as f32 / rate as f32, wanted)?;
    let lean = lean_frames(rate);
    Some(parts.map(|p| p[(before - lean) * 2..(before + long + lean) * 2].to_vec()))
}

fn take_apart(looks: &Looks, frames: usize, pictures: &[(isize, std::ops::Range<usize>)], secs: f32, wanted: impl Fn() -> bool) -> Option<[Vec<f32>; 3]> {
    let _busy = BUSY.lock();
    let began = std::time::Instant::now();
    let net = scnet::Net::load();
    let fft = RealFftPlanner::<f32>::new().plan_fft_inverse(looks.size);
    let mut parts = [(); 3].map(|()| vec![0.0f32; frames * 2]);
    for (from, kept) in pictures {
        if !wanted() {
            return None;
        }
        let moments = (kept.end + BESIDE - LEAN).min(PICTURE).next_multiple_of(2);
        let seen = || (0..moments).filter_map(|t| Some((t, looks.at(*from, t)?.1)));
        // as loud as the songs the model was taught on, whatever this one is: the square of a middling sample of both sides together
        let power = seen().map(|(_, [l, r])| l.iter().zip(r).skip(1).map(|(l, r)| (l + r).norm_sqr()).sum::<f32>()).sum::<f32>() / 2.0 / (looks.size as f32).powi(2) / seen().count().max(1) as f32;
        // nothing to take apart in silence
        if power < 1e-10 {
            continue;
        }
        // it was also taught on looks of 4096 samples, whatever length they are here, made this much smaller
        let scale = 4096.0 / looks.size as f32 / 64.0 / power.sqrt();
        let mut picture = scnet::Sheet::empty(scnet::BANDS, moments, scnet::DEEP);
        for (t, sides) in seen() {
            for (side, bands) in sides.iter().enumerate() {
                for (b, v) in bands.iter().take(scnet::BANDS).enumerate() {
                    let at = (b * moments + t) * scnet::DEEP + side * 2;
                    (picture.data[at], picture.data[at + 1]) = (v.re * scale, v.im * scale);
                }
            }
        }
        let made = net.run(picture, &wanted)?;
        // four looks lie over each other everywhere
        let gain = 1.0 / (4.0 * looks.size as f32 * scale);
        let mut real = fft.make_output_vec();
        for (part, which) in parts.iter_mut().zip([scnet::VOICE, scnet::DRUMS, scnet::BASS]) {
            for (t, side) in kept.clone().flat_map(|t| [(t, 0), (t, 1)]).filter(|(t, _)| *t < moments) {
                let Some((m, _)) = looks.at(*from, t) else { continue };
                // what's above the bands it sees stays with the rest of the band
                let mut bands = fft.make_input_vec();
                for (b, v) in bands.iter_mut().take(scnet::BANDS).enumerate() {
                    let at = (b * moments + t) * scnet::DEEP * 4 + which * scnet::DEEP + side * 2;
                    *v = Complex32::new(made.data[at], made.data[at + 1]);
                }
                bands[0].im = 0.0;
                if let Some(last) = bands.last_mut() {
                    last.im = 0.0;
                }
                // only fails on wrong lengths, and these are the planner's own
                let _ = fft.process(&mut bands, &mut real);
                for (i, v) in real.iter().enumerate() {
                    if let Some(at) = (m * looks.hop + i).checked_sub(looks.size - looks.hop).filter(|at| *at < frames) {
                        part[at * 2 + side] += v * gain;
                    }
                }
            }
        }
    }
    PACE.store((began.elapsed().as_secs_f32() / secs.max(1.0) * 1000.0).max(1.0) as u32, Ordering::Relaxed);
    Some(parts)
}

// how loud the voice is, and everything, at every moment of a song as it's read, with only the quarter of the model that hears voices
// a moment is about a fortieth of a second, and none comes back when nobody wants it any more
pub fn voices(rate: u32, mut more: impl FnMut() -> Option<Vec<f32>>, wanted: impl Fn() -> bool) -> Option<(Vec<[f32; 2]>, Vec<Moment>)> {
    let net = voice_net();
    let hop = hop(rate);
    let step = MOMENTS - EDGE * 2;
    let mut held = vec![0.0f32; EDGE * hop * 2];
    // a kick that leaks into the voice is all under this band, and notes can be told apart between these
    const CLEAR: usize = 14;
    let note: Vec<Option<usize>> = (0..BANDS).map(|b| b as f32 / LOOK_SECS as f32).map(|hz| (300.0..2500.0).contains(&hz).then(|| ((69.0 + 12.0 * (hz / 440.0).log2()).round() as i32).rem_euclid(12) as usize)).collect();
    let mut close: Vec<Moment> = Vec::new();
    let (mut out, mut read, mut over) = (Vec::new(), 0usize, false);
    loop {
        while held.len() < MOMENTS * hop * 2 && !over {
            match more() {
                Some(sound) => {
                    read += sound.len() / 2;
                    held.extend(sound);
                }
                None => over = true,
            }
        }
        if out.len() * hop >= read {
            return Some((out, close));
        }
        if !wanted() {
            return None;
        }
        let began = std::time::Instant::now();
        let picture = Looks::take(&held[..held.len().min(MOMENTS * hop * 2)], rate, true).picture();
        let voice = {
            let _busy = BUSY.lock();
            net.run(&picture)
        };
        let row = BANDS * 2;
        let power = |v: &[f32], t: usize| v[t * row..(t + 1) * row].iter().map(|v| v * v).sum::<f32>();
        out.extend((EDGE..EDGE + step).map(|t| [power(&voice, t), power(&picture.data, t)]));
        close.extend((EDGE..EDGE + step).map(|t| {
            let over = |v: &[f32]| v[t * row + CLEAR * 2..(t + 1) * row].iter().map(|v| v * v).sum::<f32>();
            let mut notes = [0.0f32; 12];
            for (b, n) in note.iter().enumerate().filter_map(|(b, n)| Some((b, (*n)?))) {
                notes[n] += voice[t * row + b * 2].powi(2) + voice[t * row + b * 2 + 1].powi(2);
            }
            Moment { voice: over(&voice), whole: over(&picture.data), notes }
        }));
        held.drain(..(step * hop * 2).min(held.len()));
        // nobody is waiting for this one, so it never keeps a phone's processor busy
        std::thread::sleep(began.elapsed() / 2);
    }
}

// when the first of those moments is heard and how far apart they are, in milliseconds
pub fn moment_ms(rate: u32) -> (f64, f64) {
    let step = hop(rate) as f64 * 1000.0 / f64::from(rate);
    (-step, step)
}

// where someone sings, 0 to 1 for every second, and which seconds have nothing to dance to: silence, or someone talking on their own
pub fn sung(moments: &[[f32; 2]], seconds: usize) -> (Vec<f32>, Vec<bool>) {
    let a_second = 4.0 / LOOK_SECS;
    let mean = |s: usize, of: fn(&[f32; 2]) -> f32| {
        // a moment is heard from its middle, one before where it's counted from
        let at = |s: usize| ((s as f64 * a_second) as usize + 1).min(moments.len());
        let span = &moments[at(s)..at(s + 1)];
        span.iter().map(of).sum::<f32>() / span.len().max(1) as f32
    };
    let whole: Vec<f32> = (0..seconds).map(|s| mean(s, |m| m[1])).collect();
    let voice: Vec<f32> = (0..seconds).map(|s| mean(s, |m| m[0])).collect();
    let mut sorted = whole.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let loud = sorted.get(sorted.len() * 4 / 5).copied().unwrap_or(0.0).max(1e-9);
    let db = |v: f32| 10.0 * (v / loud + 1e-9).log10();
    let sings = |s: usize| ((db(voice[s]) + 24.0) / 14.0).clamp(0.0, 1.0) * ((voice[s] / whole[s].max(1e-9) - 0.03) / 0.12).clamp(0.0, 1.0);
    let raw: Vec<f32> = (0..seconds).map(sings).collect();
    // a voice holds for phrases, not single seconds
    let vocal = (0..seconds).map(|s| (raw[s.saturating_sub(1)] + 2.0 * raw[s] + raw[(s + 1).min(seconds - 1)]) / 4.0).collect();
    let bare: Vec<bool> = (0..seconds).map(|s| db((whole[s] - voice[s]).max(0.0)) < -17.0 && (db(whole[s]) < -30.0 || voice[s] > whole[s] * 0.6)).collect();
    (vocal, bare)
}

#[cfg(test)]
mod tests {
    use super::*;

    // against the original model's own answer, made by tensorflow from the same picture
    #[test]
    #[ignore]
    fn the_same_as_the_original() {
        let read = |p: &str| -> Vec<f32> { std::fs::read(p).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect() };
        let picture = Sheet { tall: 512, wide: 1024, deep: 2, data: read("/tmp/split/in.f32") };
        let theirs = read("/tmp/split/ref.f32");
        let ours = voice_net().run(&picture);
        let off = ours.iter().zip(&theirs).map(|(a, b)| (a - b) * (a - b)).sum::<f32>();
        let all = theirs[..ours.len()].iter().map(|v| v * v).sum::<f32>();
        println!("off by {:.1} db", 10.0 * (off / all).log10());
        assert!(off < all * 0.003);
    }

    // SPLIT=in.f32 (stereo 48k floats) writes the four parts beside it
    #[test]
    #[ignore]
    fn split_a_file() {
        let path = std::env::var("SPLIT").unwrap();
        let sound: Vec<f32> = std::fs::read(&path).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let began = std::time::Instant::now();
        let parts = split(&sound, 48_000, || true).unwrap();
        println!("{:.1}s for {:.1}s of song", began.elapsed().as_secs_f32(), sound.len() as f32 / 96_000.0);
        for (name, part) in ["voice", "drums", "bass"].iter().zip(&parts) {
            std::fs::write(format!("{path}.{name}"), bytemuck::cast_slice::<f32, u8>(part)).unwrap();
        }
    }

    #[test]
    fn a_low_note_is_bass_and_nobody_waits_for_what_is_not_wanted() {
        let rate = 48_000u32;
        let low: Vec<f32> = (0..rate as usize * 4).flat_map(|i| { let t = i as f32 / rate as f32; [(1..9).map(|k| 0.15 * (std::f32::consts::TAU * 65.4 * k as f32 * t).sin() / k as f32).sum::<f32>(); 2] }).collect();
        let parts = split(&low, rate, || true).unwrap();
        let size = |v: &[f32]| v.iter().map(|v| v * v).sum::<f32>();
        assert!(size(&parts[BASS]) > size(&low) * 0.6 && size(&parts[VOICE]) < size(&low) * 0.05, "{} {}", size(&parts[BASS]) / size(&low), size(&parts[VOICE]) / size(&low));
        assert!(split(&low, rate, || false).is_none());
    }
}
