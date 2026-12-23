// listen together: the room's sheet, and keeping this player in step with it, the host's player leading and everyone else's following the room's clock (the phone's Together.kt and TogetherPlayback.kt)

use super::settings::{action_pill, toggle_row};
use super::settings_prefs::{blur_enabled, pref_str, set_pref};
use super::sheet::{panel, scrim, TILE, TILE_LIT};
use super::Shell;
use crate::backend::{RoomAsk, RoomWay};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, cover_corner, font, ACCENT, ACCENT_INK, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{hover, text_field, TextFieldOpts};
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

const WIDTH: f32 = 420.0;
const PAD: f32 = 20.0;

fn note<'a>(words: &'static str) -> El<'a> {
    text(words, font(12.5, TEXT_SECONDARY).line_height(1.4)).w_full()
}

fn wide_button<'a>(ui: &mut Ui, me: Id, label: impl crate::ui::IntoText<'a>, strong: bool) -> El<'a> {
    let lit = hover(ui, me);
    let (bg, ink) = if strong { (ACCENT, ACCENT_INK) } else { (TILE.lerp(TILE_LIT, lit), TEXT) };
    row().id(me).grow(1.0).h(44.0).radius(22.0).center().bg(bg).child(text(label, bold(14.0, ink)))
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
    let (body, height) = if shell.together.in_room() { inside(shell, ui, scale) } else { door(shell, ui) };
    scrim(ui, scene, text_system, id("tg-scrim"), open, w, h);
    let close = id("tg-close");
    let lit = hover(ui, close);
    let head = row()
        .w_full()
        .align_center()
        .justify_between()
        .child(text("Listen together", bold(17.0, TEXT)))
        .child(row().id(close).size(32.0, 32.0).radius(16.0).center().bg(Color::WHITE.with_alpha(0.08 + 0.08 * lit)).child(icon("close", 13.0, TEXT)));
    let (width, height) = (WIDTH.min(w - 24.0), height.min(h - 32.0));
    let rect = Rect::new((w - width) * 0.5, (h - height) * 0.5, width, height);
    let body = col().w_full().h_full().gap(14.0).child(head).child(body.scroll_y(id("tg-body")).no_scrollbar().grow(1.0).min_h(0.0).w_full());
    ui.render(scene, text_system, panel(id("tg-panel"), open, 0.0, width, height, PAD, blur_enabled(&shell.settings)).child(body), rect);
}

// making a room or finding one
fn door<'a>(shell: &mut Shell, ui: &mut Ui) -> (El<'a>, f32) {
    for (i, online) in [false, true].into_iter().enumerate() {
        if ui.clicked(id_at("tg-where", i)) {
            shell.together.online = online;
            shell.together.trouble = None;
        }
    }
    let t = &mut shell.together;
    let online = t.online;
    let mut tabs = row().w_full().gap(8.0);
    for (i, name) in ["On this Wi-Fi", "Over the internet"].into_iter().enumerate() {
        tabs = tabs.child(action_pill(ui, id_at("tg-where", i), name, false, (i == 1) == online));
    }
    let look = |placeholder| TextFieldOpts { placeholder, max_len: 200, height: 42.0, radius: 14.0, ..TextFieldOpts::default() };
    let mut body = col().gap(12.0).child(tabs);
    if online {
        let (server, ..) = text_field(ui, id("tg-server"), &mut t.server, look("Server address"));
        let (password, ..) = text_field(ui, id("tg-pass"), &mut t.password, TextFieldOpts { secret: true, ..look("Password, if it has one") });
        body = body.child(note("Rooms over the internet need a server. Anyone can run one for free: search GitHub for mochy-server. Everyone uses the same address.")).child(server).child(password);
    } else {
        body = body.child(note("Everyone has to be on the same Wi-Fi. Phones with Mochy Music can join too."));
    }
    let mut sizes = row().gap(6.0).align_center().child(text("People", bold(13.0, TEXT)).grow(1.0));
    for size in 2..=6 {
        let me = id_at("tg-size", size);
        if ui.clicked(me) {
            t.size = size;
        }
        sizes = sizes.child(action_pill(ui, me, format!("{size}"), false, t.size == size));
    }
    let (seats, flipped) = toggle_row(ui, id("tg-seats"), None, "Seats with 3D sound", t.seats);
    if flipped {
        t.seats = !t.seats;
    }
    let (code, _, entered) = text_field(ui, id("tg-code"), &mut t.code, TextFieldOpts { digits_only: true, max_len: 6, ..look("Code") });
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
        .child(sizes)
        .child(seats)
        .child(row().w_full().child(wide_button(ui, id("tg-make"), if busy { "One moment…" } else { "Start a room" }, true)))
        .child(row().w_full().gap(10.0).align_center().child(div().grow(1.0).min_w(0.0).child(code)).child(row().w(130.0).child(wide_button(ui, id("tg-join"), "Join", false))));
    if let Some(trouble) = &t.trouble {
        body = body.child(text(trouble.clone(), font(12.5, Color::hex(0xff9d8a))).w_full());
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
    (body, if online { 510.0 } else { 400.0 })
}

// the room's code, who's here, and what they'd like to hear
fn inside<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32) -> (El<'a>, f32) {
    if ui.clicked(id("tg-leave")) {
        shell.leave_room();
        return (col(), 300.0);
    }
    if ui.clicked(id("tg-copy")) {
        if let Some(room) = &shell.together.room {
            let copied = crate::system::copy_text(room.code.clone());
            shell.toast(if copied { "Copied the code." } else { "Couldn't copy the code." }.into());
        }
    }
    let Some(room) = &shell.together.room else { return (col(), 300.0) };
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

    let copy = id("tg-copy");
    let lit = hover(ui, copy);
    let code = format!("{} {}", &room.code[..3.min(room.code.len())], &room.code[3.min(room.code.len())..]);
    let state = match (room.connected, room.local) {
        (false, _) => "Connecting…",
        (true, true) => "Anyone on this Wi-Fi can join with this code",
        (true, false) => "Anyone on the same server can join with this code",
    };
    let card = col().id(copy).w_full().py(18.0).gap(4.0).radius(18.0).align_center().bg(TILE.lerp(TILE_LIT, lit)).child(text_raw(code, bold(38.0, TEXT).tracking(0.02))).child(text(state, font(12.5, TEXT_SECONDARY)));
    let mut body = col().gap(12.0).child(card);
    if room.seats {
        let mut chairs = row().w_full().gap(8.0);
        for seat in 0..room.size {
            let who = room.members.iter().find(|m| m.seat == Some(seat));
            let me = id_at("tg-seat", seat);
            let lit = hover(ui, me);
            let on = mine == Some(seat);
            let name = who.map_or(String::new(), |m| m.name.chars().take(2).collect::<String>().to_uppercase());
            chairs = chairs.child(row().id(me).grow(1.0).h(44.0).radius(14.0).center().bg(if on { ACCENT } else { TILE.lerp(TILE_LIT, lit) }).child(text_raw(name, bold(13.0, if on { ACCENT_INK } else { TEXT }))));
        }
        body = body.child(text("Pick a seat. The sound comes from where the stage is.", font(12.5, TEXT_SECONDARY))).child(chairs);
    }
    let mut people = col().w_full().gap(6.0);
    for (i, member) in room.members.iter().enumerate() {
        let you = Some(&member.id) == room.me.as_ref();
        let role = if member.away { "Away" } else if member.host { "Host" } else if you { "You" } else { "" };
        let mut line = row().w_full().h(44.0).px(12.0).gap(10.0).radius(14.0).align_center().bg(TILE).opacity(if member.away { 0.5 } else { 1.0 })
            .child(text_raw(member.name.clone(), bold(14.0, TEXT).lines(1)).grow(1.0).min_w(0.0))
            .child_if(!role.is_empty(), || text(role, font(12.5, TEXT_TERTIARY)));
        if hosting && !you {
            line = line.child(action_pill(ui, id_at("tg-host", i), "Make host", false, false)).child(action_pill(ui, id_at("tg-kick", i), "Remove", true, false));
        }
        people = people.child(line);
    }
    body = body.child(people);
    let waiting: Vec<(String, SongItem)> = room.suggestions.iter().map(|(_, by, song)| (by.clone(), song.clone())).collect();
    let height = 305.0 + room.members.len() as f32 * 50.0 + if room.seats { 80.0 } else { 0.0 } + waiting.len() as f32 * 56.0;
    if !waiting.is_empty() {
        let mut covers = shell.covers(scale);
        let mut list = col().w_full().gap(6.0).child(text("Suggested", bold(12.5, TEXT_SECONDARY)));
        for (by, song) in waiting {
            let art = match covers.get(&song.thumbnail, 40.0, 40.0) {
                Some(picture) => image(picture).size(40.0, 40.0).radius(cover_corner(8.0)),
                None => div().size(40.0, 40.0).radius(cover_corner(8.0)).bg(TILE),
            };
            list = list.child(row().w_full().gap(10.0).align_center().child(art).child(col().grow(1.0).min_w(0.0).gap(2.0).child(text_raw(song.title, bold(13.5, TEXT).lines(1))).child(text_raw(by, font(12.0, TEXT_SECONDARY).lines(1)))));
        }
        body = body.child(list);
    }
    body = body.child(note(if hosting { "Everyone hears what you play. Songs others suggest play next." } else { "The host picks the music. Choose any song to suggest it." }));
    (body.child(row().w_full().child(wide_button(ui, id("tg-leave"), if hosting { "End the room" } else { "Leave" }, false))), height)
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
