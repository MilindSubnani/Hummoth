// how the voice, drums, bass and the rest of a song each change hands at their own moment, drums first and the singers never together

use super::moves::{fade_in, fade_out, ramp, smooth};
use super::split::{BASS, DRUMS, REST, VOICE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hands {
    // for the voice, drums, bass and the rest, the beats this song's leaves over, and the ones the next song's comes in over
    leaves: [(f32, f32); 4],
    comes: [(f32, f32); 4],
}

impl Hands {
    // for beats laid on each other, the singer changing at this beat
    pub fn locked(length: f32, swap: f32, voice: f32) -> Self {
        let mut both = [(0.0, 0.0); 4];
        both[DRUMS] = (length * 0.125, length * 0.375);
        // two bass notes at once are mud, so it goes over in the two beats around the bar
        both[BASS] = (swap - 1.0, swap + 1.0);
        both[REST] = (length * 0.35, length * 0.8);
        let (mut leaves, mut comes) = (both, both);
        leaves[VOICE] = (voice - 1.5, voice + 0.5);
        comes[VOICE] = (voice - 0.5, voice + 0.5);
        Self { leaves, comes }
    }

    // for beats that can't meet, this song's drums and bass are gone before the next one's come, with only chords and a voice across the gap
    pub fn apart(length: f32, swap: f32, voice: f32) -> Self {
        let mut leaves = [(0.0, 0.0); 4];
        leaves[DRUMS] = (length * 0.05, swap - length * 0.12);
        leaves[BASS] = (length * 0.15, swap - length * 0.06);
        leaves[REST] = (swap - length * 0.15, length * 0.95);
        leaves[VOICE] = (voice - 1.5, voice + 0.5);
        let mut comes = [(0.0, 0.0); 4];
        comes[REST] = (length * 0.12, swap);
        comes[DRUMS] = (swap - 0.5, swap);
        comes[BASS] = (swap - 0.5, swap);
        comes[VOICE] = (voice - 0.5, voice + 0.5);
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

    // the best beat for the singer to change, from how much each song sings on every beat, and how much singing it cuts off, in beats
    pub fn voice_at(ours: &[f32], theirs: &[f32]) -> (f32, f32) {
        let n = ours.len().min(theirs.len());
        let mut best = (n as f32 / 2.0, f32::MAX);
        for at in n / 8..=n {
            let lost: f32 = ours[at..n].iter().sum::<f32>() + theirs[..at].iter().sum::<f32>();
            // never in the middle of a line when there's a breath nearby
            let near = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
            let mid = near(ours, at).min(near(ours, at.saturating_sub(1))) * 3.0 + near(theirs, at).min(near(theirs, at.saturating_sub(1))) * 3.0;
            // a tie goes to the later one, so a line rings out over the new beat
            let cost = lost + mid - at as f32 * 0.01;
            if cost < best.1 {
                best = (at as f32, cost);
            }
        }
        (best.0, best.1.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_whole_before_and_after_and_singers_never_meet() {
        for hands in [Hands::locked(32.0, 16.0, 20.0), Hands::apart(16.0, 8.0, 9.0)] {
            assert_eq!(hands.gains(false, 0.0), [1.0; 4]);
            assert_eq!(hands.gains(true, 0.0), [0.0; 4]);
            assert!(hands.gains(false, 33.0).iter().all(|g| *g < 1e-3) && hands.gains(true, 33.0).iter().all(|g| *g > 0.999));
            assert!((0..320).all(|b| { let b = b as f32 / 10.0; hands.gains(false, b)[VOICE] * hands.gains(true, b)[VOICE] < 0.25 }));
        }
        let hands = Hands::locked(32.0, 16.0, 24.0);
        // the next song's drums under this one's voice, which is the whole point
        assert!(hands.gains(true, 14.0)[DRUMS] > 0.99 && hands.gains(false, 14.0)[DRUMS] < 0.01 && hands.gains(false, 20.0)[VOICE] > 0.99);
        // with no shared beat there's never two sets of drums
        assert!((0..160).all(|b| { let (a, b) = (Hands::apart(16.0, 8.0, 9.0).gains(false, b as f32 / 10.0), Hands::apart(16.0, 8.0, 9.0).gains(true, b as f32 / 10.0)); a[DRUMS] * b[DRUMS] < 0.01 }));
    }

    #[test]
    fn the_singer_changes_between_two_lines() {
        let mut ours = [0.0; 32];
        ours[..18].fill(0.9);
        let mut theirs = [0.0; 32];
        theirs[22..].fill(0.9);
        let (at, lost) = Hands::voice_at(&ours, &theirs);
        assert!((18.0..=22.0).contains(&at) && lost < 0.1, "{at} {lost}");
        // both singing all through has to cost something
        assert!(Hands::voice_at(&[0.9; 32], &[0.9; 32]).1 > 10.0);
    }
}
