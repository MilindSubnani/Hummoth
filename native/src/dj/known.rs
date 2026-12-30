// what the dj keeps between nights: how each song sounds, so none is listened to twice, and what the person it plays for likes

use super::hear::Heard;
use super::plan::Mix;
use super::split::{DRUMS, VOICE};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// goes up whenever the listening changes, so songs are heard afresh
const VERSION: u32 = 4;
const KEPT: usize = 800;

fn folder() -> PathBuf {
    mochy_core::profiles::base_dir().join("dj")
}

fn file(folder: &Path, id: &str) -> PathBuf {
    // a song on this device has its path in its name
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '.' }).collect();
    let name = if name.len() > 80 { format!("{}{:x}", &name[name.len() - 60..], id.bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ u64::from(b))) } else { name };
    folder.join(format!("heard-{VERSION}")).join(name + ".json")
}

pub fn heard(id: &str) -> Option<Heard> {
    serde_json::from_slice(&std::fs::read(file(&folder(), id)).ok()?).ok()
}

// asks the devices paired with this one what they heard in a song, true to let them listen to it first
type Ask = Box<dyn Fn(u32, &str, bool) -> Option<Vec<u8>> + Send + Sync>;
pub static ELSEWHERE: std::sync::OnceLock<Ask> = std::sync::OnceLock::new();

// known here, or by a paired device, and then it's known here too
pub fn heard_anywhere(id: &str, patient: bool) -> Option<Heard> {
    heard(id).or_else(|| {
        let theirs: Heard = serde_json::from_slice(&ELSEWHERE.get()?(VERSION, id, patient)?).ok()?;
        // one that isn't whole would be believed for good
        let whole = theirs.voiced && theirs.length_ms > 0.0 && theirs.sound.len() <= theirs.beats.len() && theirs.bars.iter().chain(&theirs.sections).all(|b| *b <= theirs.beats.len());
        whole.then(|| {
            crate::diag::log("a paired device had listened to this song already");
            keep(id, &theirs);
            theirs
        })
    })
}

pub fn keep(id: &str, heard: &Heard) {
    keep_in(&folder(), id, heard);
    let mut gists = GISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let all = gists.get_or_insert_with(read_gists);
    all.insert(id.into(), of(heard));
    if let Ok(bytes) = serde_json::to_vec(all) {
        write(&gists_file(), &bytes);
    }
}

pub fn knows(id: &str) -> bool {
    file(&folder(), id).exists()
}

// the little that's kept of every song ever heard, enough to tell what would go with what without reading each of them whole
static GISTS: std::sync::Mutex<Option<HashMap<String, Gist>>> = std::sync::Mutex::new(None);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Gist {
    bpm: Option<f32>,
    sure: f32,
    meter: usize,
    key: Option<(u8, bool)>,
    key_sure: f32,
    drive: f32,
    dance: f32,
    bass: f32,
    bright: f32,
}

fn of(h: &Heard) -> Gist {
    Gist { bpm: h.bpm, sure: h.sure, meter: h.meter, key: h.key, key_sure: h.key_sure, drive: h.drive, dance: h.dance, bass: h.bass_weight, bright: h.brightness }
}

fn gists_file() -> PathBuf {
    folder().join(format!("gists-{VERSION}.json"))
}

fn read_gists() -> HashMap<String, Gist> {
    std::fs::read(gists_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

// a song it has listened to before, with nothing in it but how it is as a whole
pub fn gist(id: &str) -> Option<Heard> {
    let mut gists = GISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let g = *gists.get_or_insert_with(read_gists).get(id)?;
    Some(g.whole())
}

impl Gist {
    fn whole(&self) -> Heard {
        let g = self;
        // as many beats as a steady song has at least, or it would pass for one without any
        let beats = g.bpm.map(|b| (0..16).map(|n| f64::from(n) * 60_000.0 / f64::from(b)).collect()).unwrap_or_default();
        Heard { beats, bpm: g.bpm, sure: g.sure, meter: g.meter, key: g.key, key_sure: g.key_sure, drive: g.drive, dance: g.dance, bass_weight: g.bass, brightness: g.bright, ..Heard::default() }
    }
}

fn write(path: &Path, bytes: &[u8]) {
    let half = path.with_extension("part");
    // losing one only means listening again
    let _ = path.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&half, bytes).and_then(|()| std::fs::rename(&half, path));
}

fn keep_in(folder: &Path, id: &str, heard: &Heard) {
    let path = file(folder, id);
    if let Ok(bytes) = serde_json::to_vec(heard) {
        write(&path, &bytes);
    }
    let Some(all) = path.parent().and_then(|p| std::fs::read_dir(p).ok()) else { return };
    let mut all: Vec<_> = all.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    if all.len() > KEPT {
        all.sort();
        all[..all.len() - KEPT].iter().for_each(|(_, old)| drop(std::fs::remove_file(old)));
    }
}

// what's liked, learned from what's skipped, stayed with and called fire
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Taste {
    songs: HashMap<String, f32>,
    artists: HashMap<String, f32>,
    pub blends: Blends,
    // pairs of hand-overs judged by ear
    pub trained: u32,
    pub told: super::asks::Told,
}

// the kinds of hand-over, each liked from -1 to 1
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Blends {
    pub long: f32,
    // one song's voice carried over the other's beat
    pub voice_over: f32,
    // the next song's pitch moved to fit
    pub moved: f32,
    // one that lets itself be heard, with an echo or a spin and a drop
    pub bold: f32,
}

// how much a hand-over is of each kind, -1 to 1
fn kinds(mix: &Mix) -> Blends {
    let over = mix.hands.map_or(0.0, |h| (0..mix.length as usize).filter(|b| h.gains(false, *b as f32)[VOICE] > 0.7 && h.gains(true, *b as f32)[DRUMS] > 0.7).count() as f32 / mix.length);
    Blends { long: if mix.length > 40.0 { 1.0 } else if mix.length > 20.0 { 0.0 } else { -1.0 }, voice_over: (over * 4.0 - 1.0).clamp(-1.0, 1.0), moved: if mix.shift == 0 { -1.0 } else { 1.0 }, bold: if mix.mv.drops() { 1.0 } else { -1.0 } }
}

// how unlike two hand-overs are, in the ways people have a taste for
pub fn apart(a: &Mix, b: &Mix) -> f32 {
    let (a, b) = (kinds(a), kinds(b));
    (a.long - b.long).abs() + (a.voice_over - b.voice_over).abs() + 0.7 * (a.moved - b.moved).abs() + 0.8 * (a.bold - b.bold).abs()
}

impl Blends {
    pub fn like(&self, mix: &Mix) -> f32 {
        let k = kinds(mix);
        0.3 * (self.long * k.long + self.voice_over * k.voice_over + self.moved * k.moved + self.bold * k.bold)
    }
}

impl Taste {
    pub fn read() -> Self {
        std::fs::read(folder().join("taste.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            write(&folder().join("taste.json"), &bytes);
        }
    }

    // a word about a song, which says a little about who made it too
    pub fn song(&mut self, id: &str, artist: Option<&str>, how: f32) {
        let nudge = |held: &mut f32, by: f32| *held = (*held * 0.95 + by).clamp(-2.0, 2.0);
        nudge(self.songs.entry(id.into()).or_default(), how);
        if let Some(artist) = artist {
            nudge(self.artists.entry(artist.to_lowercase()).or_default(), how * 0.3);
        }
    }

    pub fn artists(&self) -> impl Iterator<Item = (&String, f32)> {
        self.artists.iter().map(|(n, v)| (n, *v))
    }

    pub fn forget_artist(&mut self, name: &str) {
        self.artists.remove(name);
    }

    pub fn blend(&mut self, mix: &Mix, how: f32) {
        let k = kinds(mix);
        for (held, kind) in [(&mut self.blends.long, k.long), (&mut self.blends.voice_over, k.voice_over), (&mut self.blends.moved, k.moved), (&mut self.blends.bold, k.bold)] {
            *held = (*held + kind * how * 0.2).clamp(-1.0, 1.0);
        }
    }

    // one hand-over was picked over another, so what they have in common says nothing
    pub fn rather(&mut self, picked: &Mix, other: &Mix) {
        let (a, b) = (kinds(picked), kinds(other));
        self.trained += 1;
        for (held, by) in [(&mut self.blends.long, a.long - b.long), (&mut self.blends.voice_over, a.voice_over - b.voice_over), (&mut self.blends.moved, a.moved - b.moved), (&mut self.blends.bold, a.bold - b.bold)] {
            *held = (*held + by * 0.09).clamp(-1.0, 1.0);
        }
    }

    // -1 to 1
    pub fn of(&self, id: &str, artist: Option<&str>) -> f32 {
        let artist = artist.and_then(|a| self.artists.get(&a.to_lowercase())).copied().unwrap_or(0.0);
        (self.songs.get(id).copied().unwrap_or(0.0) + artist).tanh()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_heard_once_are_known_and_taste_moves_both_ways() {
        let dir = std::env::temp_dir().join(format!("hummoth-dj-{}", std::process::id()));
        let heard = Heard { length_ms: 1234.5, bpm: Some(99.5), bare: vec![true, false], sound: vec![Default::default(); 3], ..Heard::default() };
        let id = "local:/music/a b/ਗੀਤ.mp3";
        keep_in(&dir, id, &heard);
        let again: Heard = serde_json::from_slice(&std::fs::read(file(&dir, id)).unwrap()).unwrap();
        assert_eq!(again, heard);
        assert_ne!(file(&dir, "a"), file(&dir, "b"));
        let _ = std::fs::remove_dir_all(dir);

        // what's kept of a song in short is still enough to tell which songs go together
        let short = |bpm: f32| of(&Heard { bpm: Some(bpm), sure: 0.9, ..Heard::default() }).whole();
        assert!(crate::dj::plan::locks(&short(124.0), &short(126.0)) && !crate::dj::plan::locks(&short(124.0), &short(150.0)));

        let mut taste = Taste::default();
        taste.song("a", Some("Asha"), 1.0);
        taste.song("b", None, -1.0);
        assert!(taste.of("a", Some("asha")) > 0.7 && taste.of("b", None) < -0.7);
        // another song by someone who is liked gets a little of it
        assert!((0.1..0.5).contains(&taste.of("c", Some("ASHA"))) && taste.of("c", None) == 0.0);
        let back: Taste = serde_json::from_str("{}").unwrap();
        assert_eq!(back, Taste::default());
    }
}
