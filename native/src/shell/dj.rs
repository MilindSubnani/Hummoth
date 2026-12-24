// hummoth dj: songs from the queue, the library or youtube music loaded a few ahead, heard, put in the best order and mixed into one set, with a slider and four buttons to steer it

use super::playback::REPEAT_OFF;
use super::settings::{action_pill, toggle_row};
use super::settings_prefs::{blur_enabled, high_quality_stream, pref_bool, pref_f32, set_pref};
use super::sheet::{panel, scrim, TILE, TILE_LIT};
use super::Shell;
use crate::audio::stream::StreamBuffer;
use crate::backend::{CollectionId, Playable, LOCAL_LIKED_ID};
use crate::dj::hear::Heard;
use crate::dj::moves::Move;
use crate::dj::plan::{self, Mix, Urge, Wish};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, cover_corner, font, ACCENT, ACCENT_INK, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{hover, slider, text_field, TextFieldOpts};
use mochy_core::youtube::models::SongItem;
use serde_json::json;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

// songs loaded and heard ahead of the playing one, so there's a choice of what follows
const AHEAD: usize = 8;
// the queue keeps this many to come, filled with similar songs
pub(super) const QUEUE_AHEAD: usize = 10;
const LOADING: usize = 3;
// the speaker is half a second behind the decoder, and the plan takes a moment
const SOONEST: f64 = 1300.0;
// a plan has to be made this long before the hand-over, for a long blend and a tempo eased toward it unheard, and this long at the very latest
const LAST_CALL: f64 = 55_000.0;
const VERY_LAST_CALL: f64 = 25_000.0;
// set lengths in minutes, 0 plays on until it's stopped
const LENGTHS: [u32; 4] = [30, 60, 120, 0];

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
                self.listen(id, song.buffer.clone());
                self.shelf.insert(id.into(), song.clone());
            }
            Err(_) => {
                self.heard.insert(id.into(), None);
            }
        }
        true
    }

    fn listen(&mut self, id: &str, buffer: Arc<StreamBuffer>) {
        if self.heard.contains_key(id) || self.listening.iter().any(|(l, _)| l == id) {
            return;
        }
        let (tell, heard) = channel();
        std::thread::spawn(move || drop(tell.send(crate::audio::listen(buffer))));
        self.listening.push((id.into(), heard));
    }

    fn collect(&mut self) {
        let heard = &mut self.heard;
        self.listening.retain(|(id, news)| match news.try_recv() {
            Ok(found) => {
                heard.insert(id.clone(), found.map(Arc::new));
                false
            }
            Err(TryRecvError::Disconnected) => {
                heard.insert(id.clone(), None);
                false
            }
            Err(TryRecvError::Empty) => true,
        });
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

    fn dj_minutes(&self) -> u32 {
        pref_f32(&self.settings, &["dj", "minutes"], 60.0) as u32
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
        self.dj = Dj { open: self.dj.open, on: true, heard, ..Dj::default() };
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
        self.dj.planning = None;
        if !self.player.mixing() {
            self.player.unqueue();
            self.play.queued_id = None;
            self.queued_stream_meta = None;
        }
    }

    pub(super) fn dj_found(&mut self, result: Result<Vec<SongItem>, String>) {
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
        self.dj_rethink();
        self.toast("Staying with this one a little longer.".into());
    }

    fn dj_build_up(&mut self) {
        let position = self.player.position() * 1000.0;
        let Some((at, beat)) = self.current.as_ref().and_then(|s| self.dj.of(&s.id)).filter(|h| h.steady()).and_then(|h| {
            let bar = h.bar_starts().into_iter().find(|b| *b > position + SOONEST)?;
            let grid = h.grid(bar)?;
            Some((grid.snap(bar), grid.period))
        }) else {
            return self.toast("This song has no steady beat to build on.".into());
        };
        if self.dj_locked() || self.dj.hold > position {
            return;
        }
        self.dj_rethink();
        self.dj.hold = at + beat * 24.0;
        self.player.build_up(at, beat);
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
        self.dj.collect();
        if self.dj.song.as_ref() != Some(&current.id) {
            // a new song is on, by the plan or by hand
            let planned = self.dj.next.take().filter(|n| n.id == current.id);
            self.dj.landed = planned.as_ref().map_or(self.player.position() * 1000.0, |n| n.mix.in_cue);
            if let Some(n) = planned {
                self.dj.moves.push(n.mix.mv);
            }
            self.dj.song = Some(current.id.clone());
            (self.dj.keep, self.dj.hold, self.dj.urge, self.dj.planning) = (0.0, 0.0, None, None);
            self.dj.shelf.remove(&current.id);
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
            if self.dj.asked.len() < LOADING && !self.dj.shelf.contains_key(&song.id) && !self.dj.asked.contains(&song.id) {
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
        self.dj_think(&current, &ahead, position);
    }

    // where this song may hand over, given how long it has been on and what was asked for
    fn dj_wish(&self, out: &Heard, position: f64) -> Wish {
        let (wild, parts) = (self.dj_wild(), self.dj_parts());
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
        // whatever was wanted, it has to be still to come and before the song is over
        let from = from.max(soonest + 2.0 * beat).min((ends - 8000.0).max(soonest));
        let to = to.max(from + 16.0 * beat).min(ends.max(from));
        Wish { earliest: soonest, swap: (from, to), parts, wild, tricks: self.dj_tricks(), urge: self.dj.urge, recent: self.dj.moves.clone() }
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
        let hurry = self.dj.urge.is_some() || left < VERY_LAST_CALL || left < LAST_CALL && (keeps || ready.iter().any(|(_, _, h)| plan::locks(&out, h)));
        if !hurry && if keeps { ready[0].0 != 0 } else { ready.len() < ahead.len() } {
            return;
        }
        let minutes = self.dj_minutes();
        // without an end the night comes in waves of three quarters of an hour
        let through = if minutes == 0 { (self.dj.played / 2700.0).fract() } else { self.dj.played / (minutes as f32 * 60.0) };
        let energy = plan::arc(through, wish.wild);
        let artist = |s: &SongItem| s.artists.first().map(|a| a.name.to_lowercase());
        let ours = artist(current);
        let options: Vec<(String, Arc<Heard>, f32)> = ready
            .into_iter()
            .take(if keeps { 1 } else { AHEAD })
            .map(|(i, s, h)| (s.id.clone(), h, -0.05 * i as f32 - if ours.is_some() && artist(s) == ours { 0.3 } else { 0.0 }))
            .collect();
        let (tell, choice) = channel();
        std::thread::spawn(move || {
            let best = options.into_iter().map(|(id, h, extra)| (plan::follows(&out, &h, energy, wish.tricks) + extra, id, h)).max_by(|a, b| a.0.total_cmp(&b.0));
            let _ = tell.send(best.map(|(_, id, h)| (id, plan::plan(&out, &h, &wish))));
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
        // the two are brought level where they meet
        let level = self.dj.song.as_ref().and_then(|s| self.dj.of(s)).map_or(0.0, |ours| ours.level_around(mix.swap_at(), 12_000.0) - heard.level_around(mix.in_cue + 3000.0, 12_000.0));
        self.player.queue_mix(song.buffer, duration, loudness, mix.clone(), plan::tone(&heard), level);
        self.play.queued_id = Some(id.clone());
        self.dj.next = Some(Next { id, mix });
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
        self.dj.song = Some(now.id.clone());
        self.dj.shelf.insert(next.id.clone(), Playable { buffer: StreamBuffer::new(), duration: None, loudness_db: None, meta: Default::default() });
        self.dj.next = Some(Next { id: next.id.clone(), mix: Mix { mv: Move::Seamless, length: 32.0, swap: 16.0, quick: true, out_start: 78_000.0, out_beat: 484.0, in_cue: 30_000.0, in_beat: 476.0, matched: true, part: 0.0, out_speed: 1.0, shift: 0 } });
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
    let (width, tall) = (WIDTH.min(w - 24.0), h - 32.0);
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
    let height = height.min(tall);
    let rect = Rect::new((w - width) * 0.5, (h - height) * 0.5, width, height);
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
    let mut body = col().w_full().gap(10.0).child(lengths);
    for (i, (name, title, on)) in [("bestParts", "Play only the best parts", shell.dj_parts()), ("tricks", "Big DJ moves between songs", shell.dj_tricks()), ("keepOrder", "Keep my order", shell.dj_keeps_order())].into_iter().enumerate() {
        let (el, flipped) = toggle_row(ui, id_at("dj-toggle", i), None, title, on);
        if flipped {
            save(shell, name, json!(!on));
            if shell.dj.on && !shell.dj_locked() {
                shell.dj_rethink();
            }
        }
        body = body.child(el);
    }
    body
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
    (body, if shell.phone { 552.0 } else { 508.0 } + rows * 44.0)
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
    body = body.child(up).child(energy(shell, ui));
    body = body
        .child(row().w_full().gap(10.0).child(big_button(ui, id("dj-drop"), "Drop", true, ready)).child(big_button(ui, id("dj-build"), "Build up", false, heard.as_ref().is_some_and(|h| h.steady()))))
        .child(row().w_full().gap(10.0).child(big_button(ui, id("dj-next"), "Next", false, ready)).child(big_button(ui, id("dj-keep"), "Keep this", false, true)))
        .child(row().w_full().gap(8.0).align_center().child(action_pill(ui, id("dj-save"), "Save this set", false, false)).child(div().grow(1.0)).child(action_pill(ui, id("dj-stop"), "Stop the DJ", true, false)))
        .child(choices(shell, ui));
    (body, 760.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::StreamMeta;
    use std::time::{Duration, Instant};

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
                    let result = if at == 7 { Err("gone".into()) } else { Ok(Playable { buffer, duration: None, loudness_db: None, meta: StreamMeta::default() }) };
                    shell.accept_stream(name, None, result);
                }
                shell.pump(&gpu, &mut renderer);
                shell.tick_playback(started.elapsed().as_secs_f32());
                std::thread::sleep(Duration::from_millis(10));
            }
            done(shell)
        };
        let song = |n: usize| -> SongItem { serde_json::from_value(json!({ "id": format!("{n}aaaaaaaaaa"), "title": format!("Song {n}"), "artists": [], "duration": 60, "thumbnail": "" })).unwrap() };
        // song 7 never loads, so the set has to go round it
        shell.dj_with([0, 7, 1, 2, 3, 4, 5].map(song).to_vec());
        assert!(shell.dj.on() && run(&mut shell, 40.0, &|s| s.dj.next.is_some()), "nothing was planned: heard {:?}", shell.dj.heard.keys());
        assert!(!shell.queue.iter().any(|s| s.title == "Song 7"));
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
        run(&mut shell, 60.0, &|s| s.dj.next.is_some() && !s.player.mixing());
        shell.dj_build_up();
        assert!(shell.dj.hold > 0.0);
        let position = shell.player.position();
        run(&mut shell, 12.0, &|_| false);
        assert!(shell.player.position() > position + 11.0 && shell.playing());
        // picking a song by hand and stopping both leave it playing on
        let at = shell.index + 1;
        shell.play_index(at);
        assert!(run(&mut shell, 10.0, &|s| s.player.position() > 0.5));
        shell.stop_dj();
        assert!(run(&mut shell, 3.0, &|s| s.player.position() > 2.0) && shell.playing() && !shell.dj.on());
    }
}
