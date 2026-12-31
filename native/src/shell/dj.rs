// hummoth dj: songs from the queue, the library or youtube music loaded a few ahead, heard, put in the best order and mixed into one set, with a slider and four buttons to steer it

use super::playback::REPEAT_OFF;
use super::asks::Small;
use super::settings_prefs::{high_quality_stream, pref_bool, pref_f32, pref_value, set_pref};
use super::{Shell, Tab};
use crate::audio::stream::StreamBuffer;
use crate::audio::room::Room;
use crate::backend::Playable;
use crate::dj::extras::{self, Extra};
use crate::dj::hear::Heard;
use crate::dj::asks::{LastSet, Tonight};
use crate::dj::known::{self, Taste};
use crate::dj::moves::Move;
use crate::dj::plan::{self, Mix, Urge, Wish};
use mochy_core::youtube::models::SongItem;
use serde_json::json;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

// songs loaded and heard ahead of the playing one, so there's a choice of what follows
const AHEAD: usize = 8;
// the queue keeps this many to come, filled with similar songs
pub(super) const QUEUE_AHEAD: usize = 10;
const LOADING: usize = 3;
// the speaker is half a second behind the decoder, and the plan takes a moment
const SOONEST: f64 = 1300.0;
// a plan has to be made this long before the hand-over, for a long blend and a tempo eased toward it unheard, and this long at the very latest
const LAST_CALL: f64 = 55_000.0;
const VERY_LAST_CALL: f64 = 35_000.0;

// songs already played that are kept whole, so the music goes on when the internet doesn't
const CRATE: usize = 5;
// longer than this it's a whole set by another dj, in seconds
pub(super) const LONGEST_SONG: i64 = 15 * 60;
// tries before a song that won't load is given up on, as long as others do
const TRIES: u32 = 3;
// how long after a hand-over it can still be called fire, in seconds of set
pub(super) const FIRE: f32 = 75.0;

pub(super) struct Next {
    pub(super) id: String,
    pub(super) mix: Mix,
}

// a song the dj could go on with, how well it would fit and why, with the ways to bring it in
#[derive(Clone, Debug)]
pub(super) struct Offer {
    pub id: String,
    pub score: u32,
    pub why: [&'static str; 2],
    mixes: Vec<Mix>,
}

// what the slider turns on, and from where
const BOLD: [(&str, f32); 3] = [("mashups", 0.45), ("builds", 0.25), ("surprises", 0.25)];

type Choice = Vec<Offer>;

#[derive(Default)]
pub(crate) struct Dj {
    on: bool,
    pub(super) find: String,
    pub(super) finding: bool,
    // seconds of set played so far
    pub(super) played: f32,
    // the song the numbers below belong to, and where in it the set came in, in milliseconds
    song: Option<String>,
    landed: f64,
    // more time asked for with "keep this"
    keep: f64,
    // no mix may begin before this, while a build up runs
    hold: f64,
    pub(super) next: Option<Next>,
    urge: Option<Urge>,
    planning: Option<Receiver<Choice>>,
    // the best songs to go on with from this one, best first, and which three of them are showing
    pub(super) offers: Vec<Offer>,
    pub(super) page: usize,
    // one of them was picked by hand
    pub(super) picked: Option<String>,
    // when in the set something nobody saw coming, a mashup and a build up last were, in seconds, and the song that had its build up
    surprised: f32,
    mashed: f32,
    // the song a mashup was made over and where in it, which goes when the plan changes before it's reached
    mash: Option<(String, f64)>,
    wound: f32,
    built: Option<String>,
    // the song whose hand-over was thought over again, since its singer would have been cut off
    redone: Option<String>,
    // the song the queue was last looked through for
    gathered: Option<String>,
    // the parts of songs somebody kept because they love them
    loved: Vec<(String, f64, f64)>,
    // songs loaded ahead, and what was heard in each, none for one that can't be read
    pub(super) shelf: HashMap<String, Playable>,
    heard: HashMap<String, Option<Arc<Heard>>>,
    asked: Vec<String>,
    // songs whose words were asked for tonight
    words: Vec<String>,
    listening: Vec<(String, Receiver<Option<Heard>>)>,
    moves: Vec<Move>,
    pub(super) set: Vec<SongItem>,
    // songs that wouldn't load, how often and when last, and when one last did
    trouble: HashMap<String, (u32, Instant)>,
    loaded: Option<Instant>,
    spare: Vec<(SongItem, Playable)>,
    // songs asked for, with how many have played since
    pub(super) wants: Vec<(String, u32)>,
    pub(super) ask: String,
    pub(super) asking: bool,
    taste: Taste,
    // the hand-over just heard and when, until it's been called fire
    pub(super) last_mix: Option<(Mix, f32)>,
    // when friends last tapped fire, in seconds of the set
    pub cheered: Option<f32>,
    room: Room,
    // the songs a line was borrowed from tonight
    borrowed: Vec<String>,
    // what the answers before the set mean for it
    pub(super) tonight: Tonight,
    // the small question that's up with when it came and the thanks for its answer, when the next may come, and whose turn it is
    pub(super) small: Option<(Small, f32, Option<&'static str>)>,
    pub(super) small_next: f32,
    pub(super) small_turn: u32,
    // the song that was on was sent away before it got going
    sent: bool,
    // when the song that's on came on, in seconds of the set
    came: f32,
}

impl Dj {
    pub fn put_away(&mut self) {
        self.on = false;
    }

    pub fn on(&self) -> bool {
        self.on
    }

    pub fn learn(&mut self, what: impl FnOnce(&mut Taste)) {
        what(&mut self.taste);
        self.taste.save();
    }

    // well into a song and well before the next one, and not in the first minutes
    pub(super) fn may_ask_something(&self, locked: bool) -> bool {
        self.on && self.set.len() > 1 && self.played > self.small_next.max(240.0) && self.came + 40.0 < self.played && !locked
    }

    // a song asked for early came in, false when it wasn't the dj who asked
    pub fn take(&mut self, id: &str, result: &Result<Playable, String>) -> bool {
        let Some(at) = self.asked.iter().position(|a| a == id) else { return false };
        self.asked.remove(at);
        match result {
            Ok(song) => {
                self.loaded = Some(Instant::now());
                self.trouble.remove(id);
                self.listen(id, song.buffer.clone());
                self.shelf.insert(id.into(), song.clone());
            }
            Err(_) => self.stumble(id),
        }
        true
    }

    fn listen(&mut self, id: &str, buffer: Arc<StreamBuffer>) {
        if self.heard.get(id).is_some_and(|h| h.as_ref().is_none_or(|h| h.voiced)) || self.listening.iter().any(|(l, _)| l == id) {
            return;
        }
        let (tell, news) = channel();
        let name = id.to_string();
        std::thread::spawn(move || {
            // a song from another night is known already, and a new one is heard quickly first and then closely
            let heard = known::heard_anywhere(&name, false).or_else(|| crate::audio::listen(buffer.clone()));
            let close = heard.clone().filter(|h| !h.voiced);
            let _ = tell.send(heard);
            if let Some(heard) = close.and_then(|h| crate::audio::listen_voice(buffer, &h)) {
                known::keep(&name, &heard);
                let _ = tell.send(Some(heard));
            }
        });
        self.listening.push((id.into(), news));
    }

    // a song that didn't come is asked for again a little later, and only given up on when others do come
    fn stumble(&mut self, id: &str) {
        let tries = self.trouble.get(id).map_or(1, |t| t.0 + 1);
        self.trouble.insert(id.into(), (tries, Instant::now()));
        if tries >= TRIES && self.loaded.is_some_and(|l| l.elapsed() < Duration::from_secs(90)) {
            self.heard.insert(id.into(), None);
        }
    }

    // how much of a build up has run, none when there isn't one
    pub(super) fn building(&self, position: f64) -> Option<f32> {
        let beat = self.song.as_ref().and_then(|s| self.of(s))?.grid(position)?.period;
        let left = (self.hold - position) / (beat * 24.0);
        (left > 0.0).then_some((1.0 - left as f32).clamp(0.0, 1.0))
    }

    fn may_ask(&self, id: &str) -> bool {
        self.trouble.get(id).is_none_or(|(tries, at)| at.elapsed() > Duration::from_secs(4 * u64::from((*tries).min(5))))
    }

    // whole songs in hand that can be mixed in with no internet at all
    pub(super) fn in_hand(&self) -> usize {
        self.shelf.keys().filter(|id| self.of(id).is_some()).count()
    }

    fn collect(&mut self) {
        let (heard, loved, mut fell) = (&mut self.heard, &self.loved, Vec::new());
        self.listening.retain(|(id, news)| loop {
            match news.try_recv() {
                Ok(Some(found)) => drop(heard.insert(id.clone(), Some(Arc::new(found.loving(&loved, id))))),
                Ok(None) => fell.push(id.clone()),
                Err(TryRecvError::Disconnected) => break false,
                Err(TryRecvError::Empty) => break true,
            }
        });
        for id in fell {
            if self.shelf.get(&id).is_some_and(|s| s.buffer.failed()) {
                // the connection dropped halfway, which says nothing about the song
                self.shelf.remove(&id);
                self.stumble(&id);
            } else {
                self.heard.insert(id, None);
            }
        }
    }

    pub(super) fn of(&self, id: &str) -> Option<&Arc<Heard>> {
        self.heard.get(id)?.as_ref()
    }

    fn let_go(&mut self, keep: &[String]) {
        self.shelf.retain(|id, song| {
            let kept = keep.contains(id);
            if !kept {
                song.buffer.abandon();
            }
            kept
        });
        self.asked.retain(|id| keep.contains(id));
        self.listening.retain(|(id, _)| keep.contains(id));
    }
}

impl Shell {
    pub(super) fn show_dj(&mut self) {
        self.tab = Tab::Dj;
        self.full_open = false;
        self.close_route();
        self.close_artist();
        self.sheet.close();
    }

    // an answer given on its own page or in the middle of a set, and what was planned was planned for another mood
    pub(super) fn dj_set(&mut self, name: &str, value: serde_json::Value) {
        save(self, name, value);
        if name == "night" {
            self.dj.tonight.night.clear();
        }
        if name != "room" {
            self.dj_replan();
        }
    }

    pub(super) fn dj_replan(&mut self) {
        if self.dj.on && self.dj.urge.is_none() && !self.dj_locked() {
            self.dj_rethink();
        }
    }

    // how wild it should be right now
    fn dj_energy(&self) -> f32 {
        (plan::arc(self.dj_through(), self.dj_push(), &self.dj_night()) + self.dj.tonight.lift + 0.12 * self.dj.taste.told.energy).clamp(0.05, 1.0)
    }

    pub(super) fn dj_parts(&self) -> bool {
        pref_bool(&self.settings, &["dj", "bestParts"], true)
    }

    // how much it may let itself be heard, from nobody noticing a thing to anything goes
    pub(super) fn dj_brave(&self) -> f32 {
        let before = if pref_bool(&self.settings, &["dj", "tricks"], false) { 0.7 } else { 0.4 };
        pref_f32(&self.settings, &["dj", "brave"], before).clamp(0.0, 1.0)
    }

    // sets the slider and what goes with it, each of which can then be turned on or off by itself
    pub(super) fn dj_be_brave(&mut self, to: f32) {
        for (name, from) in BOLD {
            save(self, name, json!(to >= from));
        }
        self.dj_set("brave", json!(to));
    }

    pub(super) fn dj_may(&self, name: &str) -> bool {
        let from = BOLD.iter().find(|b| b.0 == name).map_or(1.0, |b| b.1);
        pref_bool(&self.settings, &["dj", name], self.dj_brave() >= from)
    }

    // moves meant to be heard
    pub(super) fn dj_tricks(&self) -> bool {
        self.dj_brave() >= 0.6 || self.dj_surprise_due()
    }

    // now and then something nobody saw coming, and not before people have settled in
    fn dj_surprise_due(&self) -> bool {
        let every = if self.dj_brave() > 0.84 { 600.0 } else { 1200.0 };
        self.dj_may("surprises") && self.dj.played - self.dj.surprised > every
    }

    pub(super) fn dj_wild(&self) -> f32 {
        pref_f32(&self.settings, &["dj", "energy"], 0.6).clamp(0.0, 1.0)
    }

    // the slider, pushed up by a room that's shouting back
    fn dj_push(&self) -> f32 {
        (self.dj_wild() + 0.3 * self.dj.room.lively()).min(1.0)
    }

    pub(super) fn dj_extras(&self) -> bool {
        pref_bool(&self.settings, &["dj", "extras"], true)
    }

    pub(super) fn dj_feels(&self) -> bool {
        pref_bool(&self.settings, &["dj", "room"], false)
    }

    pub(super) fn dj_minutes(&self) -> u32 {
        pref_f32(&self.settings, &["dj", "minutes"], 60.0) as u32
    }

    // the night as it was drawn, empty when nobody did
    pub(super) fn dj_night(&self) -> Vec<f32> {
        if !self.dj.tonight.night.is_empty() {
            return self.dj.tonight.night.clone();
        }
        pref_value::<Vec<f32>>(&self.settings, &["dj", "night"]).into_iter().map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 }).collect()
    }

    // how far through the night it is, and one without an end comes in waves of three quarters of an hour
    pub(super) fn dj_through(&self) -> f32 {
        let minutes = self.dj_minutes();
        if minutes == 0 { (self.dj.played / 2700.0).fract() } else { (self.dj.played / (minutes as f32 * 60.0)).min(1.0) }
    }

    // a song someone asked for, played when it fits and within three songs
    pub(super) fn dj_ask(&mut self) {
        if self.dj.asking || self.dj.ask.trim().is_empty() {
            return;
        }
        self.dj.asking = true;
        self.backend.dj_find(self.dj.ask.trim());
    }

    pub(super) fn dj_wants(&mut self, song: SongItem) {
        self.dj.ask.clear();
        let said = crate::i18n::tr("is coming up when it fits".into());
        self.toast(format!("{} {said}", song.title));
        if self.dj.wants.iter().any(|(id, _)| *id == song.id) || self.current.as_ref().is_some_and(|c| c.id == song.id) {
            return;
        }
        self.dj.heard.remove(&song.id);
        self.dj.trouble.remove(&song.id);
        self.dj.wants.push((song.id.clone(), 0));
        // behind the one that's already on its way in
        let at = self.index + if self.dj.next.is_some() || self.player.mixing() { 2 } else { 1 };
        if let Some(from) = self.queue.iter().skip(self.index + 1).position(|s| s.id == song.id).map(|p| p + self.index + 1) {
            return self.move_in_queue(from, at.min(self.queue.len() - 1));
        }
        self.queue.insert(at.min(self.queue.len()), song);
    }

    // a song that has to be the very next one, mixed in as well as it can be
    pub(super) fn dj_next(&mut self, song: SongItem) {
        if self.current.as_ref().is_some_and(|c| c.id == song.id) {
            return;
        }
        let first = self.dj.wants.iter().map(|w| w.1 + 1).max().unwrap_or(0).max(2);
        self.dj.wants.retain(|(id, _)| *id != song.id);
        self.dj.wants.push((song.id.clone(), first));
        self.dj.heard.retain(|id, heard| *id != song.id || heard.is_some());
        self.dj.trouble.remove(&song.id);
        // behind one that's already coming in
        let at = self.index + if self.dj_locked() { 2 } else { 1 };
        if let Some(from) = self.queue.iter().skip(self.index + 1).position(|s| s.id == song.id).map(|p| p + self.index + 1) {
            self.move_in_queue(from, at.min(self.queue.len() - 1));
        } else {
            self.queue.insert(at.min(self.queue.len()), song);
        }
        if !self.dj_locked() {
            self.dj_rethink();
        }
    }

    // what the song that's leaving says about new music, and the set so far for asking about it another day
    fn dj_remember(&mut self, next: &str) {
        let sent = std::mem::take(&mut self.dj.sent);
        (self.dj.small, self.dj.came) = (None, self.dj.played);
        if let Some(kind) = self.dj.song.as_ref().and_then(|s| self.dj.tonight.fresh.get(s)).cloned() {
            self.dj.taste.tried(&kind, !sent);
        }
        self.dj.tonight.played += u32::from(self.dj.tonight.fresh.contains_key(next));
        // a couple of songs aren't a set
        if self.dj.set.len() > 2 {
            let songs = self.dj.set.iter().map(|s| (s.id.clone(), s.artists.first().map(|a| a.name.clone()))).collect();
            self.dj.taste.told.before = Some(LastSet { at: chrono::Local::now().timestamp(), minutes: (self.dj.played / 60.0).round() as u32, songs, answered: false });
            self.dj.taste.save();
        }
    }

    // the written words say where one line runs into the next, which can't always be heard
    fn dj_ask_words(&mut self) {
        let from = self.index.min(self.queue.len());
        let next = self.queue[from..].iter().take(AHEAD + 1).find(|s| !self.dj.words.contains(&s.id) && self.dj.of(&s.id).is_some_and(|h| !h.worded && h.lines.len() > 5)).cloned();
        if let Some(song) = next {
            self.dj.words.push(song.id.clone());
            self.backend.dj_words(song);
        }
    }

    pub(super) fn dj_read(&mut self, id: &str, starts: &[f64]) {
        // nothing written down tonight may be written down another day
        let Some(heard) = self.dj.of(id).filter(|_| !starts.is_empty()).cloned() else { return };
        let mut heard = Heard { worded: true, ..(*heard).clone() };
        if let Some(lines) = crate::dj::lines::with_words(&heard.lines, starts) {
            crate::diag::log(&format!("the words fit what was heard, {} lines are {} now", heard.lines.len(), lines.len()));
            heard.lines = lines;
        }
        let name = id.to_string();
        let lines = heard.lines.clone();
        // what's loved tonight is laid over it again each time, so it isn't kept with it
        std::thread::spawn(move || {
            if let Some(h) = known::heard(&name) {
                known::keep(&name, &Heard { worded: true, lines, ..h });
            }
        });
        self.dj.heard.insert(id.into(), Some(Arc::new(heard)));
    }

    // that it's on, and what comes next once that's known
    pub(super) fn dj_says(&self) -> String {
        let next = self.dj.next.as_ref().and_then(|n| self.queue.iter().find(|s| s.id == n.id));
        match next {
            Some(song) => format!("{} {}", crate::i18n::tr_str("DJ on. Next:"), song.title),
            None => crate::i18n::tr_str("DJ on. Choosing the next song").to_string(),
        }
    }

    pub(super) fn dj_unwant(&mut self, id: &str) {
        self.dj.wants.retain(|(w, _)| w != id);
        if self.dj.next.as_ref().is_some_and(|n| n.id == id) && !self.dj_locked() {
            self.dj_rethink();
        }
    }

    // the dj takes over the songs that are already lined up
    pub(super) fn dj_this_queue(&mut self) {
        self.show_dj();
        if !self.dj.on {
            self.start_dj();
        }
    }

    // songs that are on this device already, right after this one, for when the internet can't keep up
    pub(super) fn play_from_here(&mut self) {
        let there: Vec<SongItem> = self.backend.downloads.rows().iter().filter_map(crate::downloads::offline_song).filter(|s| self.current.as_ref().is_none_or(|c| c.id != s.id)).collect();
        if there.is_empty() {
            return self.toast("There are no downloads yet. Get a playlist ready while you're on Wi-Fi.".into());
        }
        let at = (self.index + 1).min(self.queue.len());
        self.queue.splice(at..at, there);
        if self.dj.on && !self.dj_locked() {
            self.dj_rethink();
        }
    }

    // the last hand-over was loved, and so are more like it
    pub(super) fn dj_fire(&mut self) {
        let Some((mix, _)) = self.dj.last_mix.take() else { return };
        self.dj.taste.blend(&mix, 1.0);
        self.dj_feel(0.5);
        self.toast("More like that coming.".into());
    }

    // opens the page for friends, or shuts it so nothing answers any more
    pub(crate) fn dj_let_friends(&mut self, on: bool) {
        self.crowd = None;
        if on {
            self.crowd = mochy_core::link::local_address().and_then(|home| super::crowd::Crowd::open(&home));
            if self.crowd.is_none() {
                self.toast("Connect to Wi-Fi first, so your friends can reach it.".into());
            }
        }
    }

    // what friends tapped counts like the button here, and between hand-overs it's the song they mean
    fn dj_hear_friends(&mut self) {
        if self.crowd.as_mut().is_none_or(|c| c.fresh() == 0) {
            return;
        }
        self.dj.cheered = Some(self.dj.played);
        if self.dj.last_mix.as_ref().is_some_and(|(_, at)| !self.player.mixing() && self.dj.played - at < FIRE) {
            return self.dj_fire();
        }
        self.dj_feel(0.12);
    }

    fn dj_feel(&mut self, how: f32) {
        if let Some(song) = &self.current {
            self.dj.taste.song(&song.id, song.artists.first().map(|a| a.name.as_str()), how);
            self.dj.taste.save();
        }
    }

    pub(super) fn dj_keeps_order(&self) -> bool {
        pref_bool(&self.settings, &["dj", "keepOrder"], false)
    }

    // the dj takes over from whatever's playing, false with a word about why when it can't
    pub(super) fn start_dj(&mut self) -> bool {
        let trouble = if self.together.in_room() {
            Some("The DJ can't play in a room. Leave the room first.")
        } else if self.steer.is_some() {
            Some("The DJ only plays on this device.")
        } else if self.current.is_none() {
            Some("Pick some songs for the DJ first.")
        } else {
            None
        };
        if let Some(trouble) = trouble {
            self.toast(trouble.into());
            return false;
        }
        if self.repeat != REPEAT_OFF {
            self.set_repeat(REPEAT_OFF);
        }
        let heard = std::mem::take(&mut self.dj.heard);
        let loved = self.bits.iter().map(|b| (b.song.id.clone(), b.from * 1000.0, b.to * 1000.0)).collect();
        // a set needs a few minutes before anything bold
        self.dj = Dj { on: true, heard, loved, taste: Taste::read(), mashed: -200.0, wound: -400.0, ..Dj::default() };
        // a song that was waiting to follow on the usual way is chosen again by the dj
        self.player.unqueue();
        self.play.queued_id = None;
        self.play.want_next = None;
        self.queued_stream_meta = None;
        if !self.player.paused() {
            return true;
        }
        self.resume_or_retry();
        true
    }

    pub(super) fn dj_with(&mut self, songs: Vec<SongItem>) {
        if songs.is_empty() {
            return self.toast("There are no songs to mix here.".into());
        }
        self.stop_dj();
        self.show_dj();
        self.play_list(songs, 0);
        self.start_dj();
    }

    pub(super) fn stop_dj(&mut self) {
        if !self.dj.on {
            return;
        }
        self.dj.on = false;
        self.dj.tonight = Tonight::default();
        self.asks.forget_read();
        // a song already coming in belongs to the player now
        if let Some(next) = self.dj.next.take().filter(|_| self.player.mixing()) {
            self.dj.shelf.remove(&next.id);
        }
        self.dj.let_go(&[]);
        self.dj.spare.clear();
        self.dj.room.stop();
        self.dj.planning = None;
        if !self.player.mixing() {
            self.player.unqueue();
            self.play.queued_id = None;
            self.queued_stream_meta = None;
        }
    }

    pub(super) fn dj_found(&mut self, result: Result<Vec<SongItem>, String>) {
        if std::mem::take(&mut self.dj.asking) {
            return match result {
                Ok(songs) => match songs.into_iter().next().filter(|_| self.dj.on) {
                    Some(song) => self.dj_wants(song),
                    None => self.toast("No songs found for that. Try other words.".into()),
                },
                Err(message) => self.toast(message),
            };
        }
        self.dj.finding = false;
        match result {
            Ok(songs) if !songs.is_empty() => {
                self.dj.find.clear();
                self.dj_with(songs);
            }
            Ok(_) => self.toast("No songs found for that. Try other words.".into()),
            Err(message) => self.toast(message),
        }
    }

    // the set has had its time, so the song that's on plays to its end and that's the end
    pub(super) fn dj_done(&self) -> bool {
        let minutes = self.dj_minutes();
        self.dj.on && minutes > 0 && self.dj.played >= minutes as f32 * 60.0
    }

    // the next button and skip keys while the dj plays, false when nothing's ready to mix yet
    pub(super) fn dj_urge(&mut self, urge: Urge) -> bool {
        if !self.dj.on || self.dj.shelf.keys().all(|id| self.dj.of(id).is_none()) || self.current.as_ref().is_none_or(|s| self.dj.of(&s.id).is_none()) {
            return false;
        }
        // one that's about to happen or happening anyway is let be
        if self.dj_locked() {
            return true;
        }
        if urge == Urge::Next {
            // sent away soon after it came says more than later on
            let on = self.player.position() * 1000.0 - self.dj.landed;
            self.dj.sent = on < 45_000.0;
            self.dj_feel(if on < 45_000.0 { -0.7 } else { -0.1 });
            if let Some((mix, _)) = self.dj.last_mix.take().filter(|_| on < 25_000.0) {
                self.dj.taste.blend(&mix, -0.5);
            }
        }
        self.dj_rethink();
        self.dj.urge = Some(urge);
        true
    }

    pub(super) fn dj_locked(&self) -> bool {
        self.player.mixing() || self.dj.next.as_ref().is_some_and(|n| self.player.position() * 1000.0 > n.mix.out_start - SOONEST)
    }

    // forgets the planned hand-over so another is made
    fn dj_rethink(&mut self) {
        if self.player.mixing() {
            return;
        }
        self.dj.urge = None;
        self.dj.next = None;
        self.dj.planning = None;
        if self.play.queued_id.take().is_some() {
            self.player.unqueue();
            self.queued_stream_meta = None;
        }
    }

    pub(super) fn dj_keep(&mut self) {
        if self.dj_locked() {
            return self.toast("The next song is already coming in.".into());
        }
        self.dj.keep += 45_000.0;
        self.dj_feel(0.6);
        self.dj_rethink();
        self.toast("Staying with this one a little longer.".into());
    }

    pub(super) fn dj_build_up(&mut self) {
        let position = self.player.position() * 1000.0;
        let Some((at, beat, bar)) = self.current.as_ref().and_then(|s| self.dj.of(&s.id)).filter(|h| h.steady()).and_then(|h| {
            let bar = h.bar_starts().into_iter().find(|b| *b > position + SOONEST)?;
            let grid = h.grid(bar)?;
            Some((grid.snap(bar), grid.period, h.meter() as f32))
        }) else {
            return self.toast("This song has no steady beat to build on.".into());
        };
        if self.dj_locked() || self.dj.hold > position {
            return;
        }
        self.dj_rethink();
        self.dj.hold = at + beat * 24.0;
        let softly = self.current.as_ref().and_then(|s| self.dj.of(&s.id)).is_some_and(|h| h.sung(at, at + beat * f64::from(bar) * 4.0) > 0.1);
        self.player.build_up(at, beat, bar, softly);
    }

    // everything the dj does between two looks: loads and hears songs, picks the next one and hands it over with its mix
    pub(super) fn tick_dj(&mut self, elapsed: f32) {
        if self.together.in_room() || self.steer.is_some() || self.repeat != REPEAT_OFF {
            self.stop_dj();
            return self.toast("The DJ stopped.".into());
        }
        let Some(current) = self.current.clone() else { return self.stop_dj() };
        if self.playing() {
            self.dj.played += elapsed.clamp(0.0, 1.0);
        }
        if self.dj.room.failed() {
            save(self, "room", json!(false));
            self.toast("There's no microphone, or this app isn't allowed to use it. Check your privacy settings.".into());
        }
        match (self.dj_feels(), self.dj.room.is_on()) {
            (true, false) if self.playing() => self.player.hear_the_room(&mut self.dj.room),
            (false, true) => self.dj.room.stop(),
            _ => {}
        }
        self.dj_hear_friends();
        self.dj.collect();
        self.dj_ask_words();
        if self.dj.song.as_ref() != Some(&current.id) {
            // a new song is on, by the plan or by hand
            let planned = self.dj.next.take().filter(|n| n.id == current.id);
            self.dj.landed = planned.as_ref().map_or(self.player.position() * 1000.0, |n| n.mix.in_cue);
            self.dj.last_mix = None;
            if let Some(n) = planned {
                self.dj.moves.push(n.mix.mv);
                self.dj.last_mix = Some((n.mix, self.dj.played));
            }
            self.dj_remember(&current.id);
            self.dj.wants.retain(|(id, _)| *id != current.id);
            self.dj.wants.iter_mut().for_each(|w| w.1 += 1);
            self.dj.song = Some(current.id.clone());
            (self.dj.keep, self.dj.hold, self.dj.urge, self.dj.planning) = (0.0, 0.0, None, None);
            (self.dj.offers, self.dj.page, self.dj.picked) = (Vec::new(), 0, None);
            let whole = self.dj.shelf.remove(&current.id).or_else(|| self.player.source().map(|buffer| Playable { buffer, duration: None, loudness_db: None, meta: Default::default() }));
            self.dj.spare.retain(|(s, p)| s.id != current.id && !p.buffer.dropped());
            self.dj.spare.extend(whole.map(|w| (current.clone(), w)));
            if self.dj.spare.len() > CRATE + 1 {
                self.dj.spare.remove(0);
            }
            self.dj.set.push(current.clone());
        }
        if !self.player.has_song() || self.play.want_now.is_some() {
            return;
        }
        if let Some(source) = self.player.source() {
            self.dj.listen(&current.id, source);
        }

        // songs that turned out not to play are taken out of the way
        let mut at = self.index + 1;
        while at < self.queue.len() && at <= self.index + AHEAD {
            let id = &self.queue[at].id;
            // an hour of somebody else's mixing isn't a song, unless it was asked for
            let long = self.queue[at].duration.is_some_and(|d| d > LONGEST_SONG) && !self.dj.wants.iter().any(|(w, _)| w == id);
            if long || self.dj.heard.get(id).is_some_and(Option::is_none) && !self.dj.shelf.contains_key(id) {
                self.queue.remove(at);
            } else {
                at += 1;
            }
        }
        self.dj_gather(&current);
        let ahead: Vec<SongItem> = self.queue.iter().skip(self.index + 1).take(AHEAD).cloned().collect();
        let ids: Vec<String> = ahead.iter().chain([&current]).map(|s| s.id.clone()).collect();
        self.dj.let_go(&ids);
        // one the player threw away when another song was picked is loaded again
        self.dj.shelf.retain(|_, song| !song.buffer.dropped());
        for song in &ahead {
            if self.dj.asked.len() < LOADING && !self.dj.shelf.contains_key(&song.id) && !self.dj.asked.contains(&song.id) && self.dj.may_ask(&song.id) {
                self.dj.asked.push(song.id.clone());
                self.backend.stream(song, high_quality_stream(&self.settings), false);
            }
        }

        let position = self.player.position() * 1000.0;
        // the queue was changed by hand, or the song moved past the plan
        if let Some(next) = &self.dj.next {
            let moved = self.queue.get(self.index + 1).is_none_or(|s| s.id != next.id);
            let missed = position > next.mix.out_start + 3000.0;
            if (moved || missed) && !self.player.mixing() && (missed || !self.dj_locked()) {
                let urge = self.dj.urge;
                self.dj_rethink();
                self.dj.urge = urge;
            } else if next.mix.out_start > position + 32_000.0 && self.dj.redone.as_ref() != Some(&current.id) {
                self.dj_hear_closely(&current.id);
            }
            return;
        }
        if self.player.mixing() || self.dj_done() || self.sleep_timer.is_end_of_song() {
            return;
        }
        if let Some(planning) = &self.dj.planning {
            match planning.try_recv() {
                Ok(offers) => {
                    self.dj.planning = None;
                    let first = offers.first().map(|o| (o.id.clone(), o.mixes[0].clone()));
                    if self.dj.urge.is_none() {
                        (self.dj.offers, self.dj.page) = (offers, 0);
                    }
                    if let Some((id, mix)) = first {
                        self.dj_take_choice(id, mix, position);
                    }
                }
                Err(TryRecvError::Disconnected) => self.dj.planning = None,
                Err(TryRecvError::Empty) => {}
            }
            return;
        }
        self.dj_reach_back(&current, position);
        self.dj_think(&current, &ahead, position);
    }

    // the two songs were taken apart and there turned out to be no breath to change singers on, so it's planned again knowing exactly where the lines are
    fn dj_hear_closely(&mut self, current: &str) {
        let (Some((true, lines)), Some(next)) = (self.player.mix_lines(), self.dj.next.as_ref().map(|n| n.id.clone())) else { return };
        self.dj.redone = Some(current.into());
        for (id, (from, to, exact)) in [current, &next].into_iter().zip(lines) {
            if let Some(Some(heard)) = self.dj.heard.get_mut(id) {
                let mut better = (**heard).clone();
                // the edges of what was looked at may be halfway through a line
                let (from, to) = (from + 1500.0, to - 1500.0);
                better.lines.retain(|l| l.to <= from || l.from >= to);
                better.lines.extend(exact.into_iter().filter(|l| l.from >= from && l.to <= to));
                better.lines.sort_by(|a, b| a.from.total_cmp(&b.from));
                *heard = Arc::new(better);
            }
        }
        crate::diag::log("the dj looks for a better place, a line would have been cut");
        self.dj_rethink();
    }

    // with nothing new in hand and this song nearly over, one that already played is brought back, since it's still here whole
    fn dj_reach_back(&mut self, current: &SongItem, position: f64) {
        let Some(out) = self.dj.of(&current.id).cloned() else { return };
        if self.dj.in_hand() > 0 || self.dj_wish(&out, position).swap.0 - position > 30_000.0 {
            return;
        }
        let lately: Vec<&String> = self.dj.set.iter().rev().take(2).map(|s| &s.id).collect();
        let good = |s: &SongItem| self.dj.of(&s.id).map(|h| f32::from(u8::from(plan::locks(&out, h))) + self.dj.taste.of(&s.id, None));
        let options = |fresh: bool| {
            let mut found: Vec<(f32, usize)> = self.dj.spare.iter().enumerate().filter(|(_, (s, p))| s.id != current.id && (!fresh || !lately.contains(&&s.id)) && !p.buffer.failed()).filter_map(|(i, (s, _))| Some((good(s)?, i))).collect();
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            found.first().map(|f| f.1)
        };
        let Some((song, whole)) = options(true).or_else(|| options(false)).map(|i| self.dj.spare[i].clone()) else { return };
        if self.backend.downloads.rows().iter().any(|d| matches!(d.status, crate::downloads::Status::Ready { .. })) {
            self.toast_with("Slow internet, so here's one from earlier.".into(), "Use downloads", super::toast::ToastAct::UseDownloads);
        } else {
            self.toast("Slow internet, so here's one from earlier.".into());
        }
        self.dj.shelf.insert(song.id.clone(), whole);
        self.queue.insert(self.index + 1, song);
    }

    // brings the songs that would go best with this one forward from anywhere in the queue, going by the ones it has ever listened to
    fn dj_gather(&mut self, current: &SongItem) {
        // the rest of the eight stay as they were lined up, so songs it doesn't know yet get their turn too
        const BROUGHT: usize = 5;
        if self.dj.gathered.as_ref() == Some(&current.id) || self.dj_keeps_order() || self.queue.len() < self.index + 2 + AHEAD {
            return;
        }
        let Some(out) = self.dj.of(&current.id).cloned() else { return };
        self.dj.gathered = Some(current.id.clone());
        let (through, night) = (self.dj_through(), self.dj_night());
        let (wild, tricks) = (self.dj_push(), self.dj_tricks());
        let energy = self.dj_energy();
        let ours = current.artists.first().map(|a| a.name.to_lowercase());
        let from = self.index + 1;
        let mut found: Vec<(f32, String)> = self.queue[from..].iter().filter(|s| s.duration.is_none_or(|d| d <= LONGEST_SONG)).filter_map(|s| {
            let gist = known::gist(&s.id)?;
            let artist = s.artists.first().map(|a| a.name.to_lowercase());
            let same = if ours.is_some() && artist == ours { 0.3 } else { 0.0 };
            Some((plan::suits_next(&out, &gist, energy, tricks) + 0.4 * self.dj.taste.of(&s.id, artist.as_deref()) - plan::saved_for_later(gist.drive, through, wild, &night) - same + self.dj.tonight.wants(&s.id, self.dj.set.len()), s.id.clone()))
        }).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        // one that's asked for, or on its way in, keeps its place at the front
        let fixed = self.queue[from..].iter().take_while(|s| self.dj.wants.iter().any(|(w, _)| *w == s.id) || self.dj.next.as_ref().is_some_and(|n| n.id == s.id)).count();
        for (n, (_, id)) in found.into_iter().take(BROUGHT).enumerate() {
            let to = from + fixed + n;
            if let Some(at) = self.queue.iter().skip(to).position(|s| s.id == id).map(|p| p + to).filter(|at| *at != to) {
                self.move_in_queue(at, to);
            }
        }
    }

    // where this song may hand over, given how long it has been on and what was asked for
    fn dj_wish(&self, out: &Heard, position: f64) -> Wish {
        let (wild, parts) = (self.dj_push(), self.dj_parts());
        let soonest = (position + SOONEST).max(self.dj.hold);
        let ends = out.ends_ms - 1000.0;
        let beat = out.bpm.map_or(500.0, |b| 60_000.0 / f64::from(b));
        let (from, to) = match self.dj.urge {
            Some(Urge::Drop) => (soonest + 400.0, soonest + 400.0 + beat * 32.0),
            Some(Urge::Next) => (soonest + 1000.0, soonest + 22_000.0),
            None if parts => {
                // real djs stay nearly four minutes on average, and this goes for the best of a song, so it's somewhere below that
                let (short, long) = (105_000.0 - 40_000.0 * f64::from(wild), 180_000.0 - 80_000.0 * f64::from(wild));
                let stay = self.dj.tonight.stay(&self.dj.taste.told);
                (self.dj.landed + short * stay + self.dj.keep, self.dj.landed + long * stay + self.dj.keep)
            }
            None => (ends - 30_000.0, ends),
        };
        // out before the music stops for someone to talk, or for nothing
        let (from, to, ends) = match out.stops(position + 8000.0, out.ends_ms) {
            Some(hole) if hole < to + 4000.0 => (from.min(hole - 12_000.0), hole - 500.0, hole - 500.0),
            _ => (from, to, ends),
        };
        // whatever was wanted, it has to be still to come and before the song is over
        let from = from.max(soonest + 2.0 * beat).min((ends - 8000.0).max(soonest));
        let to = to.max(from + 16.0 * beat).min(ends.max(from));
        Wish { earliest: soonest, swap: (from, to), parts, wild, tricks: self.dj_tricks(), urge: self.dj.urge, recent: self.dj.moves.clone(), apart_from: self.dj_apart_from(position), likes: self.dj.taste.blends }
    }

    // songs asked for right now can't be taken apart in time, and the rest are given long enough on a slow device
    fn dj_apart_from(&self, position: f64) -> Option<f64> {
        const LONGEST_MIX: f64 = 64_000.0;
        self.dj.urge.is_none().then(|| position + 4000.0 + LONGEST_MIX * f64::from(crate::dj::split::pace()))
    }

    fn dj_think(&mut self, current: &SongItem, ahead: &[SongItem], position: f64) {
        let Some(out) = self.dj.of(&current.id).cloned() else { return };
        let ready: Vec<(usize, &SongItem, Arc<Heard>)> = ahead.iter().enumerate().filter_map(|(i, s)| self.dj.shelf.contains_key(&s.id).then(|| self.dj.of(&s.id).cloned()).flatten().map(|h| (i, s, h))).collect();
        if ready.is_empty() {
            return;
        }
        let wish = self.dj_wish(&out, position);
        let keeps = self.dj_keeps_order();
        // with time in hand it waits until it has heard them all, so the order is the best one
        // songs whose beats can meet are worth waiting a little longer for
        let left = wish.swap.0 - position;
        // songs that won't load, or were only heard quickly, aren't waited for past the last moment
        let coming = ahead.iter().filter(|s| !self.dj.trouble.contains_key(&s.id)).count();
        let ready_now = if keeps { ready.len() } else { ready.iter().filter(|(_, _, h)| h.voiced).count() };
        let hurry = self.dj.urge.is_some() || left < VERY_LAST_CALL || left < LAST_CALL && (keeps || ready.iter().any(|(_, _, h)| plan::locks(&out, h)));
        if !hurry && if keeps { ready[0].0 != 0 } else { ready_now < coming } {
            return;
        }
        let (through, night) = (self.dj_through(), self.dj_night());
        let energy = self.dj_energy();
        let surprise = self.dj_surprise_due();
        // the songs further back it already knows, to see where each choice would lead
        let later: Vec<Heard> = self.queue.iter().skip(self.index + 1 + AHEAD).take(24).filter_map(|s| known::gist(&s.id)).collect();
        // the last one of the night is one that's loved
        let minutes = self.dj_minutes() as f32 * 60.0;
        let last = minutes > 0.0 && self.dj.played + 160.0 > minutes;
        // a song that was asked for comes when it fits, the ones before it lead there, and it never waits for more than two
        let wanted = |id: &str| self.dj.wants.iter().find(|(w, _)| w == id).map(|(_, waited)| *waited);
        let asked: Vec<Arc<Heard>> = ready.iter().filter(|(_, s, _)| wanted(&s.id).is_some()).map(|(_, _, h)| h.clone()).collect();
        let overdue = ready.iter().any(|(_, s, _)| wanted(&s.id).is_some_and(|w| w >= 2));
        let extra = |s: &SongItem, h: &Heard| {
            let liked = self.dj.taste.of(&s.id, s.artists.first().map(|a| a.name.as_str()));
            let want = match wanted(&s.id) {
                Some(waited) => 0.7 + 0.8 * waited as f32,
                None if asked.iter().any(|w| !plan::locks(&out, w) && plan::locks(h, w)) => 0.4,
                None => 0.0,
            };
            let told = self.dj.tonight.wants(&s.id, self.dj.set.len()) + self.dj.tonight.sings(&self.dj.taste.told, h);
            told + liked * if last { 1.2 } else if surprise { 0.9 } else { 0.4 } + want - if last { 0.0 } else { plan::saved_for_later(h.drive, through, wish.wild, &night) }
        };
        let artist = |s: &SongItem| s.artists.first().map(|a| a.name.to_lowercase());
        let ours = artist(current);
        let options: Vec<(String, Arc<Heard>, f32)> = ready
            .into_iter()
            .filter(|(_, s, _)| !overdue || wanted(&s.id).is_some())
            .take(if keeps { 1 } else { AHEAD })
            .map(|(i, s, h)| (s.id.clone(), h.clone(), extra(s, &h) - 0.05 * i as f32 - if ours.is_some() && artist(s) == ours { 0.3 } else { 0.0 }))
            .collect();
        let (tell, choice) = channel();
        // with time to spare the likeliest ways of doing it are played through where nobody hears them, and the one that sounds best is taken
        let spare = left > 25_000.0 && wish.urge.is_none();
        let levelled = self.settings.normalize_volume;
        let whole: Vec<Option<Playable>> = std::iter::once(&current.id).chain(options.iter().map(|o| &o.0)).map(|id| self.dj.shelf.get(id).cloned().or_else(|| (*id == current.id).then(|| self.player.source().map(|buffer| Playable { buffer, duration: None, loudness_db: None, meta: Default::default() })).flatten())).collect();
        std::thread::spawn(move || {
            let songs: Vec<(Arc<Heard>, f32)> = options.iter().map(|(_, h, extra)| (h.clone(), *extra)).collect();
            let mut picks = plan::rank(&out, &songs, &later, energy, &wish);
            // with nowhere to leave without cutting somebody off, the song stays on until there is
            let cuts = |p: &[plan::Pick]| p.first().map_or(0.0, |p| p.mixes[0].rude);
            if wish.urge.is_none() && cuts(&picks) > 0.3 {
                let longer = Wish { swap: (wish.swap.0, (wish.swap.1 + 45_000.0).min(out.ends_ms - 1000.0).max(wish.swap.1)), ..wish.clone() };
                let patient = plan::rank(&out, &songs, &later, energy, &longer);
                if !patient.is_empty() && cuts(&patient) < cuts(&picks) - 0.1 {
                    crate::diag::log(&format!("the dj waits for the singer, {:.2} instead of {:.2}", cuts(&patient), cuts(&picks)));
                    picks = patient;
                }
            }
            if let (true, Some(best)) = (spare, picks.first_mut()) {
                let gain = |at: usize, h: &Heard| if levelled { crate::audio::evening(Some(whole[at].as_ref().and_then(|w| w.loudness_db).unwrap_or(f64::from(h.loud_db) + 13.0))) } else { 1.0 };
                let inc = &songs[best.at].0;
                if let (Some(ours), Some(theirs)) = (&whole[0], &whole[best.at + 1]) {
                    let gains = [gain(0, &out), gain(best.at + 1, inc)];
                    crate::audio::rehearsed(&mut best.mixes, plan::tone(inc), [ours.buffer.clone(), theirs.buffer.clone()], gains);
                }
            }
            let offers = picks.into_iter().map(|p| Offer { id: options[p.at].0.clone(), score: p.match_score(), why: plan::reason(&out, &songs[p.at].0, &p.mixes[0]), mixes: p.mixes }).collect();
            let _ = tell.send(offers);
        });
        self.dj.planning = Some(choice);
    }

    // one of the three was picked, and comes in the way it was going to
    pub(super) fn dj_choose(&mut self, id: &str) {
        if self.dj_locked() {
            return self.toast("The next song is already coming in.".into());
        }
        let Some(offer) = self.dj.offers.iter().find(|o| o.id == id).cloned() else { return };
        let position = self.player.position() * 1000.0;
        self.dj.picked = Some(offer.id.clone());
        if self.dj.next.as_ref().is_some_and(|n| n.id == offer.id) {
            return;
        }
        self.dj_rethink();
        // the ones asked for before are still wanted, only after this
        let mix = &offer.mixes[0];
        let in_time = mix.out_start > position + 5000.0;
        let split = self.dj_apart_from(position).is_some_and(|from| mix.out_start >= from);
        let mix = if split || mix.hands.is_none() && mix.spare.is_none() { mix.clone() } else { mix.whole() };
        if in_time {
            self.dj_take_choice(offer.id, mix, position);
        } else if let Some(song) = self.queue.iter().find(|s| s.id == offer.id).cloned() {
            self.dj_next(song);
        }
    }

    // the next three of the ones that were looked at, and round to the first again
    pub(super) fn dj_others(&mut self) {
        self.dj.page = if (self.dj.page + 1) * 3 < self.dj.offers.len() { self.dj.page + 1 } else { 0 };
    }

    fn dj_take_choice(&mut self, id: String, mix: Mix, position: f64) {
        // the queue or the playhead may have moved while it was thinking, and then it thinks again
        let Some(from) = self.queue.iter().skip(self.index + 1).position(|s| s.id == id).map(|p| p + self.index + 1) else { return };
        let (Some(song), Some(heard)) = (self.dj.shelf.get(&id).cloned(), self.dj.of(&id).cloned()) else { return };
        if mix.out_start < position + 700.0 {
            return;
        }
        self.move_in_queue(from, self.index + 1);
        let duration = song.duration.or(self.queue[self.index + 1].duration.map(|d| d as f64)).unwrap_or(heard.length_ms / 1000.0);
        // a song that comes without youtube's own measure is evened out by what was heard, which reads about a db over it
        let loudness = self.settings.normalize_volume.then(|| song.loudness_db.unwrap_or(f64::from(heard.loud_db) + 13.0));
        self.queued_stream_meta = Some(song.meta);
        if self.dj.mash.as_ref().is_some_and(|(s, at)| self.dj.song.as_ref() == Some(s) && position < *at) {
            (self.dj.mash, self.dj.mashed) = (None, self.dj.played - 1000.0);
        }
        let extras = self.dj_borrow(&id, &mix, position);
        self.player.queue_mix(song.buffer, duration, loudness, mix.clone(), plan::tone(&heard), extras);
        self.play.queued_id = Some(id.clone());
        if self.dj_surprise_due() && !matches!(mix.mv, Move::Seamless | Move::Dissolve | Move::SilkBlend) {
            self.dj.surprised = self.dj.played;
        }
        self.dj_wind_up(position, mix.out_start);
        self.dj.next = Some(Next { id, mix });
    }

    // winds the song up into its own biggest moment, made of nothing but the song itself
    fn dj_wind_up(&mut self, position: f64, until: f64) {
        let every = if self.dj_brave() < 0.6 { 600.0 } else { 300.0 };
        let energy = self.dj_energy();
        if !self.dj_may("builds") || self.dj.urge.is_some() || energy < 0.5 || self.dj.played - self.dj.wound < every || self.dj.mash.as_ref().is_some_and(|m| self.dj.song.as_ref() == Some(&m.0)) || self.dj.built == self.dj.song {
            return;
        }
        let Some(out) = self.dj.song.as_ref().and_then(|s| self.dj.of(s)).filter(|h| h.steady()).cloned() else { return };
        // a singer can be left out of it when there's time to take the song apart before it begins
        let work = 5000.0 + 11_000.0 * f64::from(crate::dj::split::pace());
        let ahead = |top: &crate::dj::hear::Grid| top.first - 16.0 * top.period > position + work;
        let Some(top) = plan::peak(&out, position + 9000.0, until - 14_000.0, true).filter(ahead).or_else(|| plan::peak(&out, position + 9000.0, until - 14_000.0, false)) else { return };
        let bar = out.meter() as f32;
        self.dj.built = self.dj.song.clone();
        self.dj.wound = self.dj.played;
        crate::diag::log(&format!("the dj winds it up to {:.0} s", top.first / 1000.0));
        let from = top.first - f64::from(bar) * 4.0 * top.period;
        if out.sung(from, top.first) > 0.02 {
            self.player.build_up_under(from, top.period, bar);
        } else {
            self.player.build_up(from, top.period, bar, false);
        }
    }

    // the moments of other songs laid over this one on the way to the next, never so many that they stop being a surprise
    fn dj_borrow(&mut self, next: &str, mix: &Mix, position: f64) -> Vec<(Arc<StreamBuffer>, Option<f64>, Extra)> {
        let Some((song, out)) = self.dj.song.clone().and_then(|s| Some((s.clone(), self.dj.of(&s)?.clone()))) else { return Vec::new() };
        if !self.dj_extras() || mix.hands.is_none() {
            return Vec::new();
        }
        // the mix itself is made first, and these have to be made after it
        let work = f64::from(mix.length) * mix.out_beat * 2.0 + 25_000.0;
        let soonest = position + 5000.0 + work * f64::from(crate::dj::split::pace());
        let energy = self.dj_energy();
        let mut found: Vec<(Playable, String, Extra)> = Vec::new();
        // another song's singer over this one's music, never the next one's since nobody should hear them before their song, when two songs fit as if they'd been written together
        let every = if self.dj_brave() > 0.84 { 200.0 } else { 420.0 };
        if self.dj_may("mashups") && energy > 0.4 && self.dj.played - self.dj.mashed > every {
            // both have to be taken apart for it, and this one has to have settled into its own speed
            let soonest = (soonest + 45_000.0 * f64::from(crate::dj::split::pace())).max(self.dj.landed + 25_000.0);
            let until = mix.out_start - 13_000.0;
            let guests = self.dj.spare.iter().map(|(s, p)| (&s.id, p)).chain(&self.dj.shelf).filter(|(id, p)| **id != song && *id != next && !p.buffer.failed());
            let best = guests.filter_map(|(id, p)| Some((extras::mashup(&out, self.dj.of(id)?, soonest, until)?, id, p))).max_by(|a, b| self.dj.taste.of(a.1, None).total_cmp(&self.dj.taste.of(b.1, None)));
            if let Some((extra, id, p)) = best {
                found.push((p.clone(), id.clone(), extra));
            }
        }
        if let Some((_, _, extra)) = found.first() {
            (self.dj.mash, self.dj.mashed) = (Some((song.clone(), extra.at)), self.dj.played);
        }
        // near the top of the night, one that was loved earlier
        if found.is_empty() && self.dj_may("mashups") && energy > 0.7 && self.dj.set.len() > 3 {
            let mut earlier: Vec<&(SongItem, Playable)> = self.dj.spare.iter().filter(|(s, p)| s.id != song && s.id != next && !p.buffer.failed() && !self.dj.borrowed.contains(&s.id)).collect();
            earlier.sort_by(|a, b| self.dj.taste.of(&b.0.id, None).total_cmp(&self.dj.taste.of(&a.0.id, None)));
            let line = earlier.into_iter().find_map(|(s, p)| Some((p.clone(), s.id.clone(), extras::again(&out, self.dj.of(&s.id)?, soonest, mix.out_start - 8000.0)?)));
            found.extend(line);
        }
        // and with the energy up, a third song's drums where the two meet
        if energy > 0.6 && self.dj.set.len() % 3 != 0 {
            let others = self.dj.spare.iter().map(|(s, p)| (&s.id, p)).chain(&self.dj.shelf);
            let third = others.filter(|(id, p)| **id != song && *id != next && !p.buffer.failed()).filter_map(|(id, p)| Some((p, id, self.dj.of(id)?)));
            let best = third.filter_map(|(p, id, h)| Some((h.dance, p.clone(), id.clone(), extras::drums(&out, h, mix, soonest)?))).max_by(|a, b| a.0.total_cmp(&b.0));
            found.extend(best.map(|(_, p, id, extra)| (p, id, extra)));
        }
        self.dj.borrowed.extend(found.iter().filter(|(_, _, e)| e.kind == extras::Kind::Again).map(|(_, id, _)| id.clone()));
        found.into_iter().map(|(whole, id, extra)| {
            let loudness = self.settings.normalize_volume.then(|| whole.loudness_db.unwrap_or(self.dj.of(&id).map_or(0.0, |h| f64::from(h.loud_db) + 13.0)));
            (whole.buffer, loudness, extra)
        }).collect()
    }
}

impl Shell {
    // the dj's sheet before a set or in the middle of one, for snapshots
    pub fn open_dj_sample(&mut self, on: bool) {
        self.show_dj();
        let songs: Vec<SongItem> = if self.queue.len() > 1 { self.queue.iter().take(8).cloned().collect() } else { self.library.snapshot().map(|s| s.recent_songs.iter().take(8).cloned().collect()).unwrap_or_default() };
        let [now, next, ..] = &songs[..] else { return };
        if !on {
            return;
        }
        let shape = |i: usize| if i < 20 { 0.35 } else if (90..110).contains(&i) { 0.4 } else { 0.8 + 0.15 * (i as f32 * 0.9).sin() };
        let heard = |bpm: f32, key| Some(Arc::new(Heard { length_ms: 200_000.0, ends_ms: 199_000.0, bpm: Some(bpm), sure: 0.9, beats: (0..400).map(|b| f64::from(b) * 480.0).collect(), key: Some(key), key_sure: 0.8, energy: (0..200).map(shape).collect(), ..Heard::default() }));
        self.dj.heard = HashMap::from([(now.id.clone(), heard(124.0, (9, true))), (next.id.clone(), heard(126.0, (0, false)))]);
        self.dj.on = true;
        self.dj.played = 1300.0;
        self.dj.song = Some(now.id.clone());
        self.dj.shelf.insert(next.id.clone(), Playable { buffer: StreamBuffer::new(), duration: None, loudness_db: None, meta: Default::default() });
        self.dj.next = Some(Next { id: next.id.clone(), mix: Mix { mv: Move::Seamless, length: 32.0, swap: 16.0, quick: true, out_start: 78_000.0, out_beat: 484.0, in_cue: 30_000.0, in_beat: 476.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0, lean: Vec::new(), carry: 0.0, spare: None, rude: 0.0, hush: None, sung: Default::default() } });
        self.dj.last_mix = self.dj.next.as_ref().map(|n| (n.mix.clone(), 1290.0));
        let mixes = vec![self.dj.next.as_ref().expect("just made").mix.clone()];
        let why = [["In the same key.", "It lifts the night."], ["They share almost every note.", "Comes in on its best part."], ["Moved a touch in pitch to fit.", "Almost the same speed."]];
        self.dj.offers = songs.iter().skip(1).take(6).enumerate().map(|(i, s)| Offer { id: s.id.clone(), score: 96 - 5 * i as u32, why: why[i % 3], mixes: mixes.clone() }).collect();
        self.current = Some(now.clone());
        self.queue = songs;
    }
}

fn save(shell: &mut Shell, name: &str, value: serde_json::Value) {
    set_pref(&mut shell.settings, &["dj", name], value);
    shell.backend.update_settings(shell.settings.clone());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::StreamMeta;

    // the written words of a song are held against what was heard in it, and kept with it for another night
    #[test]
    #[ignore = "needs a graphics card, and its own MOCHY_DATA_DIR"]
    fn the_words_of_a_song_sharpen_its_lines() {
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shell = Shell::new(&gpu, &mut renderer, Arc::new(|| {})).unwrap();
        let line = |from: f64, to: f64| crate::dj::lines::Line { from, to, lead: 1.0, ..Default::default() };
        let mut lines: Vec<_> = (0..10).map(|n| line(f64::from(n) * 5000.0, f64::from(n) * 5000.0 + 3500.0)).collect();
        lines.push(line(60_000.0, 68_000.0));
        let heard = Heard { voiced: true, length_ms: 90_000.0, lines, ..Heard::default() };
        let song: SongItem = serde_json::from_value(json!({ "id": "wordy", "title": "Wordy", "artists": [], "duration": 90, "thumbnail": "" })).unwrap();
        known::keep("wordy", &heard);
        shell.dj.heard.insert("wordy".into(), Some(Arc::new(heard)));
        shell.queue = vec![song];
        shell.dj_ask_words();
        assert_eq!(shell.dj.words, ["wordy"]);
        // no internet, so it may be asked for another night
        shell.dj_read("wordy", &[]);
        assert!(!shell.dj.of("wordy").unwrap().worded);
        let words: Vec<f64> = (0..10).map(|n| f64::from(n) * 5000.0).chain([60_000.0, 64_000.0]).collect();
        shell.dj_read("wordy", &words);
        let better = shell.dj.of("wordy").unwrap();
        assert!(better.worded && better.lines.len() == 12 && better.lines[11].runs_on);
        std::thread::sleep(Duration::from_millis(400));
        let kept = known::heard("wordy").unwrap();
        assert!(kept.worded && kept.lines.len() == 12);
    }

    // the slider only ever stands where it was put, however late the saves come back
    #[test]
    #[ignore = "needs a graphics card, and its own MOCHY_DATA_DIR"]
    fn the_brave_slider_stays_where_it_was_put() {
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shell = Shell::new(&gpu, &mut renderer, Arc::new(|| {})).unwrap();
        let mut wait = |shell: &mut Shell, ms: u64| (0..ms / 16).filter(|_| { std::thread::sleep(Duration::from_millis(16)); let was = shell.dj_brave(); shell.pump(&gpu, &mut renderer); (shell.dj_brave() - was).abs() > 1e-4 }).count();
        wait(&mut shell, 1500);
        let (mut jumps, mut lost) = (0, 0);
        for pull in 0..12 {
            for step in 0..=20 {
                shell.dj_be_brave(if pull % 2 == 0 { step } else { 20 - step } as f32 * 0.05);
                jumps += wait(&mut shell, 16);
            }
            let put = if pull % 2 == 0 { 1.0 } else { 0.0 };
            jumps += wait(&mut shell, 700);
            lost += usize::from((shell.dj_brave() - put).abs() > 1e-4);
        }
        println!("moved by itself {jumps} times, ended in the wrong place {lost} of 12 times");
        assert_eq!((jumps, lost), (0, 0));
    }

    // a whole set through the real player with real sound going out, songs from files standing in for youtube's
    #[test]
    #[ignore = "needs a sound output, and songs with their paths split by | in MOCHY_DJ_SONGS"]
    fn a_set_with_every_button() {
        let files: Vec<std::path::PathBuf> = std::env::var("MOCHY_DJ_SONGS").expect("MOCHY_DJ_SONGS").split('|').map(Into::into).collect();
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shell = Shell::new(&gpu, &mut renderer, Arc::new(|| {})).unwrap();
        let started = Instant::now();
        let mut run = |shell: &mut Shell, secs: f32, done: &dyn Fn(&Shell) -> bool| {
            let until = Instant::now() + Duration::from_secs_f32(secs);
            while Instant::now() < until && !done(shell) {
                let wanted: Vec<String> = shell.play.want_now.iter().chain(&shell.dj.asked).cloned().collect();
                for name in wanted {
                    let at: usize = name[..1].parse().unwrap();
                    let bytes = std::fs::read(&files[at % files.len()]).unwrap();
                    let buffer = StreamBuffer::new();
                    buffer.push(&bytes);
                    buffer.finish(true);
                    let result = if name.starts_with('7') { Err("gone".into()) } else { Ok(Playable { buffer, duration: None, loudness_db: None, meta: StreamMeta::default() }) };
                    shell.accept_stream(name, None, result);
                }
                shell.pump(&gpu, &mut renderer);
                shell.tick_playback(started.elapsed().as_secs_f32());
                std::thread::sleep(Duration::from_millis(10));
            }
            done(shell)
        };
        let song = |n: usize| -> SongItem { serde_json::from_value(json!({ "id": format!("{n}aaaaaaaaaa"), "title": format!("Song {n}"), "artists": [], "duration": 600, "thumbnail": "" })).unwrap() };
        // song 7 never loads, so the set has to go round it
        shell.dj_with([0, 7, 1, 2, 3, 4, 5].map(song).to_vec());
        assert!(shell.dj.on() && run(&mut shell, 200.0, &|s| s.dj.next.is_some()), "nothing was planned: heard {:?}", shell.dj.heard.keys());
        // it's asked for three times before it's given up on
        assert!(run(&mut shell, 40.0, &|s| !s.queue.iter().any(|s| s.title == "Song 7")), "{:?}", shell.dj.trouble);
        let first = shell.current.clone().unwrap().id;
        println!("first {first}, then {:?}", shell.dj.next.as_ref().map(|n| (&n.id, n.mix.mv, n.mix.length)));

        for (urge, within) in [(Urge::Drop, 22.0), (Urge::Next, 40.0), (Urge::Drop, 22.0)] {
            let was = shell.current.clone().unwrap().id;
            run(&mut shell, 60.0, &|s| s.dj.next.is_some() && !s.dj_locked());
            assert!(shell.dj_urge(urge));
            assert!(run(&mut shell, 10.0, &|s| s.dj.next.is_some()), "{urge:?} wasn't planned");
            let mix = shell.dj.next.as_ref().unwrap().mix.clone();
            let pressed = Instant::now();
            assert!(run(&mut shell, within, &|s| s.current.as_ref().is_some_and(|c| c.id != was)), "{urge:?} never came: {mix:?} at {}", shell.player.position());
            let off = shell.player.position() - mix.in_cue / 1000.0;
            println!("{urge:?} came after {:.1} s as {:?} into {} at {:.1} s ({:+.2})", pressed.elapsed().as_secs_f32(), mix.mv, shell.current.as_ref().unwrap().title, mix.in_cue / 1000.0, off);
            assert!((0.0..0.3).contains(&off), "it says it's at {}", shell.player.position());
            // the clock keeps to the sound through the mix and the tempo easing back
            let (from, at) = (Instant::now(), shell.player.position());
            run(&mut shell, 6.0, &|_| false);
            let pace = (shell.player.position() - at) / from.elapsed().as_secs_f64();
            assert!((0.9..1.1).contains(&pace), "{pace}");
        }
        // a song with no steady beat has nothing to build on, so on to one that has
        for _ in 0..4 {
            run(&mut shell, 60.0, &|s| s.dj.next.is_some() && !s.dj_locked());
            let on = shell.current.clone().unwrap().id;
            if shell.dj.of(&on).unwrap().steady() {
                break;
            }
            assert!(shell.dj_urge(Urge::Next) && run(&mut shell, 60.0, &|s| s.current.as_ref().is_some_and(|c| c.id != on) && !s.player.mixing()));
        }
        shell.dj_build_up();
        assert!(shell.dj.hold > 0.0);
        let position = shell.player.position();
        run(&mut shell, 12.0, &|_| false);
        assert!(shell.player.position() > position + 11.0 && shell.playing());
        // a song that's asked for goes behind the one on its way in, and comes
        shell.dj.taste = Taste::default();
        let asked = song(6);
        shell.dj.asking = true;
        shell.dj_found(Ok(vec![asked.clone()]));
        assert!(shell.dj.wants.len() == 1 && shell.queue[shell.index + 1..].iter().take(2).any(|s| s.id == asked.id));
        for _ in 0..3 {
            run(&mut shell, 40.0, &|s| s.dj.of(&asked.id).is_some() && s.dj.next.is_some() && !s.dj_locked());
            let on = shell.current.clone().unwrap().id;
            if on == asked.id {
                break;
            }
            assert!(shell.dj_urge(Urge::Next) && run(&mut shell, 60.0, &|s| s.current.as_ref().is_some_and(|c| c.id != on) && !s.player.mixing()));
        }
        assert_eq!(shell.current.as_ref().unwrap().id, asked.id);
        assert!(shell.dj.wants.is_empty() && shell.dj.last_mix.is_some());
        shell.dj_fire();
        assert!(shell.dj.taste.of(&asked.id, None) > 0.3 && shell.dj.last_mix.is_none());
        // play next means the very next one, whatever the dj would rather
        run(&mut shell, 40.0, &|s| s.dj.next.is_some() && !s.dj_locked());
        let rather = shell.dj.next.as_ref().unwrap().id.clone();
        let told = [2, 3].map(song).into_iter().find(|s| s.id != rather && s.id != asked.id).unwrap();
        shell.play_next(told.clone());
        assert!(run(&mut shell, 60.0, &|s| s.dj.next.as_ref().is_some_and(|n| n.id == told.id)), "it chose {:?} over {}", shell.dj.next.as_ref().map(|n| &n.id), told.id);
        // the internet goes: everything still to come is out of reach, and one from earlier takes over
        shell.dj_rethink();
        shell.queue.truncate(shell.index + 1);
        let gone = SongItem { id: "7bbbbbbbbbb".into(), ..song(7) };
        shell.queue.push(gone);
        shell.dj.shelf.clear();
        let on = shell.current.clone().unwrap().id;
        let ends = shell.dj.of(&on).unwrap().ends_ms / 1000.0;
        shell.player.seek(ends - 45.0);
        assert!(run(&mut shell, 60.0, &|s| s.current.as_ref().is_some_and(|c| c.id != on)), "it stopped: spare {:?} next {:?}", shell.dj.spare.iter().map(|s| &s.0.title).collect::<Vec<_>>(), shell.dj.next.as_ref().map(|n| &n.id));
        println!("with no internet it went on to {}", shell.current.as_ref().unwrap().title);
        assert!(shell.playing());
        shell.queue.truncate(shell.index + 1);
        shell.queue.push(song(2));
        run(&mut shell, 20.0, &|s| !s.player.mixing());
        // picking a song by hand and stopping both leave it playing on
        let at = shell.index + 1;
        shell.play_index(at);
        assert!(run(&mut shell, 10.0, &|s| s.player.position() > 0.5));
        shell.stop_dj();
        assert!(run(&mut shell, 3.0, &|s| s.player.position() > 2.0) && shell.playing() && !shell.dj.on());
    }

    // nothing pressed, so every hand-over is made the way it's meant to be, with the songs taken apart in time
    #[test]
    #[ignore = "needs a sound output, songs with their paths split by | in MOCHY_DJ_SONGS, and ten minutes"]
    fn a_set_left_alone() {
        let files: Vec<std::path::PathBuf> = std::env::var("MOCHY_DJ_SONGS").expect("MOCHY_DJ_SONGS").split('|').map(Into::into).collect();
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shell = Shell::new(&gpu, &mut renderer, Arc::new(|| {})).unwrap();
        let song = |n: usize| -> SongItem { serde_json::from_value(json!({ "id": format!("{}ccccccccc{n}", n % 10), "title": files[n].file_stem().unwrap().to_string_lossy(), "artists": [], "duration": 600, "thumbnail": "" })).unwrap() };
        save(&mut shell, "energy", json!(1.0));
        if std::env::var("MOCHY_PEAK").is_ok() {
            // drawn at full from start to end, so everything saved for the top of a night comes now
            save(&mut shell, "night", json!(vec![1.0; plan::NIGHT.len()]));
        }
        shell.dj_with((0..files.len()).map(song).collect());
        let started = Instant::now();
        let secs: u64 = std::env::var("MOCHY_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(540);
        let (mut on, mut mixes) = (String::new(), 0);
        let (mut worst, mut offered) = (Duration::ZERO, Vec::new());
        while started.elapsed() < Duration::from_secs(secs) {
            let wanted: Vec<String> = shell.play.want_now.iter().chain(&shell.dj.asked).cloned().collect();
            for name in wanted {
                let Some(at) = (0..files.len()).find(|n| song(*n).id == name) else { continue };
                let buffer = StreamBuffer::new();
                buffer.push(&std::fs::read(&files[at]).unwrap());
                buffer.finish(true);
                shell.accept_stream(name, None, Ok(Playable { buffer, duration: None, loudness_db: None, meta: StreamMeta::default() }));
            }
            let tick = Instant::now();
            shell.pump(&gpu, &mut renderer);
            shell.tick_playback(started.elapsed().as_secs_f32());
            worst = worst.max(tick.elapsed());
            if !shell.dj.offers.is_empty() {
                offered = shell.dj.offers.iter().map(|o| o.score).collect();
            }
            let now = shell.current.as_ref().map(|s| s.title.clone()).unwrap_or_default();
            if now != on {
                println!("{:>4}s now {now} by {:?}, the choices were {offered:?}", started.elapsed().as_secs(), shell.dj.moves.last());
                (on, mixes) = (now, mixes + 1);
            }
            assert!(shell.dj.on());
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("{} hand-overs, the longest the screen ever waited {worst:?}, pace {:.2}", mixes - 1, crate::dj::split::pace());
        assert!(mixes > (secs / 120) as usize);
    }
}
