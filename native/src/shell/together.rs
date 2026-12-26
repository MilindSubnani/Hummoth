// listen together: the room's sheet, and keeping this player in step with it, the host's player leading and everyone else's following the room's clock (the phone's Together.kt and TogetherPlayback.kt)

use super::settings::{action_pill, toggle_row};
use super::settings_prefs::{pref_str, set_pref};
use super::sheet::{centred, fit, panel, scrim, PAD, WIDTH};
use super::{moth, Shell};
use crate::backend::{RoomAsk, RoomWay};
use crate::gfx::{Align, Color, Rect, Scene, TextSystem};
use crate::theme::{bold, cover_corner, font, title, ACCENT, ACCENT_INK, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, image, paint, row, text, text_raw, El, Painter, Ui};
use crate::widgets::{bounce, go, heading, hover, icon_button, line, named, text_field, word_button, TextFieldOpts};
use mochy_core::together::{refusal, Event, Line};
use mochy_core::youtube::models::{AlbumRef, ArtistRef, SongItem};
use serde_json::{json, Value};
use std::sync::mpsc::Receiver;

// under this a guest's player is left alone, under the next it's eased along, and past that it jumps
const SETTLED: f64 = 0.05;
const JUMP: f64 = 0.75;
const MOST_NUDGE: f64 = 0.015;
const HEARTBEAT: f32 = 20.0;
const READY_WAIT: f32 = 5.5;
const HOST_WAIT: f32 = 7.5;

#[derive(Clone, Default)]
struct Member {
    id: String,
    name: String,
    host: bool,
    away: bool,
    seat: Option<usize>,
}

struct RoomNow {
    line: Line,
    heard: Receiver<Event>,
    code: String,
    local: bool,
    connected: bool,
    me: Option<String>,
    size: usize,
    seats: bool,
    members: Vec<Member>,
    suggestions: Vec<(String, String, SongItem)>,
    // what's playing, true at the room's moment `at`
    rev: i64,
    track: Option<Value>,
    position: f64,
    at: i64,
    playing: bool,
    waiting: bool,
    speed: f64,
    // the song this player should be on, and the moment its loading began, for the ready message
    ready_for: Option<(i64, f32)>,
    // a start still to come, in the room's milliseconds
    start_at: Option<i64>,
    // what the host last told the room
    told_song: Option<String>,
    told_next: Option<String>,
    beat: f32,
    held: Option<f32>,
    checked: f32,
    taken: Vec<String>,
}

#[derive(Default)]
pub(crate) struct TogetherUi {
    open: bool,
    busy: bool,
    online: bool,
    code: String,
    server: String,
    password: String,
    size: usize,
    seats: bool,
    trouble: Option<String>,
    room: Option<RoomNow>,
}

impl TogetherUi {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn in_room(&self) -> bool {
        self.room.is_some()
    }

    // someone else leads, so this player only follows
    pub fn following(&self) -> bool {
        self.room.as_ref().is_some_and(|r| r.connected && !r.hosting())
    }

    // where this person sits from far left to far right, for the 3d sound
    pub fn seat(&self) -> Option<f32> {
        let room = self.room.as_ref().filter(|r| r.seats && r.size > 1)?;
        let seat = room.members.iter().find(|m| Some(&m.id) == room.me.as_ref())?.seat?;
        Some(seat as f32 / (room.size - 1) as f32 * 1.56 - 0.78)
    }

    fn trouble(&mut self, words: String) {
        self.busy = false;
        self.trouble = Some(words);
    }
}

impl RoomNow {
    fn hosting(&self) -> bool {
        self.members.iter().any(|m| m.host && Some(&m.id) == self.me.as_ref())
    }

    fn listening(&self) -> usize {
        self.members.iter().filter(|m| !m.away).count()
    }

    // where the room's song is right now
    fn expected(&self) -> f64 {
        let since = self.line.server_now().filter(|_| self.playing && !self.waiting).map_or(0.0, |now| (now - self.at).max(0) as f64 / 1000.0 * self.speed);
        self.position + since
    }

    fn read_state(&mut self, state: &Value) {
        self.rev = state["rev"].as_i64().unwrap_or(self.rev);
        self.track = Some(state["track"].clone()).filter(|t| !t.is_null());
        self.position = state["positionMs"].as_f64().unwrap_or(0.0) / 1000.0;
        self.at = state["at"].as_i64().unwrap_or(0);
        self.playing = state["playing"] == true;
        self.waiting = state["waiting"] == true;
        self.speed = state["speed"].as_f64().unwrap_or(1.0);
    }

    fn read_members(&mut self, members: &Value) {
        let word = |m: &Value, key: &str| m[key].as_str().unwrap_or_default().to_string();
        self.members = members.as_array().map(Vec::as_slice).unwrap_or(&[]).iter().map(|m| Member { id: word(m, "id"), name: word(m, "name"), host: m["host"] == true, away: m["away"] == true, seat: m["seat"].as_u64().map(|s| s as usize) }).collect();
    }

    fn read_suggestions(&mut self, items: &Value) {
        self.suggestions = items.as_array().map(Vec::as_slice).unwrap_or(&[]).iter().filter_map(|s| Some((s["id"].as_str()?.into(), s["byName"].as_str().unwrap_or_default().into(), song_of(&s["track"])?))).collect();
    }
}

fn is_youtube_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

// a song as it travels between devices, enough to find it again
fn track_of(song: &SongItem) -> Value {
    let mut track = json!({ "title": song.title, "artists": song.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>() });
    if song.source.is_none() && is_youtube_id(&song.id) {
        track["yt"] = json!(song.id);
    }
    if let Some(album) = &song.album {
        track["album"] = json!(album.name);
    }
    if let Some(secs) = song.duration.filter(|d| *d > 0) {
        track["durationMs"] = json!(secs * 1000);
    }
    if song.thumbnail.starts_with("https://") {
        track["thumb"] = json!(song.thumbnail);
    }
    track
}

fn song_of(track: &Value) -> Option<SongItem> {
    Some(SongItem {
        id: track["yt"].as_str().filter(|id| is_youtube_id(id))?.into(),
        title: track["title"].as_str()?.into(),
        artists: track["artists"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().filter_map(|a| Some(ArtistRef { name: a.as_str()?.into(), id: None })).collect(),
        album: track["album"].as_str().map(|name| AlbumRef { name: name.into(), id: String::new() }),
        duration: track["durationMs"].as_i64().map(|ms| ms / 1000),
        thumbnail: track["thumb"].as_str().filter(|t| t.starts_with("https://")).unwrap_or_default().into(),
        explicit: false,
        music_video_type: None,
        source: None,
    })
}

impl Shell {
    pub(super) fn show_together(&mut self) {
        self.together.open = true;
        self.together.trouble = None;
        if self.together.size == 0 {
            self.together.size = 4;
        }
        if self.together.server.is_empty() {
            self.together.server = pref_str(&self.settings, &["together", "server"], "").into();
        }
    }

    pub(crate) fn accept_room(&mut self, result: Result<RoomWay, String>) {
        self.together.busy = false;
        let way = match result {
            Ok(way) => way,
            Err(trouble) => return self.together.trouble(trouble),
        };
        self.together.trouble = None;
        self.together.password.clear();
        self.together.room = Some(RoomNow {
            line: way.line,
            heard: way.heard,
            code: way.code,
            local: way.local,
            connected: false,
            me: None,
            size: 0,
            seats: false,
            members: Vec::new(),
            suggestions: Vec::new(),
            rev: 0,
            track: None,
            position: 0.0,
            at: 0,
            playing: false,
            waiting: false,
            speed: 1.0,
            ready_for: None,
            start_at: None,
            told_song: None,
            told_next: None,
            beat: 0.0,
            held: None,
            checked: 0.0,
            taken: Vec::new(),
        });
    }

    pub(super) fn leave_room(&mut self) {
        let Some(room) = self.together.room.take() else { return };
        room.line.send(json!({ "t": if room.hosting() { "end" } else { "leave" } }));
        self.after_room();
    }

    fn after_room(&mut self) {
        self.player.mute_transfer(false);
        self.player.set_playback_rate(self.together_speed());
        self.apply_settings();
    }

    // the name to go by in a room, the profile's or this device's
    fn settings_name(&self) -> String {
        let name = pref_str(&self.settings, &["profile", "name"], "").trim();
        if name.is_empty() { whoami::devicename().unwrap_or_else(|_| "Someone".into()) } else { name.into() }
    }

    fn together_speed(&self) -> f32 {
        super::settings_prefs::pref_f32(&self.settings, &["playback", "speed"], 1.0)
    }

    // true, with a word about it, when the room's host decides this
    pub(super) fn host_decides(&mut self) -> bool {
        let following = self.together.following();
        if following {
            self.toast("The host picks the music in this room. Choose a song to suggest it.".into());
        }
        following
    }

    // in someone else's room a song that's picked becomes a suggestion
    pub(super) fn suggested(&mut self, song: &SongItem) -> bool {
        if !self.together.following() {
            return false;
        }
        if song.source.is_some() || !is_youtube_id(&song.id) {
            self.toast("Only songs from YouTube Music can play in a room.".into());
        } else if let Some(room) = &self.together.room {
            room.line.send(json!({ "t": "suggest", "track": track_of(song) }));
            self.toast(format!("Suggested {} to the host.", song.title));
        }
        true
    }

    // what the room said since last time, then this player brought in line with it
    pub(crate) fn tick_room(&mut self, now: f32) {
        while let Some(event) = self.together.room.as_ref().and_then(|r| r.heard.try_recv().ok()) {
            match event {
                Event::Said(said) => self.room_said(said, now),
                Event::Down => {
                    if let Some(room) = &mut self.together.room {
                        room.connected = false;
                    }
                }
                Event::Ended(why) => {
                    self.together.room = None;
                    self.after_room();
                    self.toast(refusal(&why));
                    return;
                }
            }
        }
        if self.together.room.as_ref().is_none_or(|r| !r.connected) {
            return;
        }
        // these move the song along by themselves, which would leave everyone else behind
        self.player.set_crossfade(0.0);
        self.player.set_skip_silence(false);
        self.say_ready(now);
        self.start_when_due(now);
        if self.together.following() {
            self.follow_room(now);
        } else {
            self.lead_room(now);
        }
    }

    fn room_said(&mut self, said: Value, now: f32) {
        let Some(room) = &mut self.together.room else { return };
        match said["t"].as_str().unwrap_or_default() {
            "welcome" => {
                let snap = &said["room"];
                room.connected = true;
                room.me = said["you"]["memberId"].as_str().map(str::to_string);
                room.size = snap["size"].as_u64().unwrap_or(2) as usize;
                room.seats = snap["roomBased"] == true;
                room.read_members(&snap["members"]);
                room.read_suggestions(&snap["suggestions"]);
                room.read_state(&snap["state"]);
                if room.hosting() {
                    // after a drop the room still knows the song, and only a new one is told again
                    room.told_song = room.track.as_ref().and_then(|t| t["yt"].as_str()).map(str::to_string);
                } else if room.waiting {
                    room.ready_for = Some((room.rev, now));
                }
                self.seat_changed();
            }
            "members" | "settings" => {
                let was_host = room.hosting();
                room.read_members(&said["members"]);
                if let Some(size) = said["size"].as_u64() {
                    room.size = size as usize;
                    room.seats = said["roomBased"] == true;
                }
                if room.hosting() && !was_host {
                    room.told_song = room.track.as_ref().and_then(|t| t["yt"].as_str()).map(str::to_string);
                    room.told_next = None;
                    self.player.set_playback_rate(self.together_speed());
                    self.toast("You're the host now.".into());
                }
                self.seat_changed();
            }
            "state" if said["state"]["rev"].as_i64().unwrap_or(0) >= room.rev => {
                room.read_state(&said["state"]);
                room.checked = 0.0;
            }
            "load" if said["rev"].as_i64().unwrap_or(0) >= room.rev => {
                room.rev = said["rev"].as_i64().unwrap_or(0);
                room.track = Some(said["track"].clone());
                room.position = said["positionMs"].as_f64().unwrap_or(0.0) / 1000.0;
                (room.playing, room.waiting, room.start_at) = (false, true, None);
                room.ready_for = Some((room.rev, now));
            }
            "start" if said["rev"].as_i64().unwrap_or(0) >= room.rev => {
                let at = said["atServerMs"].as_i64().unwrap_or(0);
                room.position = said["positionMs"].as_f64().unwrap_or(0.0) / 1000.0;
                (room.at, room.playing, room.waiting, room.start_at) = (at, true, false, Some(at));
            }
            "suggestions" => room.read_suggestions(&said["items"]),
            "error" => {
                let words = refusal(said["code"].as_str().unwrap_or_default());
                // an old revision just means two things crossed on the way
                if said["code"] != "old_rev" {
                    self.toast(words);
                }
            }
            _ => {}
        }
    }

    // sitting left or right moves this person inside the 3d sound
    fn seat_changed(&mut self) {
        let fx = super::sound::fx_settings(&self.settings);
        self.player.set_fx(self.seated(fx));
    }

    pub(super) fn seated(&self, mut fx: crate::audio::fx::FxSettings) -> crate::audio::fx::FxSettings {
        if let Some(seat) = self.together.seat() {
            fx.room.enabled = true;
            fx.room.listener[0] = seat;
        }
        fx
    }

    // the room waits for everyone's player to have the song, then starts it for all of them at once
    fn say_ready(&mut self, now: f32) {
        let current = self.current.as_ref().map(|s| s.id.clone());
        let loaded = self.player.has_song() && !self.player.buffering();
        let Some(room) = &mut self.together.room else { return };
        let Some((rev, since)) = room.ready_for else { return };
        let wanted = room.track.as_ref().and_then(|t| t["yt"].as_str());
        let here = loaded && (wanted.is_none() || current.as_deref() == wanted);
        if here || now - since > READY_WAIT {
            room.ready_for = None;
            room.line.send(json!({ "t": "ready", "rev": rev }));
        }
    }

    fn start_when_due(&mut self, now: f32) {
        let Some(room) = &mut self.together.room else { return };
        // a goodbye packet lost on the way can't leave the host paused forever
        if room.held.is_some_and(|since| now - since > HOST_WAIT) {
            room.held = None;
            self.player.set_paused(false);
        }
        let Some(at) = room.start_at else { return };
        if room.line.server_now().is_some_and(|server| server < at) {
            return;
        }
        room.start_at = None;
        let held = room.held.take().is_some();
        if room.hosting() {
            if held {
                self.player.set_paused(false);
                self.push_player_mirror(true);
            }
            return;
        }
        // the follow step right after this puts a late player where the others are
        room.checked = 0.0;
        self.player.set_paused(false);
        self.player.mute_transfer(false);
        self.push_player_mirror(true);
    }

    fn follow_room(&mut self, now: f32) {
        let Some(room) = &mut self.together.room else { return };
        if now - room.checked < 0.5 {
            return;
        }
        room.checked = now;
        let Some(track) = room.track.clone() else { return };
        let (expected, playing, waiting, speed) = (room.expected(), room.playing, room.waiting, room.speed);
        let to_start = room.start_at.is_some();
        let Some(song) = song_of(&track) else {
            if self.playing() {
                self.player.set_paused(true);
                self.toast("The host is playing a song this device can't find.".into());
            }
            return;
        };
        if self.current.as_ref().is_none_or(|c| c.id != song.id) {
            self.play.seek_on_load = (expected > 0.5).then(|| (song.id.clone(), expected));
            self.repeat = 0;
            self.play_list_here(vec![song], 0, None);
        }
        let hold = !playing || waiting || to_start;
        self.player.mute_transfer(hold);
        if self.player.paused() != hold {
            self.player.set_paused(hold);
            self.push_player_mirror(true);
        }
        if !self.player.has_song() || self.player.buffering() {
            return;
        }
        let length = self.player.duration();
        let target = if length > 0.0 { expected.min((length - 0.25).max(0.0)) } else { expected };
        let drift = target - self.player.position();
        let mut nudge = 1.0;
        if hold {
            if drift.abs() > 0.2 {
                self.seek_here(target);
            }
        } else if drift.abs() >= JUMP {
            self.seek_here(target);
        } else if drift.abs() >= SETTLED {
            nudge = 1.0 + drift.signum() * (drift.abs() / 20.0).min(MOST_NUDGE);
        }
        self.player.set_playback_rate((speed * nudge) as f32);
    }

    fn lead_room(&mut self, now: f32) {
        let song = self.current.clone();
        let (position, playing) = (self.player.position(), self.playing());
        let next = self.queue.get(self.index + 1).cloned();
        let speed = f64::from(self.player.playback_rate());
        let Some(room) = &mut self.together.room else { return };
        let Some(song) = song else { return };
        if room.told_song.as_ref() != Some(&song.id) {
            // a room that's just opened waits for play, so a paused song isn't started for everyone
            if room.track.is_none() && !playing {
                return;
            }
            room.told_song = Some(song.id.clone());
            let guests = room.listening() > 1;
            room.line.send(json!({ "t": "play", "positionMs": (position * 1000.0) as i64, "track": track_of(&song) }));
            // until the room answers, what it said about the last song is stale
            (room.waiting, room.start_at, room.beat) = (true, None, now);
            if guests {
                room.held = Some(now);
                self.player.set_paused(true);
                if song.source.is_some() {
                    self.toast("The others can't hear this one. Only songs from YouTube Music play in a room.".into());
                }
            }
            return;
        }
        let next = next.filter(|n| n.source.is_none()).map(|n| (n.id.clone(), track_of(&n)));
        if let Some((id, track)) = next.filter(|(id, _)| room.told_next.as_ref() != Some(id)) {
            room.told_next = Some(id);
            room.line.send(json!({ "t": "next", "track": track }));
        }
        if !room.waiting && room.start_at.is_none() && room.held.is_none() {
            let moved = (room.expected() - position).abs() > 0.6;
            let beat = playing && now - room.beat > HEARTBEAT;
            // a moment between two looks, so dragging along the song isn't a message for every pixel
            if (room.playing != playing || moved || beat || (room.speed - speed).abs() > 0.01) && now - room.beat > 0.4 {
                room.beat = now;
                room.line.send(json!({ "t": "state", "rev": room.rev, "positionMs": (position * 1000.0) as i64, "playing": playing, "speed": speed }));
            }
        }
        // what guests suggested goes up next, and off the room's list
        let fresh: Vec<(String, SongItem)> = room.suggestions.iter().filter(|(id, ..)| !room.taken.contains(id)).map(|(id, _, song)| (id.clone(), song.clone())).collect();
        for (id, song) in fresh.into_iter().rev() {
            if let Some(room) = &mut self.together.room {
                room.line.send(json!({ "t": "unsuggest", "id": id }));
                room.taken.push(id);
            }
            self.toast(format!("Someone suggested {}. It plays next.", song.title));
            self.play_next(song);
        }
    }
}

fn note<'a>(words: &'static str) -> El<'a> {
    text(words, font(16.0, TEXT_SECONDARY)).w_full().no_shrink()
}

// a room with a few people in it, for a picture of the sheet
pub(super) fn sample(shell: &mut Shell) {
    let (tell, heard) = std::sync::mpsc::channel();
    std::mem::forget(tell);
    shell.accept_room(Ok(RoomWay { line: Line::silent(), heard, code: "482913".into(), local: true }));
    let song = shell.queue.get(shell.index + 1).cloned();
    let Some(room) = &mut shell.together.room else { return };
    (room.connected, room.size, room.seats, room.me) = (true, 5, true, Some("a".into()));
    let who = |id: &str, name: &str, seat| Member { id: id.into(), name: name.into(), host: id == "a", away: false, seat };
    room.members = vec![who("a", "Milind", Some(2)), who("b", "Asha", Some(1)), who("c", "Dev", Some(4)), who("d", "Zoya", None)];
    room.suggestions = song.map(|s| ("x".into(), "Zoya".into(), s)).into_iter().collect();
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let showing = shell.together.open;
    let open = ui.flag(id("together"), showing, if showing { 0.32 } else { 0.22 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("tg-scrim")) || ui.clicked(id("tg-close")) {
        shell.together.open = false;
        ui.blur();
    }
    let scale = scene.scale();
    let code = shell.together.room.as_ref().map(|r| r.code.clone());
    let body = if code.is_some() { inside(shell, ui, scale) } else { door(shell, ui) };
    scrim(ui, scene, text_system, id("tg-scrim"), open, w, h);
    let name = code.map_or(crate::i18n::tr_str("Listen together").to_string(), |code| crate::i18n::tr(format!("Room {code}").into()).into_owned());
    let head = row().h(44.0).justify_between().no_shrink().margin(-8.0, -10.0, 0.0, 0.0).child(text_raw(name, title(19.0, TEXT))).child(icon_button(ui, id("tg-close"), "close", (20.0, 20.0), 44.0, 1.0));
    let tall = fit(ui, id("tg-inside"), open, 560.0) + PAD * 2.0;
    let rect = centred(shell, ui, w, h, WIDTH, tall);
    let inside = col().id(id("tg-inside")).w_full().no_shrink().gap(12.0).child(head).child(body);
    let body = col().scroll_y(id("tg-body")).no_scrollbar().w_full().grow(1.0).min_h(0.0).child(inside);
    ui.render(scene, text_system, panel(shell, id("tg-panel"), open, rect, PAD).child(body), rect);
}

// the same record in two places with the song running between them
fn pair<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let cover = super::sound::cover(shell, 92.0);
    let moving = shell.playing();
    if moving {
        ui.keep_moving();
    }
    let (time, turn) = (if moving { ui.time() } else { 0.0 }, moth::turned(shell));
    paint(move |p: &mut Painter<'_>, r: Rect| {
        let look = moth::colours(p.scene);
        let (a, b, y) = (r.x + r.w * 0.24, r.x + r.w * 0.76, r.y + r.h * 0.5);
        let points: Vec<(f32, f32)> = (0..=80)
            .map(|k| {
                let u = k as f32 / 80.0;
                (a + 48.0 + (b - a - 96.0) * u, y + (std::f32::consts::PI * u).sin() * (u * 22.0 - time * 6.0).sin() * 9.0)
            })
            .collect();
        p.scene.path(&points, 2.0, look.figure);
        for x in [a, b] {
            moth::disc(p.scene, &[cover.map(|c| (c, 1.0))], (x, y), 44.0, turn);
        }
    })
    .w_full()
    .h(118.0)
    .no_shrink()
}

// making a room or finding one
fn door<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let picture = pair(shell, ui);
    let t = &mut shell.together;
    let online = t.online;
    let mut tabs = row().w_full().gap(20.0).no_shrink();
    for (i, name) in ["On this Wi-Fi", "Over the internet"].into_iter().enumerate() {
        let me = id_at("tg-where", i);
        if ui.clicked(me) {
            t.online = i == 1;
            t.trouble = None;
        }
        tabs = tabs.child(word_button(ui, me, name, (i == 1) == online));
    }
    let look = |placeholder| TextFieldOpts { placeholder, max_len: 200, ..TextFieldOpts::default() };
    let mut body = col().w_full().no_shrink().gap(10.0).child(note("The same song, at the same second, in different rooms.")).child(picture).child(tabs);
    if online {
        let (server, ..) = text_field(ui, id("tg-server"), &mut t.server, look("Ask whoever set it up"));
        let (password, ..) = text_field(ui, id("tg-pass"), &mut t.password, TextFieldOpts { secret: true, ..look("If it has one") });
        body = body
            .child(note("Rooms over the internet need a server. Anyone can run one for free: search GitHub for mochy-server. Everyone uses the same address."))
            .child(named("Room server address", server).margin(8.0, 0.0, 0.0, 0.0))
            .child(named("Password", password).margin(8.0, 0.0, 0.0, 0.0));
    } else {
        body = body.child(note("Everyone has to be on the same Wi-Fi. Phones with Mochy Music can join too."));
    }
    let mut picked = None;
    let mut sizes = row().gap(20.0);
    for size in 2..=6usize {
        let me = id_at("tg-size", size);
        if ui.clicked(me) {
            picked = Some(size);
        }
        sizes = sizes.child(word_button(ui, me, format!("{size}"), t.size == size));
    }
    t.size = picked.unwrap_or(t.size);
    let people = col().w_full().no_shrink().child(row().w_full().h(56.0).justify_between().child(text("People", bold(16.0, TEXT))).child(sizes)).child(line());
    let (seats, flipped) = toggle_row(ui, id("tg-seats"), None, "Seats with 3D sound", t.seats);
    if flipped {
        t.seats = !t.seats;
    }
    let (code, _, entered) = text_field(ui, id("tg-code"), &mut t.code, TextFieldOpts { digits_only: true, max_len: 6, ..look("Six numbers") });
    let ready = !t.busy && (!online || !t.server.trim().is_empty());
    let make = ui.clicked(id("tg-make"));
    let join = (entered || ui.clicked(id("tg-join"))) && t.code.trim().len() == 6;
    let ask = if !ready || !(make || join) {
        None
    } else {
        let password = Some(t.password.clone()).filter(|p| !p.is_empty());
        Some(match (online, make) {
            (false, true) => RoomAsk::Host { size: t.size, seats: t.seats },
            (false, false) => RoomAsk::Find(t.code.clone()),
            (true, true) => RoomAsk::Make { server: t.server.clone(), size: t.size, seats: t.seats, password },
            (true, false) => RoomAsk::Join { server: t.server.clone(), code: t.code.clone(), password },
        })
    };
    let busy = t.busy || ask.is_some();
    body = body
        .child(people)
        .child(seats)
        .child(go(ui, id("tg-make"), if busy { "One moment…" } else { "Start a room" }, true).w_full().margin(8.0, 0.0, 0.0, 0.0))
        .child(row().w_full().gap(12.0).align_end().no_shrink().child(named("Or join with a code", code).w(0.0).grow(1.0)).child(action_pill(ui, id("tg-join"), "Join", false, false)));
    if let Some(trouble) = &t.trouble {
        body = body.child(text(crate::i18n::tr(trouble.clone().into()).into_owned(), font(15.0, Color::hex(0xff8a80))).w_full());
    }
    if let Some(ask) = ask {
        t.busy = true;
        t.trouble = None;
        ui.blur();
        let name = shell.settings_name();
        if online {
            let server = shell.together.server.trim().to_string();
            set_pref(&mut shell.settings, &["together", "server"], json!(server));
            shell.backend.update_settings(shell.settings.clone());
        }
        shell.backend.room(ask, name);
    }
    body
}

const STAGE_H: f32 = 330.0;

// where a seat stands under the stage, left to right the way it sounds, in two rows so names have room
fn seat_at(seat: usize, size: usize) -> (f32, f32) {
    let across = if size > 1 { seat as f32 / (size - 1) as f32 } else { 0.5 };
    (0.12 + 0.76 * across, if seat % 2 == 0 { 0.62 } else { 0.84 })
}

// the room itself: the record up on its stage, sound coming off it, and everyone in their seat
fn stage<'a>(shell: &mut Shell, ui: &mut Ui, chairs: Vec<Option<String>>, mine: Option<usize>) -> El<'a> {
    let me = id("tg-stage");
    let wide = ui.rect(me).map_or(if shell.phone { 345.0 } else { 412.0 }, |r| r.w);
    let cover = super::sound::cover(shell, 92.0);
    let moving = shell.playing();
    if moving {
        ui.keep_moving();
    }
    let (time, turn) = (if moving { ui.time() } else { 0.0 }, moth::turned(shell));
    let size = chairs.len();
    let sitting = mine.map(|seat| seat_at(seat, size));
    let picture = paint(move |p: &mut Painter<'_>, r: Rect| {
        let look = moth::colours(p.scene);
        let (cx, cy) = (r.x + r.w * 0.5, r.y + 58.0);
        p.scene.push_clip(r, 0.0);
        for k in 0..7 {
            let q = (time * 0.12 + k as f32 / 7.0).fract();
            p.scene.arc((cx, cy), 58.0 + q * 250.0, std::f32::consts::FRAC_PI_2, 1.2, 1.3, look.figure.with_alpha(0.5 * (1.0 - q)));
        }
        if let Some((x, y)) = sitting {
            let (tx, ty) = (r.x + x * r.w, r.y + y * r.h - 30.0);
            let far = (tx - cx).hypot(ty - cy).max(1.0);
            let mut at = 54.0;
            while at < far {
                let (x, y) = (cx + (tx - cx) * at / far, cy + (ty - cy) * at / far);
                p.scene.fill(Rect::new(x - 1.2, y - 1.2, 2.4, 2.4), 1.2, look.ink);
                at += 8.0;
            }
        }
        moth::disc(p.scene, &[cover.map(|c| (c, 1.0))], (cx, cy), 46.0, turn);
        p.scene.pop_clip();
    });
    let mut stage = div().id(me).w_full().h(STAGE_H).no_shrink().child(picture.absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    for (seat, who) in chairs.into_iter().enumerate() {
        let (x, y) = seat_at(seat, size);
        let me = id_at("tg-seat", seat);
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.06, 0.93);
        let here = mine == Some(seat);
        let on = ui.flag(crate::ui::sub(me, 3), here, 0.3);
        let taken = who.is_some();
        let letter = who.as_ref().and_then(|n| n.chars().next()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        let chair = row().size(46.0, 46.0).radius(23.0).center().no_shrink()
            .bg(LIFT.with_alpha(if taken { LIFT.a + 0.08 } else { 0.08 * lit }).lerp(ACCENT, on))
            .stroke(1.0, LINE.with_alpha(if taken { 0.0 } else { LINE.a + 0.2 * lit }))
            .child(text_raw(letter, title(17.0, if on > 0.5 { ACCENT_INK } else { TEXT })));
        let name = if here { crate::i18n::tr_str("You").to_string() } else { who.unwrap_or_default() };
        stage = stage.child(
            col().id(me).absolute(Some(y * STAGE_H - 23.0), None, None, Some(x * wide - 40.0)).w(80.0).h(70.0).gap(3.0).align_center().scale(press)
                .child(chair)
                .child(text_raw(name, bold(14.0, TEXT).lines(1).align(Align::Center)).w_full()),
        );
    }
    stage
}

// the room's code, who's here, and what they'd like to hear
fn inside<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32) -> El<'a> {
    if ui.clicked(id("tg-leave")) {
        shell.leave_room();
        return col();
    }
    if ui.clicked(id("tg-copy")) {
        if let Some(room) = &shell.together.room {
            let copied = crate::system::copy_text(room.code.clone());
            shell.toast(if copied { "Copied the code." } else { "Couldn't copy the code." }.into());
        }
    }
    let Some(room) = &shell.together.room else { return col() };
    let hosting = room.hosting();
    for (i, member) in room.members.iter().enumerate() {
        if hosting && ui.clicked(id_at("tg-kick", i)) {
            room.line.send(json!({ "t": "kick", "memberId": member.id }));
        }
        if hosting && ui.clicked(id_at("tg-host", i)) {
            room.line.send(json!({ "t": "transfer", "memberId": member.id }));
        }
    }
    let mine = room.members.iter().find(|m| Some(&m.id) == room.me.as_ref()).and_then(|m| m.seat);
    for seat in 0..room.size {
        if ui.clicked(id_at("tg-seat", seat)) {
            room.line.send(json!({ "t": "seat", "index": (mine != Some(seat)).then_some(seat) }));
        }
    }

    let state = match (room.connected, room.local) {
        (false, _) => "Connecting…",
        (true, true) => "Anyone on this Wi-Fi can join with this code.",
        (true, false) => "Anyone on the same server can join with this code.",
    };
    let (members, me, seated) = (room.members.clone(), room.me.clone(), room.seats);
    let chairs: Vec<Option<String>> = (0..room.size).map(|seat| room.members.iter().find(|m| m.seat == Some(seat)).map(|m| m.name.clone())).collect();
    let waiting: Vec<(String, SongItem)> = room.suggestions.iter().map(|(_, by, song)| (by.clone(), song.clone())).collect();

    let mut body = col().w_full().no_shrink().gap(8.0).child(note(state));
    if seated {
        body = body.child(note("Tap a free seat to move. The sound follows.").margin(-8.0, 0.0, 0.0, 0.0)).child(stage(shell, ui, chairs, mine));
    } else {
        body = body.child(pair(shell, ui));
    }
    for (i, member) in members.iter().enumerate() {
        let you = Some(&member.id) == me.as_ref();
        let role = if member.away { "Away" } else if member.host { "Host" } else if you { "You" } else { "" };
        let mut person = row().w_full().h(60.0).gap(10.0).opacity(if member.away { 0.5 } else { 1.0 })
            .child(text_raw(member.name.clone(), bold(16.0, TEXT).lines(1)).grow(1.0).min_w(0.0))
            .child_if(!role.is_empty(), || text(role, font(15.0, TEXT_SECONDARY)));
        if hosting && !you {
            person = person.child(action_pill(ui, id_at("tg-host", i), "Make host", false, false)).child(action_pill(ui, id_at("tg-kick", i), "Remove", true, false));
        }
        body = body.child(col().w_full().no_shrink().child(person).child(line()));
    }
    if !waiting.is_empty() {
        let mut covers = shell.covers(scale);
        body = body.child(heading("Suggested").margin(14.0, 0.0, 0.0, 0.0));
        for (by, song) in waiting {
            let art = match covers.get(&song.thumbnail, 52.0, 52.0) {
                Some(picture) => image(picture).size(52.0, 52.0).radius(cover_corner(8.0)),
                None => div().size(52.0, 52.0).radius(cover_corner(8.0)).bg(LINE),
            };
            let words = col().grow(1.0).min_w(0.0).child(text_raw(song.title, bold(16.0, TEXT).lines(1))).child(text_raw(crate::i18n::tr(format!("from {by}").into()).into_owned(), font(14.5, TEXT_SECONDARY).lines(1)));
            body = body.child(row().w_full().h(66.0).no_shrink().gap(14.0).child(art).child(words));
        }
    }
    body.child(note(if hosting { "Everyone hears what you play. Songs others suggest play next." } else { "The host picks the music. Choose any song to suggest it." }).margin(8.0, 0.0, 8.0, 0.0)).child(
        row().w_full().gap(10.0).no_shrink().child(go(ui, id("tg-copy"), "Copy the code", true).grow(1.0)).child(go(ui, id("tg-leave"), if hosting { "End the room" } else { "Leave" }, false).grow(1.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_travel_and_come_back() {
        let song: SongItem = serde_json::from_value(json!({ "id": "dQw4w9WgXcQ", "title": "One", "artists": [{ "name": "A", "id": "UC1" }], "album": { "name": "LP", "id": "x" }, "duration": 200, "thumbnail": "https://a/b.jpg" })).unwrap();
        let back = song_of(&track_of(&song)).unwrap();
        assert_eq!((back.id.as_str(), back.title.as_str(), back.artist_names().as_str(), back.duration), ("dQw4w9WgXcQ", "One", "A", Some(200)));
        // a file on this computer is only a name to everyone else
        let file = SongItem { source: Some("local".into()), thumbnail: "local-art:1".into(), ..song };
        let track = track_of(&file);
        assert!(track.get("yt").is_none() && track.get("thumb").is_none() && song_of(&track).is_none());
    }

    // two whole players in one room with real sound going out, so it needs a speaker (or a pretend one) and a song file in MOCHY_TEST_SONG
    #[test]
    #[ignore = "needs a sound output and a song"]
    fn two_players_stay_together() {
        use crate::backend::{Playable, StreamMeta};
        use std::time::{Duration, Instant};
        let file = std::path::PathBuf::from(std::env::var("MOCHY_TEST_SONG").expect("MOCHY_TEST_SONG"));
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shells: Vec<Shell> = (0..2).map(|_| Shell::new(&gpu, &mut renderer, std::sync::Arc::new(|| {})).unwrap()).collect();
        let started = Instant::now();
        // hands over each song the moment it's wanted, in place of youtube, the guest's a little late like a slower network
        let mut run = |shells: &mut Vec<Shell>, secs: f32, done: &dyn Fn(&[Shell]) -> bool| {
            let until = Instant::now() + Duration::from_secs_f32(secs);
            while Instant::now() < until && !done(shells) {
                for (i, shell) in shells.iter_mut().enumerate() {
                    if let Some(id) = shell.play.want_now.clone() {
                        if i == 1 {
                            std::thread::sleep(Duration::from_millis(300));
                        }
                        let buffer = crate::audio::stream::StreamBuffer::from_file(file.clone()).unwrap();
                        shell.accept_stream(id, None, Ok(Playable { buffer, duration: Some(200.0), loudness_db: None, meta: StreamMeta::default() }));
                    }
                    shell.pump(&gpu, &mut renderer);
                    let now = started.elapsed().as_secs_f32();
                    shell.tick_playback(now);
                    shell.tick_clock(now);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            done(shells)
        };
        let song = |id: &str| -> SongItem { serde_json::from_value(json!({ "id": id, "title": id, "artists": [], "duration": 200, "thumbnail": "" })).unwrap() };
        let gap = |s: &[Shell]| (s[0].player.position() - s[1].player.position()).abs();

        shells[0].backend.room(RoomAsk::Host { size: 2, seats: false }, "Roo".into());
        assert!(run(&mut shells, 10.0, &|s| s[0].together.room.as_ref().is_some_and(|r| r.connected)), "no room");
        let code = shells[0].together.room.as_ref().unwrap().code.clone();
        shells[1].backend.room(RoomAsk::Find(code), "Ann".into());
        assert!(run(&mut shells, 10.0, &|s| s[1].together.following()), "couldn't join: {:?}", shells[1].together.trouble);

        shells[0].play_list(vec![song("aaaaaaaaaaa"), song("bbbbbbbbbbb")], 0);
        assert!(run(&mut shells, 12.0, &|s| s[1].player.position() > 1.0), "the guest never started");
        run(&mut shells, 4.0, &|_| false);
        println!("apart by {:.0} ms", gap(&shells) * 1000.0);
        assert!(gap(&shells) < 0.15, "{}", gap(&shells));

        // a jump, a pause and the next song all reach the guest
        shells[0].seek(120.0);
        assert!(run(&mut shells, 6.0, &|s| s[1].player.position() > 119.0 && gap(s) < 0.15), "the jump: {} {}", shells[0].player.position(), shells[1].player.position());
        shells[0].toggle_play();
        assert!(run(&mut shells, 4.0, &|s| !s[1].playing()), "the pause");
        shells[0].toggle_play();
        assert!(run(&mut shells, 4.0, &|s| s[1].playing()), "playing on");
        shells[0].next();
        assert!(run(&mut shells, 10.0, &|s| s[1].current.as_ref().is_some_and(|c| c.id == "bbbbbbbbbbb") && s[1].playing() && s[1].player.position() > 1.0), "the next song");
        run(&mut shells, 3.0, &|_| false);
        println!("apart by {:.0} ms", gap(&shells) * 1000.0);
        assert!(gap(&shells) < 0.15, "{}", gap(&shells));

        // a guest's pick is a suggestion, and their play button leaves the room alone
        shells[1].pick(song("ccccccccccc"));
        shells[1].toggle_play();
        assert!(run(&mut shells, 4.0, &|s| s[0].queue.get(s[0].index + 1).is_some_and(|q| q.id == "ccccccccccc")), "the suggestion");
        assert!(shells[1].playing());
        shells[0].leave_room();
        assert!(run(&mut shells, 5.0, &|s| !s[1].together.in_room()), "the end");
    }
}
