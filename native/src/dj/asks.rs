// what the dj asks before a set and now and then in one, and what it makes of the answers

use super::hear::Heard;
use super::known::Taste;
use crate::gfx::Color;
use crate::look::Look;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub struct Mood {
    pub name: &'static str,
    // how the night runs, each point from calm to wild
    pub night: [f32; 5],
    // what to look for when something new is wanted and nobody said what
    pub words: &'static str,
    // how much more singing it wants than usual
    pub singing: f32,
    colours: [u32; 4],
}

pub const MOODS: [Mood; 6] = [
    Mood { name: "Party", night: [0.6, 0.78, 0.7, 0.95, 0.9], words: "party hits", singing: 0.0, colours: [0x5a1536, 0x26091a, 0xff8a63, 0xffd0b0] },
    Mood { name: "Chill", night: [0.18, 0.28, 0.24, 0.34, 0.26], words: "chill hits", singing: 0.0, colours: [0x0f4a52, 0x06212a, 0x7fe0cf, 0xd3f5ec] },
    Mood { name: "Romantic", night: [0.2, 0.32, 0.38, 0.34, 0.24], words: "romantic songs", singing: 0.5, colours: [0x5b1a4a, 0x270c24, 0xff9cc0, 0xffd9e6] },
    Mood { name: "Workout", night: [0.7, 0.92, 0.86, 1.0, 0.8], words: "workout hits", singing: -0.1, colours: [0x5e2d08, 0x271203, 0xffb23f, 0xffe3b0] },
    // it starts where they are and lifts them slowly
    Mood { name: "Feeling low", night: [0.12, 0.2, 0.32, 0.46, 0.55], words: "feel good songs", singing: 0.4, colours: [0x26346f, 0x0e1433, 0x9db4ff, 0xdbe3ff] },
    Mood { name: "Surprise me", night: [0.4, 0.75, 0.45, 0.9, 0.6], words: "new music hits", singing: 0.0, colours: [0x40207a, 0x180b33, 0xc9a2ff, 0xeadcff] },
];

impl Mood {
    pub fn look(&self) -> Look {
        let [ground, deep, figure, second] = self.colours.map(Color::hex);
        Look { deep, ground, figure, second, ink: Color::hex(0xfff3ea), on: deep }
    }
}

pub const GENRES: [&str; 10] = ["Afro house", "Punjabi", "Melodic techno", "Bollywood", "Hip-hop", "Amapiano", "Sufi", "K-pop", "Psytrance", SURPRISE];
pub const SURPRISE: &str = "Surprise me";
pub const FRESH: [&str; 3] = ["None", "A few", "Mostly"];
pub const MIXES: [(&str, &str); 3] = [("Smooth", "Nobody notices when a song changes."), ("A few bold moments", "Now and then a drop, a mashup or a surprise."), ("Wild", "Big drops and quick changes.")];
// where each of those leaves the brave slider
pub const BRAVE: [f32; 3] = [0.15, 0.5, 0.9];
pub const LENGTHS: [&str; 3] = ["Short", "Normal", "Long"];
pub const CHANGES: [&str; 9] = ["It was great", "More singing", "Less singing", "Songs ended too soon", "Songs were too long", "Too many new songs", "More energy", "Calmer", "Changes were too obvious"];

// a playlist of theirs, or an artist to look for when there's no id
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub id: String,
    pub name: String,
}

// nothing where a question was skipped
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answers {
    pub mood: Option<usize>,
    pub hear: Vec<Source>,
    pub typed: String,
    pub fresh: Option<usize>,
    pub genres: Vec<String>,
    pub mix: Option<usize>,
    pub length: Option<usize>,
}

impl Answers {
    // one from a file could say anything
    pub fn mood(&self) -> Option<&'static Mood> {
        MOODS.get(self.mood?)
    }

    pub fn heard(&self) -> Vec<&str> {
        let typed = Some(self.typed.trim()).filter(|t| !t.is_empty());
        self.hear.iter().map(|s| s.name.as_str()).chain(typed).collect()
    }

    // the new kinds of music to look for, with the words that find them
    pub fn looks_for(&self, told: &Told) -> Vec<(String, String)> {
        if self.fresh.is_none_or(|f| f == 0) {
            return Vec::new();
        }
        let mut out: Vec<(String, String)> = self.genres.iter().filter(|g| *g != SURPRISE).map(|g| (g.clone(), format!("{g} hits"))).collect();
        if self.genres.iter().any(|g| g == SURPRISE) {
            // the one that has been tried least
            let tried = |g: &str| told.genres.get(g).map_or(0, |n| n[0] + n[1]);
            if let Some(g) = GENRES.iter().filter(|g| **g != SURPRISE && !self.genres.iter().any(|p| p == **g)).min_by_key(|g| tried(g)) {
                out.push((g.to_string(), format!("{g} hits")));
            }
        }
        if out.is_empty() {
            out.push((String::new(), self.mood().map_or("new music hits", |m| m.words).into()));
        }
        out
    }

    // how many of the songs should be new ones, 0 to 1
    pub fn share(&self, told: &Told) -> f32 {
        match self.fresh {
            None | Some(0) => 0.0,
            Some(1) => (0.25 + 0.1 * told.fresh).clamp(0.1, 0.4),
            _ => (0.7 + 0.15 * told.fresh).clamp(0.5, 0.85),
        }
    }
}

// the set before this one, for asking what to change
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastSet {
    // in seconds since 1970
    pub at: i64,
    pub minutes: u32,
    pub songs: Vec<(String, Option<String>)>,
    pub answered: bool,
}

// everything they said over the nights, each wish from -1 to 1
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    pub singing: f32,
    pub longer: f32,
    pub energy: f32,
    pub fresh: f32,
    // how many sets were asked about, and how often each thing was wanted
    pub sets: u32,
    pub hear: HashMap<String, u32>,
    pub moods: HashMap<String, u32>,
    // new songs of each kind that were kept and skipped
    pub genres: HashMap<String, [u32; 2]>,
    pub last: Option<Answers>,
    pub before: Option<LastSet>,
}

// something it knows, which can be forgotten again
#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    Singing,
    Longer,
    Energy,
    Fresh,
    LongBlends,
    VoiceOver,
    Bold,
    Mood(String),
    Hear(String),
    Genre(String),
    Artist(String),
}

// a wish that's hardly there isn't worth saying
const FELT: f32 = 0.2;

impl Taste {
    // what should be different from last time
    pub fn change(&mut self, what: &str) {
        let nudge = |v: &mut f32, by: f32| *v = (*v + by).clamp(-1.0, 1.0);
        match what {
            "It was great" => {
                for (id, artist) in self.told.before.clone().unwrap_or_default().songs {
                    self.song(&id, artist.as_deref(), 0.2);
                }
            }
            "More singing" => nudge(&mut self.told.singing, 0.4),
            "Less singing" => nudge(&mut self.told.singing, -0.4),
            "Songs ended too soon" => nudge(&mut self.told.longer, 0.4),
            "Songs were too long" => nudge(&mut self.told.longer, -0.4),
            "Too many new songs" => nudge(&mut self.told.fresh, -0.5),
            "More energy" => nudge(&mut self.told.energy, 0.4),
            "Calmer" => nudge(&mut self.told.energy, -0.4),
            "Changes were too obvious" => nudge(&mut self.blends.bold, -0.4),
            _ => {}
        }
    }

    // the answers a set starts with
    pub fn answered(&mut self, a: &Answers) {
        let told = &mut self.told;
        told.sets += 1;
        for name in a.heard() {
            *told.hear.entry(name.into()).or_default() += 1;
        }
        if let Some(m) = a.mood() {
            *told.moods.entry(m.name.into()).or_default() += 1;
        }
        told.last = Some(a.clone());
    }

    pub fn tried(&mut self, genre: &str, kept: bool) {
        if !genre.is_empty() {
            self.told.genres.entry(genre.into()).or_default()[usize::from(!kept)] += 1;
        }
    }

    // each thing with the words for it, and the names in it apart since those aren't translated
    pub fn knows(&self) -> Vec<(Known, String, &'static str)> {
        let mut out: Vec<(Known, String, &'static str)> = Vec::new();
        let mut say = |k: Known, v: f32, more: &'static str, less: &'static str| {
            if v.abs() >= FELT {
                out.push((k, String::new(), if v > 0.0 { more } else { less }));
            }
        };
        let (t, b) = (&self.told, &self.blends);
        say(Known::Singing, t.singing, "You want more singing", "You want less singing");
        say(Known::Longer, t.longer, "You like songs to play longer", "You like songs to change sooner");
        say(Known::Energy, t.energy, "You want more energy", "You like it calmer");
        say(Known::Fresh, t.fresh, "You like many new songs", "You like fewer new songs");
        say(Known::LongBlends, b.long, "You like long, smooth changes", "You like quick changes");
        say(Known::VoiceOver, b.voice_over, "You like one song's voice over the next one's beat", "You don't like one song's voice over the next one's beat");
        say(Known::Bold, b.bold, "You like bold changes", "You don't want to hear the changes");
        // what's wanted on half the nights is a habit
        let habit = |n: u32| n >= 2 && n * 2 >= t.sets;
        let mut often: Vec<_> = t.hear.iter().filter(|h| habit(*h.1)).collect();
        often.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        out.extend(often.into_iter().take(4).map(|(n, _)| (Known::Hear(n.clone()), n.clone(), "is what you pick most nights")));
        if let Some((n, _)) = t.moods.iter().filter(|m| habit(*m.1)).max_by_key(|m| (m.1, m.0)) {
            out.push((Known::Mood(n.clone()), n.clone(), "is your usual mood"));
        }
        let mut kinds: Vec<_> = t.genres.iter().filter(|g| g.1[0] + g.1[1] >= 2 && g.1[0] != g.1[1]).collect();
        kinds.sort();
        out.extend(kinds.into_iter().map(|(n, [kept, gone])| (Known::Genre(n.clone()), n.clone(), if kept > gone { "was new, and you kept most of it" } else { "was new, and you skipped most of it" })));
        let mut artists: Vec<(&String, f32)> = self.artists().filter(|a| a.1.abs() > 0.35).collect();
        artists.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()).then(a.0.cmp(b.0)));
        out.extend(artists.into_iter().take(8).map(|(n, v)| (Known::Artist(n.clone()), titled(n), if v > 0.0 { "is someone you like" } else { "is someone you often skip" })));
        out
    }

    pub fn forget(&mut self, what: &Known) {
        match what {
            Known::Singing => self.told.singing = 0.0,
            Known::Longer => self.told.longer = 0.0,
            Known::Energy => self.told.energy = 0.0,
            Known::Fresh => self.told.fresh = 0.0,
            Known::LongBlends => self.blends.long = 0.0,
            Known::VoiceOver => self.blends.voice_over = 0.0,
            Known::Bold => self.blends.bold = 0.0,
            Known::Mood(n) => drop(self.told.moods.remove(n)),
            Known::Hear(n) => drop(self.told.hear.remove(n)),
            Known::Genre(n) => drop(self.told.genres.remove(n)),
            Known::Artist(n) => self.forget_artist(n),
        }
    }
}

// artists are kept in small letters
fn titled(name: &str) -> String {
    let mut start = true;
    name.chars().flat_map(|c| { let first = std::mem::replace(&mut start, !c.is_alphanumeric()); if first { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] } }).collect()
}

// what the answers mean while the set is on
#[derive(Clone, Debug, Default)]
pub struct Tonight {
    // empty when the night they drew is the one
    pub night: Vec<f32>,
    pub share: f32,
    // songs they didn't know before and the kind each is, and how many of them have played
    pub fresh: HashMap<String, String>,
    pub played: u32,
    pub singing: f32,
    pub longer: f32,
    // more or less energy, asked for in the middle of it
    pub lift: f32,
}

impl Tonight {
    pub fn of(a: &Answers, told: &Told) -> Self {
        Self {
            night: a.mood().map(|m| stretched(&m.night)).unwrap_or_default(),
            share: a.share(told),
            singing: a.mood().map_or(0.0, |m| m.singing),
            longer: a.length.map_or(0.0, |l| l as f32 - 1.0),
            ..Self::default()
        }
    }

    // how much a song is wanted for being new or not, so there are as many of each as was asked for
    pub fn wants(&self, id: &str, set: usize) -> f32 {
        if self.share <= 0.0 || self.fresh.is_empty() {
            return 0.0;
        }
        let short = self.share * (set as f32 + 1.0) - self.played as f32;
        (short.clamp(-1.0, 1.0) * 0.6) * if self.fresh.contains_key(id) { 1.0 } else { -1.0 }
    }

    // a song with as much singing in it as they'd like
    pub fn sings(&self, told: &Told, h: &Heard) -> f32 {
        let wish = (told.singing + self.singing).clamp(-1.0, 1.0);
        if wish == 0.0 || !h.voiced { 0.0 } else { wish * (h.sung(h.starts_ms, h.ends_ms) - 0.35) }
    }

    // how much longer or shorter a song stays on than it would
    pub fn stay(&self, told: &Told) -> f64 {
        2f64.powf(f64::from((self.longer * 0.6 + told.longer * 0.4).clamp(-0.9, 0.9)))
    }
}

fn stretched(night: &[f32; 5]) -> Vec<f32> {
    let n = super::plan::NIGHT.len();
    (0..n).map(|i| super::plan::night_at(night, i as f32 / (n - 1) as f32)).collect()
}

// the new songs spread between the known ones, and what's left over on the end
pub fn woven<T>(known: Vec<T>, new: Vec<T>, share: f32) -> Vec<T> {
    let mut out = Vec::with_capacity(known.len() + new.len());
    let (mut known, mut new) = (known.into_iter().peekable(), new.into_iter().peekable());
    let mut fresh = 0;
    // the first one is one they know
    while known.peek().is_some() && new.peek().is_some() {
        if (fresh + 1) as f32 <= share * (out.len() + 1) as f32 {
            out.extend(new.next());
            fresh += 1;
        } else {
            out.extend(known.next());
        }
    }
    out.extend(known);
    out.extend(new);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_a_set_and_are_remembered_and_forgotten() {
        let source = |id: &str, name: &str| Source { id: id.into(), name: name.into() };
        let a = Answers { mood: Some(1), hear: vec![source("PL1", "Techno"), source("", "Anyma")], typed: " Arijit ".into(), fresh: Some(1), genres: vec!["Punjabi".into(), SURPRISE.into()], mix: Some(0), length: Some(2) };
        assert_eq!(a.heard(), ["Techno", "Anyma", "Arijit"]);
        let mut taste = Taste::default();
        taste.tried("Afro house", true);
        let found = a.looks_for(&taste.told);
        // a surprise is a kind that wasn't asked for and wasn't tried yet
        assert!(found.len() == 2 && found[0].0 == "Punjabi" && !["Punjabi", "Afro house", SURPRISE].contains(&found[1].0.as_str()));
        let tonight = Tonight::of(&a, &taste.told);
        assert!(tonight.night.len() == super::super::plan::NIGHT.len() && tonight.night.iter().all(|v| *v < 0.4));
        assert!(tonight.stay(&taste.told) > 1.4 && Tonight::default().stay(&taste.told) == 1.0);
        // nothing new when nobody wanted it, and what the mood wants when they didn't say
        assert!(Answers::default().looks_for(&taste.told).is_empty() && Answers { fresh: Some(0), genres: vec!["Sufi".into()], ..a.clone() }.looks_for(&taste.told).is_empty());
        assert_eq!(Answers { genres: Vec::new(), ..a.clone() }.looks_for(&taste.told), [(String::new(), "chill hits".to_string())]);

        taste.answered(&a);
        taste.answered(&a);
        taste.tried("Afro house", true);
        taste.song("x", Some("The Weeknd"), 1.9);
        ["More singing", "Songs ended too soon", "Too many new songs"].iter().for_each(|c| taste.change(c));
        let knows = taste.knows();
        let has = |k: Known| knows.iter().any(|x| x.0 == k);
        assert!(has(Known::Singing) && has(Known::Longer) && has(Known::Fresh) && has(Known::Hear("Techno".into())) && has(Known::Mood("Chill".into())) && has(Known::Genre("Afro house".into())));
        assert!(knows.iter().any(|x| x.1 == "The Weeknd"));
        assert!(a.share(&taste.told) < a.share(&Told::default()));
        knows.iter().for_each(|k| taste.forget(&k.0));
        assert!(taste.knows().is_empty(), "{:?}", taste.knows());
        // and it's still there after a night, and one from before any of this still opens
        let back: Taste = serde_json::from_str(&serde_json::to_string(&taste).unwrap()).unwrap();
        assert!(back == taste && back.told.last == Some(a));
    }

    #[test]
    fn new_songs_come_as_often_as_they_were_asked_for() {
        let out = woven((0..12).collect(), (100..120).collect(), 0.25);
        assert!(out[0] < 100 && out[..12].iter().filter(|n| **n >= 100).count() == 3 && out.len() == 32);
        assert_eq!(woven(vec![1, 2], vec![], 0.7), [1, 2]);
        assert_eq!(woven(vec![], vec![3, 4], 0.25), [3, 4]);
        let mut t = Tonight { share: 0.25, fresh: [("new".to_string(), "Sufi".to_string())].into(), ..Tonight::default() };
        assert!(t.wants("new", 6) > 0.5 && t.wants("old", 6) < 0.0);
        t.played = 3;
        assert!(t.wants("new", 4) < 0.0 && t.wants("old", 4) > 0.0);
        assert_eq!(Tonight::default().wants("old", 4), 0.0);
    }
}
