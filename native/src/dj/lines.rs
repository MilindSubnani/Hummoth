// the lines somebody sings, to within a few hundredths of a second, and the moment a singer can go or come without a word being cut

use super::hear::{Beat, Heard};
use serde::{Deserialize, Serialize};

// one line from its first sound to its last, held notes and all, in milliseconds
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub from: f64,
    pub to: f64,
    // 1 for the singer the song is about, near 0 for a shout or a choir behind them
    pub lead: f32,
    // how much of each note from C it holds, one long altogether
    pub notes: [f32; 12],
    // it follows the one before without a breath, so the two are one to whoever listens
    pub runs_on: bool,
}

// what's known about the voice at one moment
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    // the power of the voice and of everything
    pub voice: f32,
    pub whole: f32,
    pub notes: [f32; 12],
}

// a breath shorter than this is part of a word
const BREATH: f64 = 140.0;
// and one shorter than this is between two words, not two lines
pub const BETWEEN: f64 = 330.0;
// somebody who's silent for this long has finished what they were saying, and after less they may only have taken a breath
pub const DONE: f64 = 1300.0;

// how unfinished it sounds to leave a singer in a silence this long, 0 for not at all
pub fn unfinished(silence: f64) -> f32 {
    0.45 * (1.0 - silence.max(0.0) / DONE).max(0.0) as f32
}
const SHORTEST: f64 = 140.0;

fn db(v: f32) -> f32 {
    10.0 * (v + 1e-12).log10()
}

// the lines in moments this many milliseconds apart, the first of them at a time of its own
pub fn find(moments: &[Moment], first: f64, step: f64) -> Vec<Line> {
    // a hit that leaks into the voice is over in a moment, so each is looked at with its neighbours
    let near = |i: usize| {
        let span = &moments[i.saturating_sub(1)..(i + 2).min(moments.len())];
        let n = span.len() as f32;
        (span.iter().map(|m| m.voice).sum::<f32>() / n, span.iter().map(|m| m.whole).sum::<f32>() / n)
    };
    let all: Vec<(f32, f32)> = (0..moments.len()).map(near).collect();
    let mut sung: Vec<f32> = all.iter().filter(|(v, w)| *v > w * 0.08 && *w > 1e-10).map(|a| a.0).collect();
    // a second or so of what might be a voice isn't a singer
    if (sung.len() as f64) * step < 1200.0 {
        return Vec::new();
    }
    sung.sort_unstable_by(f32::total_cmp);
    let usual = db(sung[sung.len() * 4 / 5]);
    // what's left in the voice when nobody sings is instruments that leak into it, more in some songs than in others
    let audible = all.iter().map(|a| a.1).fold(0.0, f32::max) * 1e-4;
    let mut left: Vec<f32> = all.iter().filter(|a| a.1 > audible).map(|a| db(a.0) - usual).collect();
    left.sort_unstable_by(f32::total_cmp);
    let floor = left.get(left.len() / 10).copied().unwrap_or(-60.0);
    let ends = (floor * 0.3).clamp(-21.0, -8.0);
    let begins = (ends + 2.0).max(-10.0);
    let loud = |i: usize| (db(all[i].0) - usual, all[i].0 / all[i].1.max(1e-12));
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < all.len() {
        let (level, share) = loud(at);
        if level < begins || share < 0.07 {
            at += 1;
            continue;
        }
        // from where it first swells to where its last sound has died away
        let mut from = at;
        while from > 0 && at - from < (150.0 / step) as usize && loud(from - 1).0 > ends && loud(from - 1).1 > 0.07 {
            from -= 1;
        }
        let mut to = at;
        while to + 1 < all.len() && loud(to + 1).0 > ends && loud(to + 1).1 > 0.07 {
            to += 1;
        }
        match spans.last_mut() {
            Some(last) if (from.saturating_sub(last.1)) as f64 * step < BREATH => last.1 = to,
            _ => spans.push((from, to)),
        }
        at = to + 1;
    }
    spans.retain(|(a, b)| (b + 1 - a) as f64 * step >= SHORTEST);
    let runs_on: Vec<bool> = (0..spans.len()).map(|i| i > 0 && (spans[i].0 - spans[i - 1].1) as f64 * step < BETWEEN).collect();
    spans
        .into_iter()
        .zip(runs_on)
        .map(|((a, b), runs_on)| {
            let span = &moments[a..=b];
            let mut notes = [0.0f32; 12];
            span.iter().for_each(|m| notes.iter_mut().zip(m.notes).for_each(|(n, v)| *n += v));
            let long = notes.iter().map(|n| n * n).sum::<f32>().sqrt().max(1e-9);
            let level = db(span.iter().map(|m| m.voice).sum::<f32>() / span.len() as f32) - usual;
            let secs = span.len() as f32 * step as f32 / 1000.0;
            // the one the song is about is about as loud as the voice ever is, and says more than a word
            let lead = ((level + 13.0) / 8.0).clamp(0.0, 1.0) * (0.45 + secs / 1.1).min(1.0);
            Line { from: (first + a as f64 * step).max(0.0).round(), to: (first + (b + 1) as f64 * step).round(), lead: (lead * 100.0).round() / 100.0, notes: notes.map(|n| (n / long * 1000.0).round() / 1000.0), runs_on }
        })
        .collect()
}

// the words' own times beside what was heard: where one line runs into the next the words say where, and what nobody wrote down is hardly a singer
// none of it is believed unless the two agree, since the words are often another version's
pub fn with_words(lines: &[Line], words: &[f64]) -> Option<Vec<Line>> {
    const NEAR: f64 = 260.0;
    if words.len() < 8 || lines.len() < 6 {
        return None;
    }
    let off = |t: f64, by: f64| lines.iter().map(|l| (l.from - t - by).abs()).fold(f64::MAX, f64::min);
    // words are often a little early or late all through
    let fits = |by: f64| words.iter().filter(|t| off(**t, by) < NEAR).count();
    let by = (-40..=40).map(|n| f64::from(n) * 50.0).max_by_key(|by| (fits(*by), -(by.abs() as i64)))?;
    // and then as near as the middling one of them says
    let mut left: Vec<f64> = words.iter().filter_map(|t| lines.iter().map(|l| l.from - t - by).min_by(|a, b| a.abs().total_cmp(&b.abs()))).filter(|d| d.abs() < NEAR).collect();
    left.sort_by(f64::total_cmp);
    let by = by + left.get(left.len() / 2).copied().unwrap_or(0.0);
    let inside = words.iter().filter(|t| lines.iter().any(|l| (l.from - NEAR..l.to).contains(&(**t + by)))).count();
    if fits(by) * 2 < words.len() || inside * 10 < words.len() * 8 {
        return None;
    }
    let mut out = Vec::with_capacity(lines.len() + words.len());
    for line in lines {
        // where the words begin a line there is one, however short the breath before it
        let mut rest = Line { runs_on: line.runs_on && !words.iter().any(|t| (t + by - line.from).abs() < NEAR), ..*line };
        for t in words.iter().map(|t| t + by) {
            if t > rest.from + 700.0 && t < rest.to - 500.0 {
                out.push(Line { to: t - 30.0, ..rest });
                rest = Line { from: t - 30.0, runs_on: true, ..rest };
            }
        }
        // a line has somebody's words near its start, or it's an instrument that sounds like a voice
        let written = words.iter().any(|t| (line.from - 6000.0..line.to).contains(&(t + by)));
        if !written {
            rest.lead *= 0.5;
        }
        out.push(rest);
    }
    Some(out)
}

impl Heard {
    // how surely somebody is singing at a moment, 0 to 1
    pub fn sings(&self, ms: f64) -> f32 {
        if self.lines.is_empty() {
            return self.vocal.get((ms.max(0.0) / 1000.0) as usize).copied().unwrap_or(0.0);
        }
        self.line_at(ms).map_or(0.0, |l| if l.lead > 0.45 { 1.0 } else { 0.35 })
    }

    pub fn line_at(&self, ms: f64) -> Option<&Line> {
        let next = self.lines.partition_point(|l| l.from <= ms);
        self.lines[..next].last().filter(|l| ms < l.to)
    }

    // the share of a stretch that's sung
    pub fn sung(&self, from: f64, to: f64) -> f32 {
        if self.lines.is_empty() {
            let (a, b) = ((from.max(0.0) / 1000.0) as usize, (to.max(0.0) / 1000.0) as usize);
            let b = b.max(a);
            return (a..=b).map(|s| self.vocal.get(s).copied().unwrap_or(0.0)).sum::<f32>() / (b - a + 1) as f32;
        }
        let first = self.lines.partition_point(|l| l.to <= from);
        let held: f64 = self.lines[first..].iter().take_while(|l| l.from < to).map(|l| (l.to.min(to) - l.from.max(from)).max(0.0) * if l.lead > 0.45 { 1.0 } else { 0.35 }).sum();
        (held / (to - from).max(1.0)) as f32
    }

    // the line being sung through a moment, with what's left of it, and none when only its last breath is
    pub fn through(&self, ms: f64) -> Option<(&Line, f64)> {
        self.line_at(ms).filter(|l| l.lead > 0.25 && ms - l.from > 90.0 && l.to - ms > 90.0).map(|l| (l, l.to - ms))
    }

    // how bad it is for the voice to go at a moment, 0 to 1: worst in a word, and still felt in the short breath between two halves of a sentence
    pub fn torn(&self, ms: f64) -> f32 {
        let i = self.lines.partition_point(|l| l.to - 90.0 <= ms);
        let Some(l) = self.lines.get(i) else { return 0.0 };
        if l.lead <= 0.25 {
            return 0.0;
        }
        if ms - l.from > 90.0 {
            let end = self.lines[i + 1..].iter().take_while(|n| n.runs_on).last().map_or(l.to, |n| n.to);
            return (0.35 + 0.65 * l.lead) * ((end - ms) / 350.0).min(1.0) as f32;
        }
        // between two lines it depends on whether what was said is done
        self.lines[..i].last().filter(|p| ms - p.to < DONE && p.lead > 0.25).map_or(0.0, |p| unfinished(l.from - p.to))
    }

    // how long nobody sings from here on
    pub fn quiet_for(&self, ms: f64) -> f64 {
        if self.line_at(ms).is_some_and(|l| l.lead > 0.45) {
            return 0.0;
        }
        self.lines.iter().find(|l| l.from >= ms && l.lead > 0.45).map_or(self.length_ms, |l| l.from) - ms
    }
}

// how a song is sung, which says how it wants to be left
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manner {
    // hardly sung, or not at all
    Played,
    // a voice over a beat that carries on by itself
    Club,
    // verse and chorus
    Song,
    // more words than notes
    Spoken,
    // sung by people who keep their own time
    Free,
}

pub fn manner(h: &Heard) -> Manner {
    let lead: Vec<&Line> = h.lines.iter().filter(|l| l.lead > 0.45).collect();
    let held: f64 = lead.iter().map(|l| l.to - l.from).sum();
    let share = held / (h.ends_ms - h.starts_ms).max(1.0);
    if share < 0.08 {
        return Manner::Played;
    }
    if !h.steady() {
        return Manner::Free;
    }
    // sung lines sit on a few notes, spoken ones are spread over all of them
    let pointed = lead.iter().map(|l| l.notes.iter().fold(0.0f32, |a, b| a.max(*b)) * (l.to - l.from) as f32).sum::<f32>() / held.max(1.0) as f32;
    if pointed < 0.45 && share > 0.35 {
        Manner::Spoken
    } else if h.bpm.is_some_and(|b| b >= 115.0) && share < 0.45 {
        Manner::Club
    } else {
        Manner::Song
    }
}

// how a melody sits on somebody else's chords, from about 1 for in tune to below 0 for sour
pub fn in_tune(line: &Line, under: &[Beat], shift: i8) -> f32 {
    if under.is_empty() || line.notes.iter().all(|n| *n == 0.0) {
        return 0.3;
    }
    let mut chord = [0.0f32; 12];
    under.iter().for_each(|b| (0..12).for_each(|i| chord[i] += b.notes[(i as i32 - i32::from(shift)).rem_euclid(12) as usize]));
    let long = chord.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-6);
    (0..12).map(|i| line.notes[i] * (chord[i] - 0.5 * (chord[(i + 1) % 12] + chord[(i + 11) % 12])) / long).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    // a voice that sings between these seconds over a band that never stops
    fn moments(sung: &[(f64, f64, f32)], secs: f64) -> Vec<Moment> {
        (0..(secs * 50.0) as usize)
            .map(|i| {
                let t = i as f64 / 50.0;
                let voice = sung.iter().find(|(a, b, _)| (*a..*b).contains(&t)).map_or(1e-6, |s| s.2);
                let mut notes = [0.0; 12];
                notes[0] = voice;
                Moment { voice, whole: voice + 0.5, notes }
            })
            .collect()
    }

    #[test]
    fn every_breath_is_seen_and_no_line_is_made_up() {
        let sung = [(2.0, 4.5, 1.0), (4.9, 7.0, 0.8), (7.1, 9.0, 0.9), (12.0, 12.3, 0.12), (15.0, 19.0, 1.0)];
        let lines = find(&moments(&sung, 24.0), 0.0, 20.0);
        let at: Vec<(f64, f64)> = lines.iter().map(|l| (l.from / 1000.0, l.to / 1000.0)).collect();
        // a tenth of a second between two words isn't a breath, and four tenths are
        assert_eq!(lines.len(), 4, "{at:?}");
        for (found, meant) in at.iter().zip([(2.0, 4.5), (4.9, 9.0), (12.0, 12.3), (15.0, 19.0)]) {
            assert!((found.0 - meant.0).abs() < 0.05 && (found.1 - meant.1).abs() < 0.05, "{at:?}");
        }
        // a quiet word on its own is no lead
        assert!(lines[0].lead > 0.9 && lines[2].lead < 0.45 && lines[0].notes[0] > 0.99, "{lines:?}");
        assert!(find(&moments(&[], 20.0), 0.0, 20.0).is_empty());
        let h = Heard { lines, length_ms: 24_000.0, ends_ms: 24_000.0, ..Heard::default() };
        assert!(h.sings(3000.0) == 1.0 && h.sings(4700.0) == 0.0 && h.sings(12_100.0) < 0.5 && h.through(4000.0).unwrap().1 > 400.0 && h.through(4480.0).is_none());
        assert!((h.sung(4000.0, 5000.0) - 0.6).abs() < 0.08 && h.quiet_for(9500.0) > 5000.0);
    }

    #[test]
    fn the_words_say_where_a_line_runs_into_the_next() {
        let line = |from: f64, to: f64| Line { from, to, lead: 1.0, ..Line::default() };
        let mut lines: Vec<Line> = (0..10).map(|n| line(f64::from(n) * 5000.0, f64::from(n) * 5000.0 + 3500.0)).collect();
        lines.push(line(60_000.0, 68_000.0));
        lines.push(line(90_000.0, 91_000.0));
        // written a third of a second early all through
        let mut words: Vec<f64> = (0..10).map(|n| f64::from(n) * 5000.0 - 330.0).collect();
        words.extend([59_670.0, 63_670.0]);
        let better = with_words(&lines, &words).unwrap();
        assert_eq!(better.len(), 13);
        assert!(better[11].runs_on && (better[11].from - 64_000.0).abs() < 80.0 && better[12].lead == 0.5, "{better:?}");
        // another version's words are left alone
        let other: Vec<f64> = (0..12).map(|n| f64::from(n * n) * 611.0 + 2400.0).collect();
        assert!(with_words(&lines, &other).is_none());
    }
}
