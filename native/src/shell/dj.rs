// hummoth dj: songs from the queue, the library or youtube music loaded a few ahead, heard, put in the best order and mixed into one set, with a slider and four buttons to steer it

use super::playback::REPEAT_OFF;
use super::settings::{action_pill, toggle_row};
use super::settings_prefs::{blur_enabled, high_quality_stream, pref_bool, pref_f32, pref_value, set_pref};
use super::sheet::{centred, panel, scrim, TILE, TILE_LIT};
use super::Shell;
use crate::audio::stream::StreamBuffer;
use crate::audio::room::Room;
use crate::backend::{CollectionId, Playable, LOCAL_LIKED_ID};
use crate::dj::extras::{self, Extra};
use crate::dj::hear::Heard;
use crate::dj::known::{self, Taste};
use crate::dj::moves::Move;
use crate::dj::plan::{self, Mix, Urge, Wish};
use crate::gfx::{Color, Scene, TextSystem};
use crate::theme::{bold, cover_corner, font, ACCENT, ACCENT_INK, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{hover, slider, text_field, TextFieldOpts};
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
// set lengths in minutes, 0 plays on until it's stopped
const LENGTHS: [u32; 4] = [30, 60, 120, 0];

// songs already played that are kept whole, so the music goes on when the internet doesn't
const CRATE: usize = 5;
// tries before a song that won't load is given up on, as long as others do
const TRIES: u32 = 3;
// how long after a hand-over it can still be called fire, in seconds of set
const FIRE: f32 = 75.0;

struct Next {
    id: String,
    mix: Mix,
}

type Choice = Option<(String, Mix)>;

#[derive(Default)]
pub(crate) struct Dj {
    open: bool,
    on: bool,
    find: String,
    finding: bool,
    // seconds of set played so far
    played: f32,
    // the song the numbers below belong to, and where in it the set came in, in milliseconds
    song: Option<String>,
    landed: f64,
    // more time asked for with "keep this"
    keep: f64,
    // no mix may begin before this, while a build up runs
    hold: f64,
    next: Option<Next>,
    urge: Option<Urge>,
    planning: Option<Receiver<Choice>>,
    // songs loaded ahead, and what was heard in each, none for one that can't be read
    shelf: HashMap<String, Playable>,
    heard: HashMap<String, Option<Arc<Heard>>>,
    asked: Vec<String>,
    listening: Vec<(String, Receiver<Option<Heard>>)>,
    moves: Vec<Move>,
    set: Vec<SongItem>,
    // songs that wouldn't load, how often and when last, and when one last did
    trouble: HashMap<String, (u32, Instant)>,
    loaded: Option<Instant>,
    spare: Vec<(SongItem, Playable)>,
    // songs asked for, with how many have played since
    wants: Vec<(String, u32)>,
    ask: String,
    asking: bool,
    taste: Taste,
    // the hand-over just heard and when, until it's been called fire
    last_mix: Option<(Mix, f32)>,
    room: Room,
    // the songs a line was borrowed from tonight
    borrowed: Vec<String>,
}

impl Dj {
    pub fn on(&self) -> bool {
        self.on
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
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
            let heard = known::heard(&name).or_else(|| crate::audio::listen(buffer.clone()));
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

    fn may_ask(&self, id: &str) -> bool {
        self.trouble.get(id).is_none_or(|(tries, at)| at.elapsed() > Duration::from_secs(4 * u64::from((*tries).min(5))))
    }

    // whole songs in hand that can be mixed in with no internet at all
    fn in_hand(&self) -> usize {
        self.shelf.keys().filter(|id| self.of(id).is_some()).count()
    }

    fn collect(&mut self) {
        let (heard, mut fell) = (&mut self.heard, Vec::new());
        self.listening.retain(|(id, news)| loop {
            match news.try_recv() {
                Ok(Some(found)) => drop(heard.insert(id.clone(), Some(Arc::new(found)))),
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

    fn of(&self, id: &str) -> Option<&Arc<Heard>> {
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
        self.dj.open = true;
    }

    fn dj_parts(&self) -> bool {
        pref_bool(&self.settings, &["dj", "bestParts"], true)
    }

    // moves meant to be heard, off unless they're asked for
    fn dj_tricks(&self) -> bool {
        pref_bool(&self.settings, &["dj", "tricks"], false)
    }

    fn dj_wild(&self) -> f32 {
        pref_f32(&self.settings, &["dj", "energy"], 0.6).clamp(0.0, 1.0)
    }

    // the slider, pushed up by a room that's shouting back
    fn dj_push(&self) -> f32 {
        (self.dj_wild() + 0.3 * self.dj.room.lively()).min(1.0)
    }

    fn dj_extras(&self) -> bool {
        pref_bool(&self.settings, &["dj", "extras"], true)
    }

    fn dj_feels(&self) -> bool {
        pref_bool(&self.settings, &["dj", "room"], false)
    }

    fn dj_minutes(&self) -> u32 {
        pref_f32(&self.settings, &["dj", "minutes"], 60.0) as u32
    }

    // the night as it was drawn, empty when nobody did
    fn dj_night(&self) -> Vec<f32> {
        pref_value::<Vec<f32>>(&self.settings, &["dj", "night"]).into_iter().map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 }).collect()
    }

    // how far through the night it is, and one without an end comes in waves of three quarters of an hour
    fn dj_through(&self) -> f32 {
        let minutes = self.dj_minutes();
        if minutes == 0 { (self.dj.played / 2700.0).fract() } else { (self.dj.played / (minutes as f32 * 60.0)).min(1.0) }
    }

    // a song someone asked for, played when it fits and within three songs
    fn dj_ask(&mut self) {
        if self.dj.asking || self.dj.ask.trim().is_empty() {
            return;
        }
        self.dj.asking = true;
        self.backend.dj_find(self.dj.ask.trim());
    }

    fn dj_wants(&mut self, song: SongItem) {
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

    // the last hand-over was loved, and so are more like it
    fn dj_fire(&mut self) {
        let Some((mix, _)) = self.dj.last_mix.take() else { return };
        self.dj.taste.blend(&mix, 1.0);
        self.dj_feel(0.5);
        self.toast("More like that coming.".into());
    }

    fn dj_feel(&mut self, how: f32) {
        if let Some(song) = &self.current {
            self.dj.taste.song(&song.id, song.artists.first().map(|a| a.name.as_str()), how);
            self.dj.taste.save();
        }
    }

    fn dj_keeps_order(&self) -> bool {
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
        self.dj = Dj { open: self.dj.open, on: true, heard, taste: Taste::read(), ..Dj::default() };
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
        self.dj.open = true;
        self.play_list(songs, 0);
        self.start_dj();
    }

    pub(super) fn stop_dj(&mut self) {
        if !self.dj.on {
            return;
        }
        self.dj.on = false;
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
            self.dj_feel(if on < 45_000.0 { -0.7 } else { -0.1 });
            if let Some((mix, _)) = self.dj.last_mix.take().filter(|_| on < 25_000.0) {
                self.dj.taste.blend(&mix, -0.5);
            }
        }
        self.dj_rethink();
        self.dj.urge = Some(urge);
        true
    }

    fn dj_locked(&self) -> bool {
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

    fn dj_keep(&mut self) {
        if self.dj_locked() {
            return self.toast("The next song is already coming in.".into());
        }
        self.dj.keep += 45_000.0;
        self.dj_feel(0.6);
        self.dj_rethink();
        self.toast("Staying with this one a little longer.".into());
    }

    fn dj_build_up(&mut self) {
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
        self.player.build_up(at, beat, bar);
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
        self.dj.collect();
        if self.dj.song.as_ref() != Some(&current.id) {
            // a new song is on, by the plan or by hand
            let planned = self.dj.next.take().filter(|n| n.id == current.id);
            self.dj.landed = planned.as_ref().map_or(self.player.position() * 1000.0, |n| n.mix.in_cue);
            self.dj.last_mix = None;
            if let Some(n) = planned {
                self.dj.moves.push(n.mix.mv);
                self.dj.last_mix = Some((n.mix, self.dj.played));
            }
            self.dj.wants.retain(|(id, _)| *id != current.id);
            self.dj.wants.iter_mut().for_each(|w| w.1 += 1);
            self.dj.song = Some(current.id.clone());
            (self.dj.keep, self.dj.hold, self.dj.urge, self.dj.planning) = (0.0, 0.0, None, None);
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
            if self.dj.heard.get(id).is_some_and(Option::is_none) && !self.dj.shelf.contains_key(id) {
                self.queue.remove(at);
            } else {
                at += 1;
            }
        }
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
            }
            return;
        }
        if self.player.mixing() || self.dj_done() || self.sleep_timer.is_end_of_song() {
            return;
        }
        if let Some(planning) = &self.dj.planning {
            match planning.try_recv() {
                Ok(choice) => {
                    self.dj.planning = None;
                    if let Some((id, mix)) = choice {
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
        self.toast("Slow internet, so here's one from earlier.".into());
        self.dj.shelf.insert(song.id.clone(), whole);
        self.queue.insert(self.index + 1, song);
    }

    // where this song may hand over, given how long it has been on and what was asked for
    fn dj_wish(&self, out: &Heard, position: f64) -> Wish {
        let (wild, parts) = (self.dj_push(), self.dj_parts());
        let soonest = (position + SOONEST).max(self.dj.hold);
        let ends = out.ends_ms - 1000.0;
        let beat = out.bpm.map_or(500.0, |b| 60_000.0 / f64::from(b));
        let (from, to) = match self.dj.urge {
            Some(Urge::Drop) => (soonest + 400.0, soonest + 400.0 + beat * 16.0),
            Some(Urge::Next) => (soonest + 1000.0, soonest + 22_000.0),
            None if parts => {
                let (short, long) = (80_000.0 - 30_000.0 * f64::from(wild), 150_000.0 - 60_000.0 * f64::from(wild));
                (self.dj.landed + short + self.dj.keep, self.dj.landed + long + self.dj.keep)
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
        let energy = plan::arc(through, wish.wild, &night);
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
            liked * if last { 1.2 } else { 0.4 } + want - if last { 0.0 } else { plan::saved_for_later(h.drive, through, wish.wild, &night) }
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
        std::thread::spawn(move || {
            let songs: Vec<(Arc<Heard>, f32)> = options.iter().map(|(_, h, extra)| (h.clone(), *extra)).collect();
            let _ = tell.send(plan::choose(&out, &songs, energy, &wish).map(|(at, mix)| (options[at].0.clone(), mix)));
        });
        self.dj.planning = Some(choice);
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
        let extras = self.dj_borrow(&id, &heard, &mix, position);
        self.player.queue_mix(song.buffer, duration, loudness, mix.clone(), plan::tone(&heard), extras);
        self.play.queued_id = Some(id.clone());
        self.dj.next = Some(Next { id, mix });
    }

    // the moments of other songs laid over this one on the way to the next, never so many that they stop being a surprise
    fn dj_borrow(&mut self, next: &str, heard: &Heard, mix: &Mix, position: f64) -> Vec<(Arc<StreamBuffer>, Option<f64>, Extra)> {
        let Some((song, out)) = self.dj.song.clone().and_then(|s| Some((s.clone(), self.dj.of(&s)?.clone()))) else { return Vec::new() };
        if !self.dj_extras() || mix.hands.is_none() {
            return Vec::new();
        }
        // the mix itself is made first, and these have to be made after it
        let work = f64::from(mix.length) * mix.out_beat * 2.0 + 25_000.0;
        let soonest = position + 5000.0 + work * f64::from(crate::dj::split::pace());
        let energy = plan::arc(self.dj_through(), self.dj_push(), &self.dj_night());
        let mut found = Vec::new();
        // every other song, a word of the next one
        if self.dj.set.len() % 2 == 1 {
            if let (Some(extra), Some(whole)) = (extras::tease(&out, heard, mix, soonest), self.dj.shelf.get(next)) {
                found.push((whole.clone(), next.to_string(), extra));
            }
        }
        // near the top of the night, one that was loved earlier
        if found.is_empty() && energy > 0.7 && self.dj.set.len() > 3 {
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
        self.dj.open = true;
        let songs: Vec<SongItem> = self.library.snapshot().map(|s| s.recent_songs.iter().take(2).cloned().collect()).unwrap_or_default();
        let [now, next] = &songs[..] else { return };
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
        self.dj.next = Some(Next { id: next.id.clone(), mix: Mix { mv: Move::Seamless, length: 32.0, swap: 16.0, quick: true, out_start: 78_000.0, out_beat: 484.0, in_cue: 30_000.0, in_beat: 476.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0, hold: None, ride: Vec::new(), level: 0.0, hands: None, bar: 4.0 } });
        self.dj.last_mix = self.dj.next.as_ref().map(|n| (n.mix.clone(), 1290.0));
        self.current = Some(now.clone());
        self.queue = songs;
    }
}

const WIDTH: f32 = 460.0;
const PAD: f32 = 20.0;

fn big_button<'a>(ui: &mut Ui, me: Id, label: &'static str, strong: bool, ready: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = crate::widgets::bounce(ui, me, 1.0, 0.95);
    let (bg, ink) = if strong { (ACCENT, ACCENT_INK) } else { (TILE.lerp(TILE_LIT, lit), TEXT) };
    row().id(me).grow(1.0).w(0.0).h(60.0).radius(18.0).center().bg(bg).scale(press).opacity(if ready { 1.0 } else { 0.45 }).child(text(label, bold(15.0, ink)))
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let showing = shell.dj.open;
    let open = ui.flag(id("dj"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("dj-scrim")) || ui.clicked(id("dj-close")) {
        shell.dj.open = false;
        ui.blur();
    }
    let scale = scene.scale();
    let width = WIDTH.min(w - 24.0);
    let (body, height) = if shell.dj.on { decks(shell, ui, scale, width - PAD * 2.0) } else { door(shell, ui) };
    scrim(ui, scene, text_system, id("dj-scrim"), open, w, h);
    let close = id("dj-close");
    let lit = hover(ui, close);
    let head = row()
        .w_full()
        .align_center()
        .justify_between()
        .child(text("Hummoth DJ", bold(17.0, TEXT)))
        .child(row().id(close).size(32.0, 32.0).radius(16.0).center().bg(Color::WHITE.with_alpha(0.08 + 0.08 * lit)).child(icon("close", 13.0, TEXT)));
    let rect = centred(shell, ui, w, h, width, height);
    let height = rect.h;
    let body = col().w_full().h_full().gap(14.0).child(head).child(body.scroll_y(id("dj-body")).no_scrollbar().grow(1.0).min_h(0.0).w_full());
    ui.render(scene, text_system, panel(id("dj-panel"), open, 0.0, width, height, PAD, blur_enabled(&shell.settings)).child(body), rect);
}

fn save(shell: &mut Shell, name: &str, value: serde_json::Value) {
    set_pref(&mut shell.settings, &["dj", name], value);
    shell.backend.update_settings(shell.settings.clone());
}

fn choices<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let minutes = shell.dj_minutes();
    let mut lengths = row().w_full().gap(6.0).wrap().align_center().child(text("How long", bold(13.0, TEXT)).grow(1.0));
    for (i, (length, name)) in LENGTHS.into_iter().zip(["30 min", "1 hour", "2 hours", "Non-stop"]).enumerate() {
        let me = id_at("dj-length", i);
        if ui.clicked(me) {
            save(shell, "minutes", json!(length));
        }
        lengths = lengths.child(action_pill(ui, me, name, false, minutes == length));
    }
    let mut body = col().w_full().gap(10.0).child(night(shell, ui)).child(lengths);
    for (i, (name, title, on)) in [("bestParts", "Play only the best parts", shell.dj_parts()), ("tricks", "Big DJ moves between songs", shell.dj_tricks()), ("extras", "Slip in bits of other songs", shell.dj_extras()), ("room", "Feel the room (uses the microphone)", shell.dj_feels()), ("keepOrder", "Keep my order", shell.dj_keeps_order())].into_iter().enumerate() {
        let (el, flipped) = toggle_row(ui, id_at("dj-toggle", i), None, title, on);
        if flipped {
            save(shell, name, json!(!on));
            if shell.dj.on && !shell.dj_locked() && name != "room" {
                shell.dj_rethink();
            }
        }
        body = body.child(el);
    }
    body
}

// the night as a line of bars to draw with a finger, lit up to where the set is
fn night<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    const BARS: usize = 39;
    const TALL: f32 = 76.0;
    let (me, reset) = (id("dj-night"), id("dj-night-reset"));
    let mut drawn = shell.dj_night();
    let own = drawn.len() == plan::NIGHT.len();
    if !own {
        drawn = plan::NIGHT.to_vec();
    }
    if ui.dragging(me) || ui.clicked(me) {
        if let (Some(r), Some((px, py))) = (ui.rect(me), ui.input.pointer) {
            let x = ((px - r.x) / r.w.max(1.0)).clamp(0.0, 1.0) * (drawn.len() - 1) as f32;
            let to = (1.0 - (py - r.y - 4.0) / (r.h - 8.0).max(1.0)).clamp(0.0, 1.0);
            let i = x.round() as usize;
            if (drawn[i] - to).abs() > 0.02 {
                drawn[i] = to;
                save(shell, "night", json!(drawn));
                if shell.dj.on && shell.dj.urge.is_none() && !shell.dj_locked() {
                    shell.dj_rethink();
                }
            }
        }
    }
    if own && ui.clicked(reset) {
        save(shell, "night", json!([]));
    }
    let now = if shell.dj.on { shell.dj_through() } else { -1.0 };
    let mut bars = row().id(me).w_full().h(TALL).justify_between().align_end();
    for i in 0..BARS {
        let p = i as f32 / (BARS - 1) as f32;
        let color = if p <= now { ACCENT } else { Color::WHITE.with_alpha(if own { 0.6 } else { 0.3 }) };
        bars = bars.child(div().w(4.0).h(4.0 + (TALL - 8.0) * plan::night_at(&drawn, p)).radius(2.0).bg(color));
    }
    col()
        .w_full()
        .gap(8.0)
        .child(row().w_full().h(30.0).align_center().child(text("Draw the night", bold(13.0, TEXT)).grow(1.0)).child_if(own, || action_pill(ui, reset, "Reset", false, false)))
        .child(bars)
        .child(row().w_full().justify_between().child(text("Start", font(12.0, TEXT_SECONDARY))).child(text("End", font(12.0, TEXT_SECONDARY))))
}

fn energy<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let wild = shell.dj_wild();
    let (el, moved) = slider(ui, id("dj-energy"), wild, 0.0, 1.0, 0.05);
    if let Some(to) = moved {
        save(shell, "energy", json!(to));
        // what's planned was planned for another mood
        if shell.dj.on && shell.dj.urge.is_none() && !shell.dj_locked() {
            shell.dj_rethink();
        }
    }
    col().w_full().gap(4.0).child(el).child(row().w_full().justify_between().child(text("Chill", font(12.0, TEXT_SECONDARY))).child(text("Energy", bold(12.0, TEXT))).child(text("Wild", font(12.0, TEXT_SECONDARY))))
}

// what to play, before it starts
fn door<'a>(shell: &mut Shell, ui: &mut Ui) -> (El<'a>, f32) {
    let look = TextFieldOpts { placeholder: "A song, an artist or a mood", max_len: 100, height: 44.0, radius: 14.0, ..TextFieldOpts::default() };
    let (field, _, entered) = text_field(ui, id("dj-find"), &mut shell.dj.find, look);
    if (entered || ui.clicked(id("dj-go"))) && !shell.dj.finding && !shell.dj.find.trim().is_empty() {
        shell.dj.finding = true;
        ui.blur();
        shell.backend.dj_find(shell.dj.find.trim());
    }
    let go = big_button(ui, id("dj-go"), if shell.dj.finding { "Finding…" } else { "Mix it" }, true, true).h(44.0).radius(22.0);
    let mut sources: Vec<(String, Option<String>)> = Vec::new();
    if shell.current.is_some() {
        sources.push((crate::i18n::tr("What's in the queue".into()).to_string(), None));
    }
    if let Some(snap) = shell.library.snapshot() {
        if !snap.liked_songs.is_empty() {
            sources.push((crate::i18n::tr("Liked songs".into()).to_string(), Some(LOCAL_LIKED_ID.into())));
        }
        sources.extend(snap.playlists.iter().chain(snap.device_playlists.iter().filter(|p| p.in_my_playlists)).map(|p| (p.name.clone(), Some(p.id.clone()))));
    }
    sources.truncate(12);
    let mut pills = row().w_full().gap(8.0).wrap();
    let mut picked = None;
    for (i, (name, source)) in sources.iter().enumerate() {
        let me = id_at("dj-source", i);
        if ui.clicked(me) {
            picked = Some(source.clone());
        }
        let short: String = if name.chars().count() > 28 { name.chars().take(27).chain(['…']).collect() } else { name.clone() };
        let lit = hover(ui, me);
        pills = pills.child(row().id(me).h(36.0).px(14.0).radius(18.0).center().bg(TILE.lerp(TILE_LIT, lit)).child(text_raw(short, bold(13.0, TEXT))));
    }
    match picked {
        Some(None) => drop(shell.start_dj()),
        Some(Some(list)) => super::sheet::dj_with(shell, CollectionId::Playlist(list)),
        None => {}
    }
    let rows = sources.len().div_ceil(2) as f32;
    let body = col()
        .gap(14.0)
        .child(text("Pick some songs. The DJ finds the best parts, puts them in order and mixes them on the beat.", font(13.0, TEXT_SECONDARY).line_height(1.4)).w_full())
        .child(row().w_full().gap(10.0).align_center().child(div().grow(1.0).min_w(0.0).child(field)).child(row().w(120.0).child(go)))
        .child_if(!sources.is_empty(), || text("Or start with", bold(13.0, TEXT)))
        .child(pills)
        .child(energy(shell, ui))
        .child(choices(shell, ui));
    (body, if shell.phone { 794.0 } else { 750.0 } + rows * 44.0)
}

// the song's energy as bars, lit up to where it is, with a mark where the next one comes in
fn wave<'a>(heard: &Heard, position: f64, leaves: Option<f64>, width: f32) -> El<'a> {
    let bars = (width / 5.0) as usize;
    let mut wave = row().w_full().h(44.0).gap(2.0).align_center();
    for i in 0..bars {
        let at = |i: usize| heard.length_ms * i as f64 / bars as f64;
        let level = heard.energy_around((at(i) + at(i + 1)) / 2.0, (at(1)).max(1000.0));
        let marked = leaves.is_some_and(|l| (at(i)..at(i + 1)).contains(&l));
        let color = if marked { ACCENT } else { Color::WHITE.with_alpha(if at(i) <= position { 0.85 } else { 0.22 }) };
        wave = wave.child(div().w(3.0).h(if marked { 44.0 } else { 4.0 + 36.0 * level.powi(2) }).radius(1.5).bg(color));
    }
    wave
}

fn facts(heard: Option<&Arc<Heard>>) -> String {
    let Some(h) = heard else { return String::new() };
    let tempo = h.bpm.filter(|_| h.steady()).map(|b| format!("{b:.0} BPM"));
    [tempo, h.key_name().filter(|_| h.key_sure > 0.3)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn song_line<'a>(shell: &mut Shell, scale: f32, song: &SongItem, small: String, size: f32) -> El<'a> {
    let art = match shell.covers(scale).get(&song.thumbnail, size, size) {
        Some(picture) => image(picture).size(size, size).radius(cover_corner(size * 0.2)),
        None => div().size(size, size).radius(cover_corner(size * 0.2)).bg(TILE),
    };
    row().w_full().gap(12.0).align_center().child(art).child(
        col().grow(1.0).min_w(0.0).gap(2.0)
            .child(text_raw(song.title.clone(), bold(size * 0.28, TEXT).lines(1)))
            .child(text_raw(song.artist_names(), font(12.5, TEXT_SECONDARY).lines(1)))
            .child_if(!small.is_empty(), || text_raw(small, font(12.0, TEXT_TERTIARY).lines(1))),
    )
}

fn decks<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, width: f32) -> (El<'a>, f32) {
    let ready = shell.current.as_ref().is_some_and(|s| shell.dj.of(&s.id).is_some()) && shell.dj.shelf.keys().any(|id| shell.dj.of(id).is_some());
    for (name, urge) in [("dj-drop", Urge::Drop), ("dj-next", Urge::Next)] {
        if ui.clicked(id(name)) && !shell.dj_urge(urge) {
            shell.toast("Still getting the next song ready.".into());
        }
    }
    if ui.clicked(id("dj-build")) {
        shell.dj_build_up();
    }
    if ui.clicked(id("dj-keep")) {
        shell.dj_keep();
    }
    if ui.clicked(id("dj-save")) {
        let set = shell.dj.set.clone();
        super::playlist_form::open_new(shell, set);
        shell.dj.open = false;
    }
    if ui.clicked(id("dj-stop")) {
        shell.stop_dj();
        shell.toast("The DJ stopped. The song plays on.".into());
        return (col(), 520.0);
    }
    if ui.clicked(id("dj-fire")) {
        shell.dj_fire();
    }
    let look = TextFieldOpts { placeholder: "Ask for a song", max_len: 100, height: 44.0, radius: 14.0, ..TextFieldOpts::default() };
    let (field, _, entered) = text_field(ui, id("dj-ask"), &mut shell.dj.ask, look);
    if entered || ui.clicked(id("dj-ask-go")) {
        ui.blur();
        shell.dj_ask();
    }
    let Some(current) = shell.current.clone() else { return (col(), 300.0) };
    let position = shell.player.position() * 1000.0;
    let heard = shell.dj.of(&current.id).cloned();
    let next = shell.dj.next.as_ref().map(|n| (n.id.clone(), n.mix.clone()));
    let mixing = shell.player.mixing();
    let leaves = next.as_ref().map(|(_, m)| m.swap_at());
    let mut body = col().gap(14.0);
    let small = facts(heard.as_ref());
    body = body.child(song_line(shell, scale, &current, small, 60.0));
    body = body.child(match &heard {
        Some(h) => wave(h, position, leaves, width),
        None => row().w_full().h(44.0).align_center().child(text("Listening to this song…", font(12.5, TEXT_TERTIARY))),
    });

    let coming = next.and_then(|(next, mix)| shell.queue.iter().find(|s| s.id == next).cloned().map(|s| (s, mix)));
    let status = match &coming {
        Some((_, mix)) => {
            let left = ((mix.out_start - position) / 1000.0).max(0.0);
            let when = if left < 1.0 { crate::i18n::tr("Mixing in now".into()).to_string() } else { format!("{} {}:{:02}", crate::i18n::tr("Mixing in".into()), left as u32 / 60, left as u32 % 60) };
            format!("{when} · {}", crate::i18n::tr(mix.mv.name().into()))
        }
        None if shell.dj_done() => crate::i18n::tr("Last song of the set".into()).to_string(),
        None if mixing => crate::i18n::tr("Mixing".into()).to_string(),
        None => crate::i18n::tr("Choosing the next song…".into()).to_string(),
    };
    let mut up = col().w_full().p(12.0).gap(10.0).radius(16.0).bg(TILE).child(text_raw(status, bold(12.5, TEXT_SECONDARY)));
    if let Some((song, _)) = &coming {
        let small = facts(shell.dj.of(&song.id));
        up = up.child(song_line(shell, scale, song, small, 48.0));
    }
    let hand = shell.dj.in_hand();
    if hand > 0 {
        let whole = if hand == 1 { crate::i18n::tr("1 song ready, even if the internet drops".into()).to_string() } else { format!("{hand} {}", crate::i18n::tr("songs ready, even if the internet drops".into())) };
        up = up.child(text_raw(whole, font(12.0, TEXT_TERTIARY)));
    }
    if shell.dj.last_mix.as_ref().is_some_and(|(_, at)| !mixing && shell.dj.played - at < FIRE) {
        up = up.child(row().child(action_pill(ui, id("dj-fire"), "That mix was fire", false, true)));
    }
    body = body.child(up).child(energy(shell, ui));
    body = body
        .child(row().w_full().gap(10.0).child(big_button(ui, id("dj-drop"), "Drop", true, ready)).child(big_button(ui, id("dj-build"), "Build up", false, heard.as_ref().is_some_and(|h| h.steady()))))
        .child(row().w_full().gap(10.0).child(big_button(ui, id("dj-next"), "Next", false, ready)).child(big_button(ui, id("dj-keep"), "Keep this", false, true)))
        .child(row().w_full().gap(10.0).align_center().child(div().grow(1.0).min_w(0.0).child(field)).child(row().w(92.0).child(big_button(ui, id("dj-ask-go"), if shell.dj.asking { "Finding…" } else { "Ask" }, false, true).h(44.0).radius(22.0))))
        .child(row().w_full().gap(8.0).align_center().child(action_pill(ui, id("dj-save"), "Save this set", false, false)).child(div().grow(1.0)).child(action_pill(ui, id("dj-stop"), "Stop the DJ", true, false)))
        .child(choices(shell, ui));
    (body, 1082.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::StreamMeta;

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
        assert!(shell.dj.on() && run(&mut shell, 40.0, &|s| s.dj.next.is_some()), "nothing was planned: heard {:?}", shell.dj.heard.keys());
        // it's asked for three times before it's given up on
        assert!(run(&mut shell, 40.0, &|s| !s.queue.iter().any(|s| s.title == "Song 7")), "{:?}", shell.dj.trouble);
        let first = shell.current.clone().unwrap().id;
        println!("first {first}, then {:?}", shell.dj.next.as_ref().map(|n| (&n.id, n.mix.mv, n.mix.length)));

        for (urge, within) in [(Urge::Drop, 14.0), (Urge::Next, 40.0), (Urge::Drop, 14.0)] {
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
        set_pref(&mut shell.settings, &["dj", "energy"], json!(1.0));
        if std::env::var("MOCHY_PEAK").is_ok() {
            // drawn at full from start to end, so everything saved for the top of a night comes now
            set_pref(&mut shell.settings, &["dj", "night"], json!(vec![1.0; plan::NIGHT.len()]));
        }
        shell.dj_with((0..files.len()).map(song).collect());
        let started = Instant::now();
        let secs: u64 = std::env::var("MOCHY_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(540);
        let (mut on, mut mixes) = (String::new(), 0);
        let mut worst = Duration::ZERO;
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
            let now = shell.current.as_ref().map(|s| s.title.clone()).unwrap_or_default();
            if now != on {
                println!("{:>4}s now {now} by {:?}", started.elapsed().as_secs(), shell.dj.moves.last());
                (on, mixes) = (now, mixes + 1);
            }
            assert!(shell.dj.on());
            std::thread::sleep(Duration::from_millis(10));
        }
        // what it would slip in with all the time in the world, at the top of the night
        let (mix, next) = (0..3000).find_map(|_| {
            shell.pump(&gpu, &mut renderer);
            shell.tick_playback(started.elapsed().as_secs_f32());
            std::thread::sleep(Duration::from_millis(10));
            shell.dj.next.as_ref().filter(|n| n.mix.length > 24.0 && n.mix.matched && n.mix.hands.is_some()).map(|n| (n.mix.clone(), n.id.clone()))
        }).unwrap_or_else(|| panic!("no long hand-over to look at"));
        let heard = shell.dj.of(&next).unwrap().clone();
        for set in [4, 5] {
            shell.dj.set.resize(set, song(0));
            println!("at song {set}: {:?}", shell.dj_borrow(&next, &heard, &mix, -1e6).iter().map(|(b, l, e)| (e.kind, e.at as u32 / 1000, l.map(|l| l as i32), b.len() / 1000)).collect::<Vec<_>>());
        }
        println!("{} hand-overs, the longest the screen ever waited {worst:?}, pace {:.2}", mixes - 1, crate::dj::split::pace());
        assert!(mixes > (secs / 120) as usize);
    }
}
