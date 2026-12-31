// how the voice, drums, bass and the rest of a song each change hands at their own moment, drums first and no singer cut off

use super::moves::{fade_in, fade_out, ramp, smooth};
use super::split::{BASS, DRUMS, REST, VOICE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hands {
    // for the voice, drums, bass and the rest, the beats this song's leaves over, and the ones the next song's comes in over
    leaves: [(f32, f32); 4],
    comes: [(f32, f32); 4],
}

impl Hands {
    // for beats laid on each other, the singers changing when they've finished
    pub fn locked(length: f32, swap: f32, turn: Turn) -> Self {
        let mut both = [(0.0, 0.0); 4];
        both[DRUMS] = (length * 0.125, length * 0.375);
        // two bass notes at once are mud, so it goes over in the two beats around the bar
        both[BASS] = (swap - 1.0, swap + 1.0);
        both[REST] = (length * 0.35, length * 0.8);
        let (mut leaves, mut comes) = (both, both);
        leaves[VOICE] = turn.leaves;
        comes[VOICE] = turn.comes;
        Self { leaves, comes }
    }

    // for beats that can't meet, this song's drums and bass are gone before the next one's come, with only chords and a voice across the gap
    pub fn apart(length: f32, swap: f32, turn: Turn) -> Self {
        let mut leaves = [(0.0, 0.0); 4];
        leaves[DRUMS] = (length * 0.05, swap - length * 0.12);
        leaves[BASS] = (length * 0.15, swap - length * 0.06);
        leaves[REST] = (swap - length * 0.15, length * 0.95);
        leaves[VOICE] = turn.leaves;
        let mut comes = [(0.0, 0.0); 4];
        comes[REST] = (length * 0.12, swap);
        comes[DRUMS] = (swap - 0.5, swap);
        comes[BASS] = (swap - 0.5, swap);
        comes[VOICE] = turn.comes;
        Self { leaves, comes }
    }

    // how much of the voice, drums, bass and the rest is heard at a beat
    pub fn gains(&self, incoming: bool, beat: f32) -> [f32; 4] {
        std::array::from_fn(|p| {
            let (from, to) = if incoming { self.comes[p] } else { self.leaves[p] };
            let t = smooth(ramp(beat, from, to));
            if incoming { fade_in(t) } else { fade_out(t) }
        })
    }

    // the beat this song's singer is gone by, which can be after everything else of it
    pub fn sung_until(&self) -> f32 {
        self.leaves[VOICE].1
    }
}

// the beats this song's singer leaves over, and the ones the next one comes in over
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub leaves: (f32, f32),
    pub comes: (f32, f32),
    // what the change costs in singing nobody hears, lines cut and voices on top of each other
    pub cost: f32,
    // a line is left unfinished, since there was no breath to change on
    pub cut: bool,
}

// a line in beats of the mix
#[derive(Clone, Copy, Debug)]
pub struct Sung {
    pub from: f32,
    pub to: f32,
    pub lead: f32,
    // there's no breath between it and the one before
    pub runs_on: bool,
    // how badly its notes sit on the other song's, 0 to 1
    pub sour: f32,
}

// score lost for every beat of two singers at once
const TOGETHER: f32 = 3.0;

impl Turn {
    // the best moment for each of the two: this song's singer finishes a line, held to its end, and the next one's starts with one
    // the last line may run on by itself for so many beats past the end of the mix, over nothing but the next song
    pub fn between(ours: &[Sung], theirs: &[Sung], length: f32, over: f32, beat_ms: f32) -> Self {
        let b = |ms: f32| ms / beat_ms;
        let heard = |l: &&Sung| l.lead > 0.2;
        let ours: Vec<&Sung> = ours.iter().filter(heard).filter(|l| l.to > 0.0 && l.from < length).collect();
        let theirs: Vec<&Sung> = theirs.iter().filter(heard).filter(|l| l.to > 0.0 && l.from < length + over).collect();
        let slack = b(60.0);
        let through = |lines: &[&Sung], at: f32| lines.iter().find(|l| l.from < at - slack && l.to > at + slack).map_or(0.0, |l| 0.4 + 0.6 * l.lead);
        let mut outs: Vec<f32> = ours.iter().map(|l| l.to).filter(|t| *t <= length + over).collect();
        // before the first line, and rather mid-line than never when nobody breathes
        outs.extend([0.0, length - 1.0]);
        let mut ins: Vec<f32> = theirs.iter().map(|l| l.from).filter(|f| (0.0..=length).contains(f)).collect();
        ins.push(0.0);
        let mut best: Option<(f32, f32, f32, bool)> = None;
        for &out in &outs {
            let rude = through(&ours, out);
            let breathless = ours.iter().any(|l| l.runs_on && (-b(120.0)..b(320.0)).contains(&(l.from - out)));
            // a line's end in the middle of a sentence is still the middle of it
            let unfinished = if out > 0.0 { ours.iter().filter(|l| l.from >= out - b(120.0)).map(|l| l.from - out).min_by(f32::total_cmp).map_or(0.0, |gap| super::lines::unfinished(f64::from(gap * beat_ms))) } else { 0.0 };
            for &inc in &ins {
                let late = through(&theirs, inc) + if theirs.iter().any(|l| l.runs_on && l.from == inc) { 0.2 } else { 0.0 };
                let left_out: f32 = ours.iter().map(|l| (l.to.min(length) - l.from.max(out)).max(0.0) * l.lead).sum::<f32>() + theirs.iter().map(|l| (l.to.min(inc) - l.from.max(0.0)).max(0.0) * l.lead).sum::<f32>();
                let mut both = 0.0;
                for a in &ours {
                    for t in &theirs {
                        both += (a.to.min(out).min(t.to) - a.from.max(inc).max(t.from).max(0.0)).max(0.0) * (a.lead * t.lead).sqrt();
                    }
                }
                let sour: f32 = ours.iter().map(|l| (l.to.min(out) - l.from.max(length * 0.5)).max(0.0) * l.sour).sum::<f32>() + theirs.iter().map(|l| (l.to.min(length * 0.55) - l.from.max(inc)).max(0.0) * l.sour).sum::<f32>();
                let cost = rude + late * 0.8 + unfinished + (left_out * 1.2 + sour * 1.5) / length + both * TOGETHER + (out - length).max(0.0) * 0.12 - out * 0.001 + if out == 0.0 || out == length - 1.0 { 0.05 } else { 0.0 };
                if best.is_none_or(|x| cost < x.0) {
                    best = Some((cost, out, inc, rude > 0.0 || breathless));
                }
            }
        }
        let (cost, out, inc, cut) = best.unwrap_or((0.0, 0.0, 0.0, false));
        // with nobody singing, what's left in the voice goes with the rest of the band
        let band = (length * 0.35, length * 0.8);
        let leaves = if ours.is_empty() { band } else if cut { (out - b(40.0), out + b(60.0)) } else if out <= 0.0 { (0.0, 0.5) } else { (out + b(20.0), out + b(240.0)) };
        let comes = if theirs.is_empty() { band } else if inc <= 0.0 { (0.0, 0.05) } else { (inc - b(200.0), inc - b(50.0)) };
        Self { leaves, comes, cost: cost.max(0.0), cut }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: f32, to: f32) -> Sung {
        Sung { from, to, lead: 1.0, runs_on: false, sour: 0.0 }
    }

    // both singers' lines and the beats of the mix they're cut off or talked over in
    fn spoilt(turn: &Turn, ours: &[Sung], theirs: &[Sung]) -> (f32, f32) {
        let hands = Hands::locked(32.0, 16.0, *turn);
        let (mut cut, mut both) = (0.0, 0.0);
        for n in 0..480 {
            let beat = n as f32 / 10.0;
            let on = |lines: &[Sung], g: f32, whole: &dyn Fn(&Sung) -> bool| lines.iter().any(|l| (l.from..l.to).contains(&beat) && whole(l)) && g < 0.7;
            // a line that's heard at its start has to be heard to its end, and the other way round
            cut += f32::from(u8::from(on(ours, hands.gains(false, beat)[VOICE], &|l| hands.gains(false, l.from.max(0.0))[VOICE] > 0.7))) * 0.1;
            cut += f32::from(u8::from(on(theirs, hands.gains(true, beat)[VOICE], &|l| hands.gains(true, l.to)[VOICE] > 0.7 && l.from > 0.0 && hands.gains(true, l.from + 0.1)[VOICE] > 0.3))) * 0.1;
            let sung = |lines: &[Sung]| lines.iter().any(|l| (l.from..l.to).contains(&beat));
            both += f32::from(u8::from(sung(ours) && sung(theirs) && hands.gains(false, beat)[VOICE] * hands.gains(true, beat)[VOICE] > 0.2)) * 0.1;
        }
        (cut, both)
    }

    #[test]
    fn every_part_is_whole_before_and_after() {
        let turn = Turn { leaves: (18.5, 20.5), comes: (19.5, 20.5), cost: 0.0, cut: false };
        for hands in [Hands::locked(32.0, 16.0, turn), Hands::apart(16.0, 8.0, Turn { leaves: (7.5, 9.5), comes: (8.5, 9.5), ..turn })] {
            assert_eq!(hands.gains(false, 0.0), [1.0; 4]);
            assert_eq!(hands.gains(true, 0.0), [0.0; 4]);
            assert!(hands.gains(false, 33.0).iter().all(|g| *g < 1e-3) && hands.gains(true, 33.0).iter().all(|g| *g > 0.999));
        }
        let hands = Hands::locked(32.0, 16.0, turn);
        // the next song's drums under this one's voice, which is the whole point
        assert!(hands.gains(true, 14.0)[DRUMS] > 0.99 && hands.gains(false, 14.0)[DRUMS] < 0.01 && hands.gains(false, 18.0)[VOICE] > 0.99);
        // with no shared beat there's never two sets of drums
        let apart = Hands::apart(16.0, 8.0, turn);
        assert!((0..160).all(|b| apart.gains(false, b as f32 / 10.0)[DRUMS] * apart.gains(true, b as f32 / 10.0)[DRUMS] < 0.01));
    }

    #[test]
    fn no_line_is_ever_cut_when_there_is_a_breath() {
        // a line that ends in the middle, one that runs past the end of the mix, and one that starts with a word before the bar
        let ours = [line(-3.0, 5.2), line(6.0, 13.4), line(15.0, 22.7), line(24.0, 34.6)];
        for theirs in [vec![], vec![line(23.4, 40.0)], vec![line(4.0, 9.0), line(15.5, 21.0), line(23.5, 30.0), line(35.0, 44.0)], vec![line(-2.0, 6.0), line(31.0, 47.0)]] {
            let turn = Turn::between(&ours, &theirs, 32.0, 8.0, 480.0);
            let (cut, both) = spoilt(&turn, &ours, &theirs);
            assert!(!turn.cut && cut < 0.3 && both < 1.0, "{turn:?} cut {cut} both {both}");
        }
        // the long last line is let out over the next song when nobody there is singing yet
        let turn = Turn::between(&ours, &[line(35.5, 44.0)], 32.0, 8.0, 480.0);
        assert!(turn.leaves.0 > 34.6 && turn.cost < 0.3, "{turn:?}");
        // and somebody who never breathes can't be left without cutting, which costs more than anything
        let turn = Turn::between(&[line(-10.0, 80.0)], &[], 32.0, 8.0, 480.0);
        assert!(turn.cut && turn.cost > 0.9, "{turn:?}");
        // a shout behind the singer doesn't stop anything
        let shout = Sung { lead: 0.1, ..line(21.0, 24.0) };
        assert!(Turn::between(&[line(2.0, 22.0), shout], &[line(23.0, 40.0)], 32.0, 8.0, 480.0).cost < 0.2);
    }
}
