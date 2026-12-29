// what a dj lays over a song for a moment: a line of the one that's coming, a line of one that was loved earlier, or a third song's drums as two others meet

use super::hear::{Beat, Heard};
use super::plan::{chord, locks, Mix};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    // a line of the next song before it arrives
    Tease,
    // a line of a song from earlier tonight
    Again,
    // a third song's drums
    Drums,
    // another song's singer over this one's music, for eight bars, this one's own singer standing back
    Mashup,
}

// a few beats of another song played over this one, in this one's time, all times in milliseconds of each song's own
#[derive(Clone, Debug)]
pub struct Extra {
    pub kind: Kind,
    // where it's played, and how long each of its beats is there
    pub at: f64,
    pub beat: f64,
    // where it's from
    pub from: f64,
    pub from_beat: f64,
    pub beats: usize,
    pub times: usize,
    // semitones it's moved by
    pub shift: i8,
}

fn over(h: &Heard, ms: f64, beats: usize, beat: f64) -> impl Iterator<Item = f32> + '_ {
    (0..beats).map(move |b| h.vocal.get(((ms + b as f64 * beat).max(0.0) / 1000.0) as usize).copied().unwrap_or(0.0))
}

// the line people would know a song by: two bars sung from their start, in the part that keeps coming back
fn line(h: &Heard) -> Option<(usize, f32)> {
    let long = h.meter() * 2;
    let bars = h.bars.iter().enumerate().filter(|(_, b)| **b + long < h.beats.len() && h.beats[**b] > h.starts_ms && h.beats[**b + long] < h.ends_ms);
    let found = bars.filter_map(|(i, b)| {
        let ms = h.beats[*b];
        let period = (h.beats[*b + long] - ms) / long as f64;
        let sung = over(h, ms, long, period).sum::<f32>() / long as f32;
        // starting with the line and not halfway through one
        let before = over(h, ms - 1500.0, 1, period).sum::<f32>();
        (sung > 0.6).then(|| (*b, h.hook.get(i).copied().unwrap_or(0.5) + sung - before * 0.5))
    });
    found.max_by(|a, b| a.1.total_cmp(&b.1))
}

// where this song leaves room for another one's line, and the notes agree
fn gap(out: &Heard, from: f64, to: f64, line: &[Beat], shifts: &[i8]) -> Option<(f64, f64, i8)> {
    let long = line.len();
    let mut best: Option<(f32, f64, f64, i8)> = None;
    for b in out.bars.iter().filter(|b| **b + long + 1 < out.beats.len()) {
        let at = out.beats[*b];
        if at < from || out.beats[*b + long] > to {
            continue;
        }
        let Some(grid) = out.grid(at) else { continue };
        // quiet of singing all through it and for a beat after
        let sung = over(out, at - 400.0, long + 2, grid.period).fold(0.0, f32::max);
        if sung > 0.3 || out.stops(at, at + 8000.0).is_some() {
            continue;
        }
        for shift in shifts {
            let fits = line.iter().zip(&out.sound[*b..]).map(|(theirs, ours)| chord(ours, theirs, *shift)).sum::<f32>() / long as f32 - 0.04 * f32::from(shift.abs());
            if fits > 0.12 && best.is_none_or(|(f, ..)| fits > f) {
                best = Some((fits, grid.snap(at), grid.period, *shift));
            }
        }
    }
    best.map(|(_, at, beat, shift)| (at, beat, shift))
}

// the next song's best line, somewhere in the last while before it comes in
pub fn tease(out: &Heard, next: &Heard, mix: &Mix, soonest: f64) -> Option<Extra> {
    if !mix.matched {
        return None;
    }
    over_a_gap(Kind::Tease, out, next, soonest.max(mix.out_start - 50_000.0), mix.out_start - 2.0 * mix.out_beat, &[mix.shift])
}

// a line of one from earlier over this one, when their beats and notes meet
pub fn again(out: &Heard, earlier: &Heard, soonest: f64, until: f64) -> Option<Extra> {
    if !locks(out, earlier) {
        return None;
    }
    over_a_gap(Kind::Again, out, earlier, soonest, until, &[0, -1, 1])
}

fn over_a_gap(kind: Kind, out: &Heard, from: &Heard, soonest: f64, until: f64, shifts: &[i8]) -> Option<Extra> {
    let (first, _) = line(from)?;
    let beats = from.meter() * 2;
    let (at, beat, shift) = gap(out, soonest, until, from.sound.get(first..first + beats)?, shifts)?;
    let grid = from.grid(from.beats[first])?;
    let from_beat = nearest(grid.period, beat);
    Some(Extra { kind, at, beat, from: grid.snap(from.beats[first]), from_beat, beats, times: 1, shift })
}

// where another song's chorus could be sung over this one's music: eight bars whose beats and notes agree all the way through
pub fn mashup(out: &Heard, guest: &Heard, soonest: f64, until: f64) -> Option<Extra> {
    let long = guest.meter() * 8;
    // two people playing by hand can't be held together this long by a line drawn through their beats
    let even = |h: &Heard, from: usize, grid: &super::hear::Grid| (0..long).all(|n| (h.beats[from + n] - grid.first - ((h.beats[from] - grid.first) / grid.period).round() * grid.period - n as f64 * grid.period).abs() < 28.0);
    if !locks(out, guest) || out.meter() != 4 || !out.voiced || !guest.voiced {
        return None;
    }
    let sung = |h: &Heard, ms: f64, period: f64| over(h, ms, long, period).map(|v| f32::from(u8::from(v > 0.45))).sum::<f32>() / long as f32;
    let (_, from, theirs) = guest
        .bars
        .iter()
        .enumerate()
        .filter(|(i, b)| guest.phrase(*i) >= 4 && **b + long + 1 < guest.beats.len() && guest.beats[**b] > guest.starts_ms && guest.beats[**b + long] < guest.ends_ms)
        .filter_map(|(_, b)| {
            let grid = guest.grid(guest.beats[*b])?;
            let ms = guest.beats[*b];
            let share = sung(guest, ms, grid.period);
            (share > 0.6 && even(guest, *b, &grid)).then(|| (share * 0.6 + guest.hook_over(ms, ms + long as f64 * grid.period), *b, grid))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    let line = guest.sound.get(from..from + long)?;
    let mut best: Option<(f32, f64, f64, i8)> = None;
    for (i, b) in out.bars.iter().enumerate().filter(|(i, b)| out.phrase(*i) >= 4 && **b + long + 1 < out.beats.len()) {
        let at = out.beats[*b];
        let Some(grid) = out.grid(at).filter(|g| at >= soonest && out.beats[*b + long] <= until && even(out, *b, g)) else { continue };
        if out.stops(at, at + long as f64 * grid.period).is_some() {
            continue;
        }
        // the less there is to take out the cleaner it is
        let ours = sung(out, at, grid.period);
        for shift in [0i8, -1, 1] {
            let bars: Vec<f32> = line.chunks(4).zip(out.sound[*b..].chunks(4)).map(|(t, o)| t.iter().zip(o).map(|(t, o)| chord(o, t, shift)).sum::<f32>() / 4.0).collect();
            let (mean, least) = (bars.iter().sum::<f32>() / bars.len() as f32, bars.iter().copied().fold(f32::MAX, f32::min));
            let fits = mean - 0.06 * f32::from(shift.abs()) - ours * 0.12 + out.phrase(i) as f32 * 0.005;
            // one bar that rubs spoils it, so it's rather not done at all
            if mean > 0.2 && least > 0.04 && ours < 0.7 && best.is_none_or(|(f, ..)| fits > f) {
                best = Some((fits, grid.snap(at), grid.period, shift));
            }
        }
    }
    let (_, at, beat, shift) = best?;
    Some(Extra { kind: Kind::Mashup, at, beat, from: theirs.snap(guest.beats[from]), from_beat: nearest(theirs.period, beat), beats: long, times: 1, shift })
}

// a third song's drums from two bars before the hand-over, or from its start when there's no time for that, until its own drums have changed hands
pub fn drums(out: &Heard, third: &Heard, mix: &Mix, soonest: f64) -> Option<Extra> {
    let meter = out.meter();
    if !mix.matched || !locks(out, third) || mix.length < 24.0 {
        return None;
    }
    let early = [2, 0].into_iter().find(|bars| mix.out_start - (meter * bars) as f64 * mix.out_beat >= soonest)?;
    let at = mix.out_start - (meter * early) as f64 * mix.out_beat;
    // the two bars with the most going on up top
    let long = meter * 2;
    let busy = |b: usize| third.sound[b..b + long].iter().map(|s| s.hits[4..].iter().map(|h| h.min(4.0)).sum::<f32>()).sum::<f32>();
    let first = third.bars.iter().copied().filter(|b| b + long < third.sound.len() && third.beats[*b] > third.starts_ms).max_by(|a, b| busy(*a).total_cmp(&busy(*b)))?;
    let grid = third.grid(third.beats[first])?;
    let times = early / 2 + (mix.length * 0.375 / long as f32).round().max(1.0) as usize;
    Some(Extra { kind: Kind::Drums, at, beat: mix.out_beat, from: grid.snap(third.beats[first]), from_beat: nearest(grid.period, mix.out_beat), beats: long, times, shift: 0 })
}

// a song in half or double time counts its beats the other's way
fn nearest(period: f64, beat: f64) -> f64 {
    [period, period * 2.0, period / 2.0].into_iter().min_by(|a, b| (a / beat).ln().abs().total_cmp(&(b / beat).ln().abs())).unwrap_or(period)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dj::hear::tests::heard;
    use crate::dj::plan::{plan, Wish};

    #[test]
    fn a_mashup_needs_two_songs_that_fit_all_the_way_through() {
        let song = |sung: std::ops::Range<usize>| { let h = heard(124.0, 120.0, 55.0, 0.0); Heard { vocal: (0..h.vocal.len()).map(|s| if sung.contains(&s) { 0.9 } else { 0.0 }).collect(), voiced: true, ..h } };
        let (a, b) = (song(200..201), song(30..80));
        let m = mashup(&a, &b, 20_000.0, 110_000.0).unwrap();
        assert!(m.beats == 32 && m.at >= 20_000.0 && m.at + 32.0 * m.beat <= 110_200.0 && (28_000.0..66_000.0).contains(&m.from), "{m:?}");
        // over the bars with the same chords
        assert!(((m.at - m.from) / (m.beat * 16.0)).fract().abs() < 0.02 || ((m.at - m.from) / (m.beat * 16.0)).fract().abs() > 0.98, "{m:?}");
        assert!(mashup(&song(0..120), &b, 20_000.0, 110_000.0).is_none(), "this one is sung from end to end");
        assert!(mashup(&a, &song(200..201), 20_000.0, 110_000.0).is_none(), "nobody sings in that one");
        let mut swung = song(30..80);
        swung.beats.iter_mut().enumerate().for_each(|(n, b)| *b += 45.0 * (n as f64 * 0.4).sin());
        assert!(mashup(&a, &swung, 20_000.0, 110_000.0).is_none(), "played by hand");
        let tuned = Heard { sound: b.sound.iter().map(|s| Beat { notes: std::array::from_fn(|n| s.notes[(n + 6) % 12]), ..*s }).collect(), ..b.clone() };
        let moved = mashup(&a, &tuned, 20_000.0, 110_000.0);
        assert!(moved.is_none(), "{moved:?}");
    }

    #[test]
    fn a_line_goes_where_nobody_sings_and_comes_from_where_someone_does() {
        let (mut a, mut b) = (heard(124.0, 120.0, 55.0, 0.0), heard(126.0, 120.0, 55.0, 0.0));
        a.vocal = (0..a.vocal.len()).map(|s| if (20..50).contains(&s) { 0.9 } else { 0.0 }).collect();
        b.vocal = (0..b.vocal.len()).map(|s| if (40..60).contains(&s) { 0.9 } else { 0.0 }).collect();
        let mix = plan(&a, &b, &Wish { earliest: 60_000.0, swap: (75_000.0, 100_000.0), parts: true, wild: 0.5, tricks: false, urge: None, recent: Vec::new(), apart_from: Some(0.0), likes: Default::default() });
        let t = tease(&a, &b, &mix, 5000.0).unwrap();
        let end = t.at + t.beat * t.beats as f64;
        assert!(t.at >= 5000.0 && end < mix.out_start && !(19_000.0..50_000.0).contains(&t.at) && (39_000.0..58_000.0).contains(&t.from), "{t:?}");
        // on a bar of this one
        let bar = 60_000.0 / 124.0 * 4.0;
        assert!(((t.at / bar) - (t.at / bar).round()).abs() < 0.06);
        // with singing everywhere there's no room, and with none there's no line
        assert!(tease(&Heard { vocal: vec![0.9; 200], ..a.clone() }, &b, &mix, 5000.0).is_none());
        assert!(tease(&a, &Heard { vocal: vec![0.0; 200], ..b.clone() }, &mix, 5000.0).is_none());
        assert!(again(&a, &heard(97.0, 120.0, 55.0, 0.0), 5000.0, 50_000.0).is_none());
        // one from earlier, in a gap before the hand-over
        let back = again(&a, &b, 5000.0, mix.out_start - 8000.0).unwrap();
        assert!(back.kind == Kind::Again && back.at >= 5000.0 && back.at < mix.out_start - 8000.0);
        let long = Mix { length: 32.0, ..mix.clone() };
        for (soonest, bars) in [(5000.0, 2.0), (mix.out_start - 100.0, 0.0)] {
            let d = drums(&a, &b, &long, soonest).unwrap();
            assert!((long.out_start - d.at - bars * 4.0 * long.out_beat).abs() < 1.0 && d.at + d.beat * (d.beats * d.times) as f64 > long.out_start + 7.0 * long.out_beat, "{d:?}");
        }
        assert!(drums(&a, &b, &long, mix.out_start + 100.0).is_none());
    }
}
