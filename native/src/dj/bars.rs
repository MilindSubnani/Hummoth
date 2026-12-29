// which beat starts each bar and where a song's sections change, from its chords, drums and sound (the phone's CrossmixBars.kt)

// what was kept for every frame, chroma holds 12 values for each
#[derive(Default)]
pub struct Frames {
    pub onset: Vec<f32>,
    pub kick: Vec<f32>,
    pub snap: Vec<f32>,
    pub chroma: Vec<f32>,
    pub rms: Vec<f32>,
    pub low: Vec<f32>,
    pub centroid: Vec<f32>,
}

// a section has to change the sound at least this much, summed over loudness, bass, brightness and busyness in their own spreads
const SECTION_CHANGE: f32 = 2.5;
// the smallest spread each of those is measured in, so a flat song's noise doesn't read as change
const FLOORS: [f32; 4] = [1.0, 0.02, 150.0, 0.02];
// roughly two clear bars of evidence before the count may jump
const JUMP_COST: f32 = 8.0;

#[derive(Default)]
struct Beats {
    kick: Vec<f32>,
    snap: Vec<f32>,
    accent: Vec<f32>,
    power: Vec<f32>,
    low: Vec<f32>,
    bright: Vec<f32>,
    busy: Vec<f32>,
    chroma: Vec<[f32; 12]>,
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn decibels(power: &[f32]) -> Vec<f32> {
    power.iter().map(|p| 10.0 * (p + 1e-12).log10()).collect()
}

// how many beats are in a bar, the beats that start one, and the bars that start a section
// going by how much of a first beat each one is when something better has said so
pub fn find(beats: &[usize], f: &Frames, firsts: Option<&[f32]>) -> (usize, Vec<usize>, Vec<usize>) {
    if beats.len() < 8 || f.rms.is_empty() {
        return (4, Vec::new(), Vec::new());
    }
    let mut gaps: Vec<usize> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_unstable();
    let period = gaps[gaps.len() / 2].max(1) as f32;
    let sound = gather(beats, period, f);
    let (meter, places) = match firsts {
        Some(firsts) => {
            let [four, three] = [4, 3].map(|m| counted(beats, period, firsts, m));
            // a song in three has to be clearly better counted so
            if three.0 > four.0 * 1.15 + 4.0 { (3, three.1) } else { (4, four.1) }
        }
        None => {
            let meter = if in_threes(&sound) { 3 } else { 4 };
            (meter, positions(beats, period, &sound, meter))
        }
    };
    let bars: Vec<usize> = places.iter().enumerate().filter(|(_, p)| **p == 0).map(|(i, _)| i).collect();
    let sections = sections(&bars, &sound);
    (meter, bars, sections)
}

// whether the drums and bass come round every three beats and not every two or four
fn in_threes(sound: &Beats) -> bool {
    let even = |v: &[f32]| -> Vec<f32> {
        // against what's around it, so a loud chorus doesn't look like a pattern
        let n = v.len();
        (0..n).map(|i| { let near = &v[i.saturating_sub(6)..(i + 7).min(n)]; (v[i] / mean(near).max(1e-6)).min(4.0) - 1.0 }).collect()
    };
    let (mut three, mut four, mut all) = (0.0, 0.0, 1e-6);
    for v in [even(&sound.kick), even(&sound.snap), even(&sound.accent), even(&sound.low), even(&harmony_change(sound))] {
        let at = |lag: usize| v.iter().zip(&v[lag.min(v.len())..]).map(|(a, b)| a * b).sum::<f32>();
        three += (at(3) + at(6) + at(9)) / 3.0;
        four += (at(2) + at(4) + at(8)) / 3.0;
        all += at(0);
    }
    // real waltzes sit well above nothing and everything else well below
    (three - four) / all > 0.04
}

fn gather(beats: &[usize], period: f32, f: &Frames) -> Beats {
    let last = f.rms.len() - 1;
    let near = |values: &[f32], at: usize| values[at.saturating_sub(2)..=(at + 2).min(last)].iter().fold(0.0f32, |a, b| a.max(*b));
    let mut out = Beats::default();
    for (i, beat) in beats.iter().enumerate() {
        let at = (*beat).min(last);
        out.kick.push(near(&f.kick, at));
        out.snap.push(near(&f.snap, at));
        // how hard it lands in the bass, on a straight scale since the attack curves hide a louder one
        out.accent.push((at.saturating_sub(1)..=(at + 4).min(last)).map(|k| f.rms[k] * f.low[k].sqrt()).fold(0.0, f32::max));
        let until = beats.get(i + 1).copied().unwrap_or((at as f32 + period).round() as usize).clamp(at + 1, last + 1);
        let span = at..until;
        out.power.push(f.rms[span.clone()].iter().map(|v| v * v).sum::<f32>() / span.len() as f32);
        out.low.push(mean(&f.low[span.clone()]));
        out.bright.push(mean(&f.centroid[span.clone()]));
        out.busy.push(mean(&f.onset[span.clone()]));
        let mut chroma = [0.0; 12];
        for k in span {
            chroma.iter_mut().zip(&f.chroma[k * 12..]).for_each(|(c, v)| *c += v);
        }
        out.chroma.push(chroma);
    }
    out
}

// each beat's place in its bar, the best run through the evidence
fn positions(beats: &[usize], period: f32, sound: &Beats, meter: usize) -> Vec<usize> {
    let n = beats.len();
    let harmony = harmony_change(sound);
    let change = sound_change([&decibels(&sound.power), &sound.low, &sound.bright, &sound.busy], 4);
    // kick and snare on one scale, so a song with no snare doesn't get its hiss blown up into a backbeat
    let drums = 2.0 / (mean(&sound.kick) + mean(&sound.snap)).max(1e-6);
    let accents = 1.0 / mean(&sound.accent).max(1e-9);
    let fit: Vec<[f32; 4]> = (0..n)
        .map(|i| {
            let backbeat = ((sound.kick[i] - sound.snap[i]) * drums).clamp(-2.0, 2.0) * 0.6;
            let texture = if change[i] >= SECTION_CHANGE && peak(&change, i, 2) { (change[i] - 1.5).min(6.0) } else { 0.0 };
            let one = harmony[i] + 0.5 * texture + 0.3 * sound.accent[i] * accents + backbeat;
            if meter == 3 { [one, -backbeat, -backbeat, 0.0] } else { [one, -backbeat, 0.35 * harmony[i] + backbeat, -backbeat] }
        })
        .collect();
    run(beats, period, &fit, meter, JUMP_COST).1
}

// each beat's place in its bar from how much of a first beat each one is, and how well that fits
fn counted(beats: &[usize], period: f32, firsts: &[f32], meter: usize) -> (f32, Vec<usize>) {
    let rest = -1.0 / (meter - 1) as f32;
    let fit: Vec<[f32; 4]> = firsts.iter().map(|f| { let f = f.clamp(-4.0, 4.0); [f, f * rest, f * rest, f * rest] }).collect();
    run(beats, period, &fit, meter, 14.0)
}

// the best run through the bar, one place on at every beat unless there's good reason to jump
fn run(beats: &[usize], period: f32, fit: &[[f32; 4]], meter: usize, cost: f32) -> (f32, Vec<usize>) {
    let n = fit.len();
    let mut score = fit[0];
    let mut back = vec![[0usize; 4]; n];
    for i in 1..n {
        // a beat that was skipped still moves the count on
        let step = (((beats[i] - beats[i - 1]) as f32 / period).round() as usize).max(1);
        let leader = (0..meter).fold(0, |a, k| if score[k] > score[a] { k } else { a });
        let jump = score[leader] - cost;
        let mut next = [0.0; 4];
        for k in 0..meter {
            let from = (k + meter - step % meter) % meter;
            let kept = score[from] >= jump;
            next[k] = if kept { score[from] } else { jump } + fit[i][k];
            back[i][k] = if kept { from } else { leader };
        }
        score = next;
    }
    let mut state = (0..meter).fold(0, |a, k| if score[k] > score[a] { k } else { a });
    let best = score[state];
    let mut out = vec![0; n];
    for i in (0..n).rev() {
        out[i] = state;
        state = back[i][state];
    }
    (best, out)
}

// how far the chords move at each beat, a song's usual move being 1
fn harmony_change(sound: &Beats) -> Vec<f32> {
    let n = sound.chroma.len();
    // square roots, so one loud note can't outweigh the rest of a chord
    let pair = |i: usize| -> [f32; 12] { std::array::from_fn(|k| sound.chroma[i][k].sqrt() + sound.chroma[i + 1][k].sqrt()) };
    let mut change = vec![0.0; n];
    for i in 2..n - 1 {
        let (a, b) = (pair(i - 2), pair(i));
        let dot = |x: &[f32; 12], y: &[f32; 12]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f32>();
        let size = (dot(&a, &a) * dot(&b, &b)).sqrt();
        change[i] = if size > 0.0 { 1.0 - dot(&a, &b) / size } else { 0.0 };
    }
    let usual = mean(&change).max(0.03);
    change.iter_mut().for_each(|c| *c /= usual);
    change
}

fn sections(bars: &[usize], sound: &Beats) -> Vec<usize> {
    let n = bars.len();
    if n < 8 {
        return Vec::new();
    }
    let per_bar = |values: &[f32]| -> Vec<f32> {
        (0..n).map(|b| mean(&values[bars[b]..bars.get(b + 1).copied().unwrap_or((bars[b] + 4).min(values.len()))])).collect()
    };
    let change = sound_change([&decibels(&per_bar(&sound.power)), &per_bar(&sound.low), &per_bar(&sound.bright), &per_bar(&sound.busy)], 4);
    let mut order: Vec<usize> = (2..=n - 2).filter(|b| change[*b] >= SECTION_CHANGE && peak(&change, *b, 2)).collect();
    order.sort_by(|a, b| change[*b].total_cmp(&change[*a]));
    let mut picked: Vec<usize> = Vec::new();
    for b in order {
        if picked.iter().all(|p| p.abs_diff(b) >= 4) {
            picked.push(b);
        }
    }
    picked.sort_unstable();
    picked
}

// how far each average moves between the window before and the window after
fn sound_change(series: [&[f32]; 4], window: usize) -> Vec<f32> {
    let n = series[0].len();
    let mut change = vec![0.0; n];
    for (values, floor) in series.into_iter().zip(FLOORS) {
        let middle = mean(values);
        let spread = (values.iter().map(|v| (v - middle).powi(2)).sum::<f32>() / n as f32).sqrt().max(floor);
        for (i, slot) in change.iter_mut().enumerate() {
            let w = window.min(i).min(n - i);
            if w >= 2 {
                *slot += (mean(&values[i..i + w]) - mean(&values[i - w..i])).abs() / spread;
            }
        }
    }
    change
}

fn peak(values: &[f32], at: usize, reach: usize) -> bool {
    values[at.saturating_sub(reach)..=(at + reach).min(values.len() - 1)].iter().all(|v| *v <= values[at])
}
