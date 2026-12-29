// listens to a hand-over that was played silently ahead of time and says how good it is, the way it would really sound and not the way it was meant to

use super::hear::RATE;
use realfft::RealFftPlanner;

const FRAME: usize = 1024;
const HOP: usize = 110;
// how finely a beat is looked at
const PARTS: usize = 48;

// each 0 to 1, 1 being as good as the songs by themselves
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Judged {
    // whether the two beats are one beat
    pub beat: f32,
    // whether it neither dips nor swells
    pub level: f32,
    // whether the notes rub against each other
    pub notes: f32,
}

impl Judged {
    pub fn whole(&self) -> f32 {
        self.beat * 0.45 + self.level * 0.25 + self.notes * 0.3
    }
}

struct Heard {
    // how much every moment jumps up, in the drums' lows and all over
    hits: Vec<[f32; 2]>,
    power: Vec<f32>,
    notes: Vec<[f32; 12]>,
}

fn hear(mono: &[f32]) -> Heard {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FRAME);
    let window: Vec<f32> = (0..FRAME).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FRAME as f32).cos()).collect();
    let hz = |b: usize| b as f32 * RATE as f32 / FRAME as f32;
    let low = (0..FRAME / 2).find(|b| hz(*b) > 160.0).unwrap_or(1);
    // under 500 hz a bin is wider than two notes
    let note: Vec<Option<usize>> = (0..=FRAME / 2).map(|b| (500.0..3000.0).contains(&hz(b)).then(|| ((69.0 + 12.0 * (hz(b) / 440.0).log2()).round() as i32).rem_euclid(12) as usize)).collect();
    let mut last = vec![0.0f32; FRAME / 2 + 1];
    let mut spectrum = fft.make_output_vec();
    let mut out = Heard { hits: Vec::new(), power: Vec::new(), notes: Vec::new() };
    for at in (0..mono.len().saturating_sub(FRAME)).step_by(HOP) {
        let mut real: Vec<f32> = mono[at..at + FRAME].iter().zip(&window).map(|(v, w)| v * w).collect();
        let _ = fft.process(&mut real, &mut spectrum);
        let (mut rise, mut notes, mut power) = ([0.0f32; 2], [0.0f32; 12], 0.0);
        for (b, v) in spectrum.iter().enumerate().skip(1) {
            let size = v.norm();
            let squashed = (1.0 + 100.0 * size).ln();
            let up = (squashed - last[b]).max(0.0);
            last[b] = squashed;
            rise[1] += up;
            if b < low {
                rise[0] += up;
            }
            power += size * size;
            if let Some(n) = note[b] {
                notes[n] += size;
            }
        }
        out.hits.push(rise);
        out.power.push(power);
        out.notes.push(notes);
    }
    out
}

// where in a beat the hits fall, summed over a stretch
fn shape(h: &Heard, beat: f32, from: f32, beats: std::ops::Range<usize>) -> Vec<f32> {
    let mut sum = vec![0.0f32; PARTS * 2];
    for q in beats {
        for p in 0..PARTS {
            let at = ((from + (q as f32 + p as f32 / PARTS as f32) * beat) / HOP as f32) as usize;
            let until = ((from + (q as f32 + (p + 1) as f32 / PARTS as f32) * beat) / HOP as f32) as usize;
            for f in at..until.max(at + 1) {
                if let Some(hits) = h.hits.get(f) {
                    (sum[p], sum[PARTS + p]) = (sum[p] + hits[0], sum[PARTS + p] + hits[1]);
                }
            }
        }
    }
    // only what stands out of the usual, so steady hiss says nothing
    for half in sum.chunks_mut(PARTS) {
        let was = half.to_vec();
        half.iter_mut().enumerate().for_each(|(p, v)| *v = was[(p + PARTS - 1) % PARTS] * 0.25 + was[p] * 0.5 + was[(p + 1) % PARTS] * 0.25);
        let mean = half.iter().sum::<f32>() / PARTS as f32;
        half.iter_mut().for_each(|v| *v = (*v / mean.max(1e-6) - 1.0).max(0.0));
    }
    sum
}

fn alike(a: &[f32], b: &[f32]) -> f32 {
    let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f32>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-9)
}

// the second moved round so its hits fall where the first's do, and by how much of a beat it had to be
fn lined_up(a: &[f32], b: &[f32]) -> (Vec<f32>, f32) {
    let moved = |by: isize| -> Vec<f32> { (0..b.len()).map(|i| b[i / PARTS * PARTS + (i as isize % PARTS as isize + by).rem_euclid(PARTS as isize) as usize]).collect() };
    let reach = PARTS as isize / 4;
    let (by, _) = (-reach..=reach).map(|by| (by, alike(a, &moved(by)) - 0.002 * by.abs() as f32)).fold((0, f32::MIN), |x, y| if y.1 > x.1 { y } else { x });
    (moved(by), by.unsigned_abs() as f32 / PARTS as f32)
}

// how much the hits keep to a few places in the beat
fn sharp(shape: &[f32]) -> f32 {
    shape.chunks(PARTS).map(|h| h.iter().map(|v| v * v).sum::<f32>() / h.iter().sum::<f32>().powi(2).max(1e-9)).sum()
}

// how much of the notes sits right beside other notes
fn rub(h: &Heard, from: usize, to: usize) -> f32 {
    let mut sum = [0.0f32; 12];
    h.notes[from.min(h.notes.len())..to.min(h.notes.len())].iter().for_each(|n| sum.iter_mut().zip(n).for_each(|(a, b)| *a += b));
    let least = sum.iter().fold(f32::MAX, |a, b| a.min(*b));
    let n = sum.map(|v| v - least);
    let own: f32 = n.iter().map(|v| v * v).sum();
    if own <= 0.0 { 0.0 } else { (0..12).map(|i| n[i] * n[(i + 1) % 12]).sum::<f32>() / own }
}

// mono at RATE, the first beat of the mix this many samples in, `length` beats of so many samples, with at least eight beats of each song alone around it
pub fn judge(mono: &[f32], from: f32, beat: f32, length: usize) -> Judged {
    let h = hear(mono);
    let lead = ((from / beat) as usize).min(8);
    let start = from - lead as f32 * beat;
    let after = lead + length + 1;
    let (before, last) = (shape(&h, beat, start, 0..lead), shape(&h, beat, start, after..after + 8));
    // two beats that are one leave the hits as sharp as either song's, bar by bar, and the next song's where this one's were
    let bars = length / 4;
    let (moved, late) = lined_up(&before, &last);
    let both: Vec<f32> = before.iter().zip(&moved).map(|(x, y)| x + y).collect();
    let least = sharp(&before).min(sharp(&last)).min(sharp(&both));
    let blurred = (0..bars).map(|b| (sharp(&shape(&h, beat, start, lead + b * 4..lead + b * 4 + 4)) / least.max(1e-9)).min(1.0)).fold((0.0, 1.0f32), |(sum, low), v| (sum + v / bars.max(1) as f32, low.min(v)));
    let late = late * beat / RATE as f32;
    let level = |a: usize, b: usize| -> f32 {
        let at = |q: usize| (((start + q as f32 * beat) / HOP as f32) as usize).min(h.power.len());
        let part = &h.power[at(a)..at(b).max(at(a))];
        10.0 * (part.iter().sum::<f32>() / part.len().max(1) as f32 + 1e-9).log10()
    };
    let (one, two) = (level(0, lead), level(after, after + 8));
    let off = (0..length.saturating_sub(3)).map(|q| (level(lead + q, lead + q + 4) - (one + (two - one) * (q + 2) as f32 / length as f32)).abs()).fold(0.0, f32::max);
    let place = |q: usize| ((start + q as f32 * beat) / HOP as f32) as usize;
    let usual = rub(&h, place(0), place(lead)).max(rub(&h, place(after), place(after + 8)));
    let worst = (0..bars / 2).map(|b| rub(&h, place(lead + b * 8), place(lead + b * 8 + 8))).fold(0.0, f32::max);
    Judged { beat: (1.0 - (late - 0.012).max(0.0) / 0.08).max(0.0) * (((blurred.0 + blurred.1) * 0.5 - 0.3) / 0.6).clamp(0.0, 1.0), level: 1.0 - ((off - 1.5) / 5.0).clamp(0.0, 1.0), notes: 1.0 - ((worst - usual - 0.04) / 0.35).clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dj::hear::tests::made_up;

    // two songs laid over each other by hand, the second late by some milliseconds and moved by some semitones, turned down in the middle by some db
    fn mixed(late: f64, up: f64, dip: f32) -> Judged {
        let (bpm, secs) = (124.0, 90.0);
        let beat = 60.0 / bpm * f64::from(RATE);
        let a = made_up(RATE, bpm, secs, 110.0, 0.0);
        let b = made_up(RATE, bpm, secs, 110.0 * 2f64.powf(up / 12.0), 0.0);
        let (from, length) = (40.0 * beat, 32.0);
        let shift = (late * f64::from(RATE) / 1000.0) as usize;
        let sound: Vec<f32> = (0..(from + 60.0 * beat) as usize)
            .map(|i| {
                let t = (((i as f64 - from) / beat / length) as f32).clamp(0.0, 1.0);
                let low = 10f32.powf(-dip * (t * std::f32::consts::PI).sin() / 20.0);
                (a[i] * (1.0 - t).sqrt() + b.get(i.wrapping_sub(shift)).copied().unwrap_or(0.0) * t.sqrt()) * low
            })
            .collect();
        let j = judge(&sound[(from - 8.0 * beat) as usize..], (8.0 * beat) as f32, beat as f32, 32);
        println!("late {late} up {up} dip {dip}: {j:?} {:.2}", j.whole());
        j
    }

    #[test]
    fn it_hears_what_people_hear() {
        let good = mixed(0.0, 0.0, 0.0);
        assert!(good.whole() > 0.85, "{good:?}");
        let (late, later) = (mixed(35.0, 0.0, 0.0), mixed(120.0, 0.0, 0.0));
        assert!(late.beat < good.beat - 0.1 && later.beat < late.beat, "{late:?} {later:?}");
        assert!(mixed(0.0, 1.0, 0.0).notes < good.notes - 0.2);
        assert!(mixed(0.0, 0.0, 11.0).level < good.level - 0.4);
    }
}
