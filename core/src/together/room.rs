// the room a device hosts on its own wi-fi, a port of the phone's LocalRoom.kt, which is itself mochy-server's room.ts, and all three pass the same fixtures

use serde_json::{json, Map, Value};
use std::collections::{HashSet, VecDeque};

pub const PROTOCOL: i64 = 1;
const HELLO_TIMEOUT: i64 = 10_000;
const GUEST_GRACE: i64 = 30_000;
const HOST_FAILOVER: i64 = 15_000;
const HOST_GRACE: i64 = 60_000;
const EMPTY_ROOM: i64 = 120_000;
const BARRIER: i64 = 6_000;
const START_LEAD: i64 = 700;
const MAX_SUGGESTIONS: usize = 20;
const MAX_MESSAGE: usize = 16_384;
const BURST_LIMIT: usize = 80;
const MAX_SIZE: usize = 6;

pub type ConnId = u64;

// what the room wants sent, or a line it wants closed once what's before has gone out
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Send(ConnId, Value),
    Close(ConnId, u16, String),
}

struct Member {
    id: String,
    handle: Option<String>,
    name: String,
    avatar: Option<String>,
    host: bool,
    seat: Option<usize>,
    pos: Option<Value>,
    away_since: Option<i64>,
}

struct Peer {
    conn: ConnId,
    member: Option<String>,
    spectator: bool,
    opened_at: i64,
    burst: VecDeque<i64>,
}

struct Play {
    rev: i64,
    track: Value,
    position: i64,
    at: i64,
    playing: bool,
    speed: f64,
    waiting: bool,
}

struct Barrier {
    rev: i64,
    since: i64,
    ready: HashSet<String>,
}

pub struct Room {
    pub code: String,
    host_key: String,
    size: usize,
    room_based: bool,
    members: Vec<Member>,
    peers: Vec<Peer>,
    suggestions: Vec<Value>,
    state: Play,
    barrier: Option<Barrier>,
    next: Value,
    empty_since: Option<i64>,
    pub ended: bool,
    out: Vec<Out>,
    now: i64,
}

pub fn random_hex(bytes: usize) -> String {
    let mut out = String::new();
    while out.len() < bytes * 2 {
        out.push_str(&uuid::Uuid::new_v4().simple().to_string());
    }
    out.truncate(bytes * 2);
    out
}

fn text<'a>(msg: &'a Value, key: &str) -> Option<&'a str> {
    msg.get(key)?.as_str()
}

fn number(msg: &Value, key: &str) -> Option<i64> {
    let v = msg.get(key)?;
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
}

fn cut(s: &str, max: usize) -> Option<String> {
    let s: String = s.trim().chars().take(max).collect();
    (!s.is_empty()).then_some(s)
}

// the same cleaning the server does: a title is required, text is cut, odd fields dropped
pub fn clean_track(raw: Option<&Value>) -> Option<Value> {
    let r = raw?.as_object()?;
    let word = |key: &str| r.get(key).and_then(Value::as_str);
    let mut out = Map::new();
    if let Some(yt) = word("yt").filter(|yt| yt.len() == 11 && yt.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))) {
        out.insert("yt".into(), json!(yt));
    }
    out.insert("title".into(), json!(cut(word("title")?, 300)?));
    let artists: Vec<String> = r.get("artists").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| cut(x.as_str()?, 200)).take(10).collect()).unwrap_or_default();
    out.insert("artists".into(), json!(artists));
    if let Some(album) = word("album").and_then(|a| cut(a, 300)) {
        out.insert("album".into(), json!(album));
    }
    if let Some(ms) = number(raw?, "durationMs").filter(|ms| (1..86_400_000).contains(ms)) {
        out.insert("durationMs".into(), json!(ms));
    }
    let isrc = word("isrc").map(str::to_uppercase).filter(|i| {
        let b = i.as_bytes();
        b.len() == 12 && b[..2].iter().all(u8::is_ascii_uppercase) && b[2..5].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && b[5..].iter().all(u8::is_ascii_digit)
    });
    if let Some(isrc) = isrc {
        out.insert("isrc".into(), json!(isrc));
    }
    if let Some(thumb) = word("thumb").filter(|t| t.starts_with("https://") && t.len() <= 1000) {
        out.insert("thumb".into(), json!(thumb));
    }
    Some(Value::Object(out))
}

impl Room {
    pub fn new(code: String, host_key: String, size: usize, room_based: bool, now: i64) -> Self {
        Self {
            code,
            host_key,
            size: size.clamp(2, MAX_SIZE),
            room_based,
            members: Vec::new(),
            peers: Vec::new(),
            suggestions: Vec::new(),
            state: Play { rev: 0, track: Value::Null, position: 0, at: now, playing: false, speed: 1.0, waiting: false },
            barrier: None,
            next: Value::Null,
            empty_since: Some(now),
            ended: false,
            out: Vec::new(),
            now,
        }
    }

    pub fn open(&mut self, conn: ConnId, now: i64) -> Vec<Out> {
        self.now = now;
        self.peers.push(Peer { conn, member: None, spectator: false, opened_at: now, burst: VecDeque::new() });
        std::mem::take(&mut self.out)
    }

    pub fn closed(&mut self, conn: ConnId, now: i64) -> Vec<Out> {
        self.now = now;
        let gone = self.peers.iter().position(|p| p.conn == conn).map(|at| self.peers.remove(at));
        if let Some(id) = gone.and_then(|p| p.member).filter(|id| !self.ended && self.conn_of(id).is_none()) {
            if let Some(member) = self.members.iter_mut().find(|m| m.id == id) {
                member.away_since = Some(now);
                self.mark_empty();
                self.tell_members(None);
                self.check_barrier();
            }
        }
        std::mem::take(&mut self.out)
    }

    pub fn receive(&mut self, conn: ConnId, raw: &str, now: i64) -> Vec<Out> {
        self.now = now;
        self.take(conn, raw);
        std::mem::take(&mut self.out)
    }

    fn take(&mut self, conn: ConnId, raw: &str) {
        let now = self.now;
        let Some(peer) = self.peers.iter_mut().find(|p| p.conn == conn) else { return };
        if self.ended {
            return;
        }
        while peer.burst.front().is_some_and(|t| now - t >= 5_000) {
            peer.burst.pop_front();
        }
        peer.burst.push_back(now);
        if peer.burst.len() > BURST_LIMIT || raw.len() > MAX_MESSAGE {
            return self.kick_conn(conn, 4008, "too_fast");
        }
        let (who, spectator) = (peer.member.clone(), peer.spectator);
        let Some(msg) = serde_json::from_str::<Value>(raw).ok().filter(Value::is_object) else { return self.error(conn, "bad_message", None) };
        let Some(kind) = text(&msg, "t") else { return self.error(conn, "bad_message", None) };
        if kind == "ping" {
            return self.send(conn, json!({ "t": "pong", "t0": number(&msg, "t0").unwrap_or(0), "ts": now }));
        }
        if spectator {
            return self.error(conn, "spectator", Some(kind));
        }
        let Some(who) = who else {
            return if kind == "hello" { self.hello(conn, &msg) } else { self.error(conn, "say_hello_first", None) };
        };
        let Some(at) = self.members.iter().position(|m| m.id == who) else { return self.kick_conn(conn, 4004, "gone") };
        match kind {
            "seat" => return self.seat(conn, at, msg.get("seat").or_else(|| msg.get("index"))),
            "pos" => return self.move_to(conn, at, &msg),
            "ready" => {
                let rev = number(&msg, "rev");
                if let Some(barrier) = self.barrier.as_mut().filter(|b| Some(b.rev) == rev) {
                    barrier.ready.insert(who);
                    self.check_barrier();
                }
                return;
            }
            "suggest" => return self.suggest(conn, at, msg.get("track")),
            "leave" => return self.leave(at),
            _ => {}
        }
        if !self.members[at].host {
            return self.error(conn, "not_host", Some(kind));
        }
        match kind {
            "play" => self.play(conn, &msg),
            "state" => self.play_state(conn, &msg),
            "next" => {
                self.next = clean_track(msg.get("track")).unwrap_or(Value::Null);
                let track = self.next.clone();
                self.broadcast(json!({ "t": "next", "track": track }), None);
            }
            "settings" => self.settings(conn, &msg),
            "transfer" => match self.members.iter().position(|m| Some(m.id.as_str()) == text(&msg, "memberId") && !m.host && m.away_since.is_none()) {
                Some(to) => {
                    self.members[at].host = false;
                    self.make_host(to);
                }
                None => self.error(conn, "no_such_member", Some("transfer")),
            },
            "kick" => {
                if let Some(at) = self.members.iter().position(|m| Some(m.id.as_str()) == text(&msg, "memberId") && !m.host) {
                    let gone = self.members.remove(at);
                    if let Some(conn) = self.conn_of(&gone.id) {
                        self.kick_conn(conn, 4003, "kicked");
                    }
                    self.mark_empty();
                    self.tell_members(None);
                }
            }
            "unsuggest" => {
                let before = self.suggestions.len();
                self.suggestions.retain(|s| s.get("id") != msg.get("id"));
                if self.suggestions.len() != before {
                    self.tell_suggestions();
                }
            }
            "end" => self.end("ended"),
            _ => self.error(conn, "unknown", Some(kind)),
        }
    }

    // what times out by itself: silent lines, people who dropped off, a song someone never got ready for, an empty room
    pub fn tick(&mut self, now: i64) -> Vec<Out> {
        self.now = now;
        if !self.ended {
            self.run_out();
        }
        std::mem::take(&mut self.out)
    }

    fn run_out(&mut self) {
        let now = self.now;
        let silent: Vec<ConnId> = self.peers.iter().filter(|p| p.member.is_none() && !p.spectator && now - p.opened_at >= HELLO_TIMEOUT).map(|p| p.conn).collect();
        for conn in silent {
            self.kick_conn(conn, 4001, "no_hello");
        }
        let gone_host = self.members.iter().position(|m| m.host && m.away_since.is_some_and(|t| now - t >= if self.next_host().is_some() { HOST_FAILOVER } else { HOST_GRACE }));
        if let Some(at) = gone_host {
            self.fail_over(at, None);
            if self.ended {
                return;
            }
        }
        let before = self.members.len();
        self.members.retain(|m| m.host || m.away_since.is_none_or(|t| now - t < GUEST_GRACE));
        if self.members.len() != before {
            self.tell_members(None);
            self.check_barrier();
        }
        if self.barrier.as_ref().is_some_and(|b| now - b.since >= BARRIER) {
            self.start();
        }
        if self.empty_since.is_some_and(|t| now - t >= EMPTY_ROOM) {
            self.end("idle");
        }
    }

    pub fn shutdown(&mut self, now: i64) -> Vec<Out> {
        self.now = now;
        self.end("ended");
        std::mem::take(&mut self.out)
    }

    fn hello(&mut self, conn: ConnId, msg: &Value) {
        if number(msg, "v") != Some(PROTOCOL) {
            return self.refuse(conn, "old_protocol");
        }
        let peer = |s: &mut Self| s.peers.iter().position(|p| p.conn == conn);
        if msg.get("spectate").and_then(Value::as_bool) == Some(true) {
            if let Some(at) = peer(self) {
                self.peers[at].spectator = true;
            }
            let hi = self.welcome(None);
            return self.send(conn, hi);
        }
        let name = text(msg, "name").and_then(|n| cut(n, 32)).unwrap_or_else(|| "Guest".into());
        let handle = text(msg, "handle").map(|h| h.trim().to_lowercase()).filter(|h| (2..=24).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_')));
        let avatar = text(msg, "avatar").filter(|a| a.starts_with("https://") && a.len() <= 500).map(str::to_string);
        let is_host = text(msg, "hostKey") == Some(&self.host_key);
        let known = self.members.iter().position(|m| if is_host { m.host } else { !m.host && Some(m.id.as_str()) == text(msg, "memberId") });
        let at = match known {
            Some(at) => {
                if let Some(old) = self.conn_of(&self.members[at].id).filter(|old| *old != conn) {
                    self.kick_conn(old, 1000, "replaced");
                }
                let m = &mut self.members[at];
                (m.name, m.handle, m.avatar, m.away_since) = (name, handle, avatar, None);
                at
            }
            None => {
                if self.members.len() >= self.size {
                    return self.refuse(conn, "room_full");
                }
                self.members.push(Member { id: random_hex(8), handle, name, avatar, host: is_host, seat: None, pos: None, away_since: None });
                self.members.len() - 1
            }
        };
        if let Some(p) = peer(self) {
            self.peers[p].member = Some(self.members[at].id.clone());
        }
        self.empty_since = None;
        let hi = self.welcome(Some(at));
        self.send(conn, hi);
        self.tell_members(Some(conn));
    }

    fn welcome(&self, at: Option<usize>) -> Value {
        let you = match at.map(|at| &self.members[at]) {
            Some(m) => json!({ "memberId": m.id, "host": m.host }),
            None => json!({ "memberId": null, "host": false, "spectator": true }),
        };
        json!({
            "t": "welcome",
            "v": PROTOCOL,
            "you": you,
            "serverNow": self.now,
            "room": {
                "code": self.code,
                "size": self.size,
                "roomBased": self.room_based,
                "official": false,
                "members": self.member_views(),
                "seats": self.seats(),
                "state": self.state_view(),
                "next": self.next,
                "suggestions": self.suggestions,
            },
        })
    }

    fn seat(&mut self, conn: ConnId, at: usize, raw: Option<&Value>) {
        if !self.room_based {
            return self.error(conn, "not_room_based", Some("seat"));
        }
        let seat = match raw.filter(|r| !r.is_null()) {
            None => None,
            Some(raw) => {
                let Some(index) = raw.as_u64().map(|i| i as usize).filter(|i| *i < self.size) else { return self.error(conn, "bad_seat", Some("seat")) };
                if self.members.iter().enumerate().any(|(i, m)| i != at && m.seat == Some(index)) {
                    return self.send(conn, json!({ "t": "error", "code": "seat_taken", "about": "seat", "index": index }));
                }
                Some(index)
            }
        };
        (self.members[at].seat, self.members[at].pos) = (seat, None);
        self.tell_members(None);
    }

    fn move_to(&mut self, conn: ConnId, at: usize, msg: &Value) {
        if !self.room_based {
            return self.error(conn, "not_room_based", Some("pos"));
        }
        let place = |key: &str, most: f64, step: f64| msg.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| (v.clamp(-most, most) * step).round() / step);
        let (Some(x), Some(z)) = (place("x", 1.0, 1000.0), place("z", 1.0, 1000.0)) else { return self.error(conn, "bad_pos", Some("pos")) };
        let mut pos = json!({ "x": x, "z": z });
        if let Some(yaw) = place("yaw", 180.0, 10.0) {
            pos["yaw"] = json!(yaw);
        }
        self.members[at].pos = Some(pos.clone());
        let id = self.members[at].id.clone();
        self.broadcast(json!({ "t": "pos", "memberId": id, "pos": pos }), Some(conn));
    }

    fn play(&mut self, conn: ConnId, msg: &Value) {
        let Some(track) = clean_track(msg.get("track")) else { return self.error(conn, "bad_track", Some("play")) };
        let position = number(msg, "positionMs").unwrap_or(0).max(0);
        let rev = self.state.rev + 1;
        self.state = Play { rev, track: track.clone(), position, at: self.now, playing: false, speed: 1.0, waiting: true };
        self.barrier = Some(Barrier { rev, since: self.now, ready: HashSet::new() });
        self.broadcast(json!({ "t": "load", "rev": rev, "track": track, "positionMs": position }), None);
    }

    // everyone who's here is ready, so the song starts for all of them at one moment
    fn check_barrier(&mut self) {
        let Some(barrier) = &self.barrier else { return };
        let mut here = self.members.iter().filter(|m| m.away_since.is_none()).peekable();
        if here.peek().is_some() && here.all(|m| barrier.ready.contains(&m.id)) {
            self.start();
        }
    }

    fn start(&mut self) {
        let Some(barrier) = self.barrier.take() else { return };
        let at = self.now + START_LEAD;
        (self.state.at, self.state.playing, self.state.waiting) = (at, true, false);
        let position = self.state.position;
        self.broadcast(json!({ "t": "start", "rev": barrier.rev, "atServerMs": at, "positionMs": position }), None);
    }

    fn play_state(&mut self, conn: ConnId, msg: &Value) {
        if number(msg, "rev") != Some(self.state.rev) {
            return self.error(conn, "old_rev", Some("state"));
        }
        if self.state.waiting {
            return;
        }
        self.state.position = number(msg, "positionMs").unwrap_or(0).max(0);
        self.state.playing = msg.get("playing").and_then(Value::as_bool) == Some(true);
        self.state.speed = msg.get("speed").and_then(Value::as_f64).unwrap_or(self.state.speed).clamp(0.25, 4.0);
        self.state.at = self.now;
        let state = self.state_view();
        self.broadcast(json!({ "t": "state", "state": state }), None);
    }

    fn settings(&mut self, conn: ConnId, msg: &Value) {
        if let Some(wanted) = number(msg, "size") {
            if wanted < self.members.len().max(2) as i64 || wanted > MAX_SIZE as i64 {
                return self.error(conn, "bad_size", Some("settings"));
            }
            self.size = wanted as usize;
        }
        self.room_based = msg.get("roomBased").and_then(Value::as_bool).unwrap_or(self.room_based);
        for m in &mut self.members {
            m.seat = m.seat.filter(|s| self.room_based && *s < self.size);
            m.pos = m.pos.take().filter(|_| self.room_based);
        }
        let said = json!({ "t": "settings", "size": self.size, "roomBased": self.room_based, "members": self.member_views(), "seats": self.seats() });
        self.broadcast(said, None);
    }

    fn suggest(&mut self, conn: ConnId, at: usize, raw: Option<&Value>) {
        let Some(track) = clean_track(raw) else { return self.error(conn, "bad_track", Some("suggest")) };
        if self.suggestions.len() >= MAX_SUGGESTIONS {
            return self.error(conn, "suggestions_full", Some("suggest"));
        }
        let m = &self.members[at];
        self.suggestions.push(json!({ "id": random_hex(8), "track": track, "by": m.id, "byName": m.name }));
        self.tell_suggestions();
    }

    fn leave(&mut self, at: usize) {
        if self.members[at].host {
            return self.fail_over(at, Some("left"));
        }
        let gone = self.members.remove(at);
        if let Some(conn) = self.conn_of(&gone.id) {
            self.kick_conn(conn, 1000, "left");
        }
        self.mark_empty();
        self.tell_members(None);
        self.check_barrier();
    }

    // the room goes to the next listener still here, or ends when there's nobody
    fn fail_over(&mut self, at: usize, reason: Option<&str>) {
        let gone = self.members.remove(at);
        if let (Some(reason), Some(conn)) = (reason, self.conn_of(&gone.id)) {
            self.kick_conn(conn, 1000, reason);
        }
        match self.next_host() {
            Some(to) => {
                self.make_host(to);
                self.check_barrier();
            }
            None => self.end("host_left"),
        }
    }

    fn next_host(&self) -> Option<usize> {
        self.members.iter().position(|m| !m.host && m.away_since.is_none())
    }

    fn make_host(&mut self, at: usize) {
        self.members[at].host = true;
        self.host_key = random_hex(16);
        if let Some(conn) = self.conn_of(&self.members[at].id) {
            let key = self.host_key.clone();
            self.send(conn, json!({ "t": "host", "hostKey": key }));
        }
        self.tell_members(None);
    }

    fn end(&mut self, reason: &str) {
        if self.ended {
            return;
        }
        self.ended = true;
        for conn in self.conns() {
            self.kick_conn(conn, 1000, reason);
        }
    }

    fn mark_empty(&mut self) {
        if self.empty_since.is_none() && self.members.iter().all(|m| m.away_since.is_some()) {
            self.empty_since = Some(self.now);
        }
    }

    fn conns(&self) -> Vec<ConnId> {
        self.peers.iter().map(|p| p.conn).collect()
    }

    fn conn_of(&self, member: &str) -> Option<ConnId> {
        self.peers.iter().find(|p| p.member.as_deref() == Some(member)).map(|p| p.conn)
    }

    fn member_views(&self) -> Vec<Value> {
        self.members
            .iter()
            .map(|m| {
                let mut view = json!({ "id": m.id, "name": m.name, "avatar": m.avatar, "host": m.host, "seat": m.seat, "away": m.away_since.is_some() });
                if let Some(handle) = &m.handle {
                    view["handle"] = json!(handle);
                }
                if let Some(pos) = &m.pos {
                    view["pos"] = pos.clone();
                }
                view
            })
            .collect()
    }

    fn seats(&self) -> Vec<Option<&str>> {
        let count = if self.room_based { self.size } else { 0 };
        (0..count).map(|i| self.members.iter().find(|m| m.seat == Some(i)).map(|m| m.id.as_str())).collect()
    }

    fn state_view(&self) -> Value {
        let s = &self.state;
        json!({ "rev": s.rev, "track": s.track, "positionMs": s.position, "at": s.at, "playing": s.playing, "speed": s.speed, "waiting": s.waiting })
    }

    fn tell_members(&mut self, except: Option<ConnId>) {
        let said = json!({ "t": "members", "members": self.member_views(), "seats": self.seats() });
        self.broadcast(said, except);
    }

    fn tell_suggestions(&mut self) {
        let said = json!({ "t": "suggestions", "items": self.suggestions });
        self.broadcast(said, None);
    }

    fn broadcast(&mut self, message: Value, except: Option<ConnId>) {
        for conn in self.conns().into_iter().filter(|c| Some(*c) != except) {
            self.send(conn, message.clone());
        }
    }

    fn send(&mut self, conn: ConnId, message: Value) {
        self.out.push(Out::Send(conn, message));
    }

    fn error(&mut self, conn: ConnId, code: &str, about: Option<&str>) {
        self.send(conn, json!({ "t": "error", "code": code, "about": about }));
    }

    fn refuse(&mut self, conn: ConnId, code: &str) {
        self.error(conn, code, Some("hello"));
        self.kick_conn(conn, 4003, code);
    }

    fn kick_conn(&mut self, conn: ConnId, code: u16, reason: &str) {
        self.peers.retain(|p| p.conn != conn);
        self.send(conn, json!({ "t": "bye", "reason": reason }));
        self.out.push(Out::Close(conn, code, reason.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Client {
        inbox: Vec<Value>,
        closed: Option<u16>,
    }

    fn matches(expected: &Value, actual: Option<&Value>, vars: &mut HashMap<String, Value>, now: i64) -> bool {
        if let Some(word) = expected.as_str().filter(|w| w.starts_with('$')) {
            if word == "$any" {
                return actual.is_some();
            }
            if let Some(name) = word.strip_prefix("$save:") {
                return actual.map(|a| vars.insert(name.into(), a.clone())).is_some();
            }
            if let Some(more) = word.strip_prefix("$now") {
                let more = more.strip_prefix('+').map_or(Some(0), |n| n.parse::<i64>().ok());
                return more.is_some_and(|m| actual.and_then(Value::as_i64) == Some(now + m));
            }
            if let Some(saved) = vars.get(&word[1..]) {
                return Some(saved) == actual;
            }
        }
        match (expected, actual) {
            (Value::Null, a) => a.is_none_or(Value::is_null),
            (Value::Object(e), Some(Value::Object(a))) => e.iter().all(|(k, v)| matches(v, a.get(k), vars, now)),
            (Value::Array(e), Some(Value::Array(a))) => e.len() == a.len() && e.iter().zip(a).all(|(e, a)| matches(e, Some(a), vars, now)),
            (Value::Number(e), Some(Value::Number(a))) => e.as_f64() == a.as_f64(),
            (e, Some(a)) => e == a,
            _ => false,
        }
    }

    fn fill(value: &Value, vars: &HashMap<String, Value>) -> Value {
        match value {
            Value::String(s) if s.starts_with('$') => vars.get(&s[1..]).cloned().unwrap_or_else(|| value.clone()),
            Value::Array(a) => a.iter().map(|v| fill(v, vars)).collect(),
            Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), fill(v, vars))).collect::<Map<_, _>>().into(),
            _ => value.clone(),
        }
    }

    fn play(name: &str, fixture: &Value) {
        let mut now = 1_000_000;
        let mut vars = HashMap::new();
        let mut room = Room::new("123456".into(), "HOSTKEY".into(), fixture["room"]["size"].as_u64().unwrap() as usize, fixture["room"]["roomBased"] == true, now);
        let mut names: HashMap<String, ConnId> = HashMap::new();
        let mut clients: HashMap<ConnId, Client> = HashMap::new();
        for (i, step) in fixture["steps"].as_array().unwrap().iter().enumerate() {
            let at = format!("{name} step {}: {step}", i + 1);
            let who = |key: &str| names[step[key].as_str().unwrap()];
            let has = |key: &str| step.get(key).is_some();
            let mut out = Vec::new();
            if has("open") {
                let id = i as ConnId;
                names.insert(step["open"].as_str().unwrap().into(), id);
                clients.insert(id, Client::default());
                out = room.open(id, now);
            } else if has("send") {
                out = room.receive(who("send"), &fill(&step["msg"], &vars).to_string(), now);
            } else if has("expect") {
                let inbox = &mut clients.get_mut(&who("expect")).unwrap().inbox;
                let found = inbox.iter().position(|actual| {
                    let mut scratch = vars.clone();
                    let hit = matches(&step["msg"], Some(actual), &mut scratch, now);
                    if hit {
                        vars = scratch;
                    }
                    hit
                });
                let found = found.unwrap_or_else(|| panic!("{at}\nunread: {inbox:?}"));
                inbox.drain(..=found);
            } else if has("none") {
                assert!(clients[&who("none")].inbox.iter().all(|m| m["t"] != step["t"]), "{at}");
            } else if has("closed") {
                assert_eq!(clients[&who("closed")].closed.map(i64::from), step["code"].as_i64(), "{at}");
            } else if has("close") {
                out = room.closed(who("close"), now);
            } else if has("advance") {
                now += step["advance"].as_i64().unwrap();
                for _ in 0..5 {
                    out.extend(room.tick(now));
                }
            } else {
                panic!("{at}: unknown step");
            }
            for sent in out {
                match sent {
                    Out::Send(to, message) => clients.get_mut(&to).unwrap().inbox.push(message),
                    Out::Close(to, code, _) => clients.get_mut(&to).unwrap().closed = Some(code),
                }
            }
        }
    }

    #[test]
    fn every_shared_fixture_plays_the_same_here() {
        // rooms here have no passwords and no discord, so the fixtures about those are the server's alone
        let skipped = ["05-full-and-password.json", "09-official-members.json"];
        let mut files: Vec<_> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/together/fixtures")).unwrap().flatten().map(|f| f.path()).collect();
        files.sort();
        let mut played = 0;
        for file in files {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".json") && !skipped.contains(&name.as_str()) {
                play(&name, &serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap());
                played += 1;
            }
        }
        assert!(played >= 8);
    }
}
