// listen together: rooms on the same wi-fi with nothing in between, or on a mochy-server someone runs, spoken to the way the phone does

pub mod room;

use crate::cast::neighbour;
use futures_util::{SinkExt, StreamExt};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use room::{ConnId, Out, Room};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request as Asked, Response as Answer};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const SERVICE: &str = "_mochyl2g._tcp.local.";
const NAME: &str = "Mochy room ";
// the same spot every time when it's free, so a device that can't hear announcements (an iphone may not) can still knock on every door
const PORT: u16 = 47_315;
const MOST_GUESTS: usize = 8;
const FIND_FOR: Duration = Duration::from_secs(6);
const QUIET: Duration = Duration::from_secs(60);
const WAITS: [u64; 6] = [1, 2, 5, 10, 20, 30];

// milliseconds since this app started, the clock every room here runs on
pub fn now_ms() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

// how far the room's clock is from this one, worked out from pings with the quickest replies trusted most
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    offset: Option<i64>,
    best: Option<i64>,
}

impl Clock {
    pub fn seed(&mut self, server_now: i64, now: i64) {
        *self = Self { offset: Some(server_now - now), best: None };
    }

    pub fn sample(&mut self, sent: i64, server: i64, now: i64) {
        let trip = now - sent;
        // a reply that took over two seconds says more about the network than the clock
        if !(0..=2_000).contains(&trip) {
            return;
        }
        let guess = server + trip / 2 - now;
        self.offset = match (self.offset, self.best) {
            (Some(had), Some(best)) if trip >= best => Some(if trip <= best + 40 { (had * 3 + guess) / 4 } else { had }),
            _ => Some(guess),
        };
        self.best = Some(self.best.map_or(trip, |b| b.min(trip)));
    }

    pub fn server(&self, now: i64) -> Option<i64> {
        self.offset.map(|o| now + o)
    }
}

// a way into a room, and the room itself when this device is the one keeping it
pub struct Spot {
    pub code: String,
    pub local: bool,
    pub server: String,
    url: String,
    host_key: Option<String>,
    password: Option<String>,
    keeper: Option<Keeper>,
}

pub enum Event {
    // the room's own words, with this device's clock beside them
    Said(Value),
    Down,
    Ended(String),
}

// the line to a room, which closes when it's dropped
pub struct Line {
    tell: UnboundedSender<Value>,
    pub clock: Arc<Mutex<Clock>>,
}

impl Line {
    // a line to nobody, for pictures of a room
    pub fn silent() -> Self {
        Self { tell: tokio::sync::mpsc::unbounded_channel().0, clock: Arc::default() }
    }

    pub fn send(&self, message: Value) {
        let _ = self.tell.send(message);
    }

    pub fn server_now(&self) -> Option<i64> {
        self.clock.lock().ok()?.server(now_ms())
    }
}

type Lines = Arc<Mutex<(Room, HashMap<ConnId, UnboundedSender<Message>>)>>;

// a room kept by this device, over once this is dropped
struct Keeper {
    lines: Lines,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    said: Option<(ServiceDaemon, String)>,
}

impl Drop for Keeper {
    fn drop(&mut self) {
        let goodbye = self.lines.lock().map(|mut l| l.0.shutdown(now_ms())).unwrap_or_default();
        carry(&self.lines, goodbye);
        self.tasks.iter().for_each(|t| t.abort());
        if let Some((daemon, name)) = self.said.take() {
            let _ = daemon.unregister(&name);
            let _ = daemon.shutdown();
        }
    }
}

fn carry(lines: &Lines, out: Vec<Out>) {
    let Ok(mut lines) = lines.lock() else { return };
    for item in out {
        match item {
            Out::Send(to, message) => {
                if let Some(line) = lines.1.get(&to) {
                    let _ = line.send(Message::text(message.to_string()));
                }
            }
            Out::Close(to, code, reason) => {
                if let Some(line) = lines.1.remove(&to) {
                    let _ = line.send(Message::Close(Some(CloseFrame { code: CloseCode::from(code), reason: reason.into() })));
                }
            }
        }
    }
}

fn own_addresses() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter_map(|i| match i.ip() {
        IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }).collect()
}

// opens a room on this device for others on the same wi-fi
pub async fn host_here(size: usize, seats: bool) -> Result<Spot, String> {
    let code = format!("{:06}", u32::from_str_radix(&room::random_hex(4), 16).unwrap_or(0) % 1_000_000);
    let key = room::random_hex(16);
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).await {
        Ok(found) => found,
        Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.map_err(|e| format!("Couldn't open a room on this network ({e})."))?,
    };
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let lines: Lines = Arc::new(Mutex::new((Room::new(code.clone(), key.clone(), size, seats, now_ms()), HashMap::new())));
    let door = tokio::spawn(answer_door(listener, lines.clone(), code.clone()));
    let ticking = lines.clone();
    let ticks = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let out = ticking.lock().map(|mut l| l.0.tick(now_ms())).unwrap_or_default();
            carry(&ticking, out);
        }
    });
    let keeper = Keeper { lines, tasks: vec![door, ticks], said: announce(&code, port) };
    Ok(Spot { url: format!("ws://127.0.0.1:{port}/l2g/rooms/{code}/ws"), code, local: true, server: String::new(), host_key: Some(key), password: None, keeper: Some(keeper) })
}

fn announce(code: &str, port: u16) -> Option<(ServiceDaemon, String)> {
    let daemon = ServiceDaemon::new().ok()?;
    let addresses = own_addresses().iter().map(Ipv4Addr::to_string).collect::<Vec<_>>().join(",");
    let info = ServiceInfo::new(SERVICE, &format!("{NAME}{code}"), &format!("hummoth-{code}.local."), addresses.as_str(), port, &[("code", code)][..]).ok()?;
    let info = if addresses.is_empty() { info.enable_addr_auto() } else { info };
    let name = info.get_fullname().to_string();
    daemon.register(info).ok()?;
    Some((daemon, name))
}

async fn answer_door(listener: TcpListener, lines: Lines, code: String) {
    let mut next: ConnId = 0;
    while let Ok((stream, from)) = listener.accept().await {
        let full = lines.lock().map_or(true, |l| l.1.len() >= MOST_GUESTS || l.0.ended);
        // only devices on the same network, and never more than a full room and a moment's slack
        if full || !neighbour(from.ip(), stream.local_addr().ok().map(|a| a.ip())) {
            continue;
        }
        next += 1;
        tokio::spawn(serve(stream, lines.clone(), format!("/l2g/rooms/{code}/ws"), next));
    }
}

async fn serve(stream: TcpStream, lines: Lines, path: String, me: ConnId) {
    let _ = stream.set_nodelay(true);
    #[allow(clippy::result_large_err)]
    let check = |asked: &Asked, answer: Answer| {
        if asked.uri().path() == path {
            return Ok(answer);
        }
        let mut no = ErrorResponse::new(None);
        *no.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::NOT_FOUND;
        Err(no)
    };
    let Ok(Ok(mut socket)) = tokio::time::timeout(Duration::from_secs(5), tokio_tungstenite::accept_hdr_async(stream, check)).await else { return };
    let (tell, mut told) = unbounded_channel();
    let out = match lines.lock() {
        Ok(mut l) => {
            l.1.insert(me, tell);
            l.0.open(me, now_ms())
        }
        Err(_) => return,
    };
    carry(&lines, out);
    loop {
        tokio::select! {
            heard = tokio::time::timeout(QUIET, socket.next()) => match heard {
                Ok(Some(Ok(Message::Text(words)))) => {
                    let out = lines.lock().map(|mut l| l.0.receive(me, &words, now_ms())).unwrap_or_default();
                    carry(&lines, out);
                }
                Ok(Some(Ok(Message::Close(_)) | Err(_)) | None) | Err(_) => break,
                Ok(Some(Ok(_))) => {}
            },
            say = told.recv() => match say {
                Some(message) => {
                    let last = matches!(message, Message::Close(_));
                    if socket.send(message).await.is_err() || last {
                        break;
                    }
                }
                None => break,
            },
        }
    }
    let out = lines.lock().map(|mut l| {
        l.1.remove(&me);
        l.0.closed(me, now_ms())
    });
    carry(&lines, out.unwrap_or_default());
}

// looks for a room on this wi-fi by its code: listens for its announcement and knocks on the usual door of every address nearby
pub async fn find_here(code: &str) -> Result<Spot, String> {
    let code = clean_code(code).ok_or("A room's code is six numbers.")?;
    let (tell, mut found) = unbounded_channel::<SocketAddr>();
    let daemon = ServiceDaemon::new().ok();
    if let Some(heard) = daemon.as_ref().and_then(|d| d.browse(SERVICE).ok()) {
        let (tell, wanted) = (tell.clone(), format!("{NAME}{code}"));
        std::thread::spawn(move || {
            while let Ok(event) = heard.recv() {
                if let ServiceEvent::ServiceResolved(info) = event {
                    if info.fullname.starts_with(&wanted) {
                        for ip in info.get_addresses_v4() {
                            let _ = tell.send(SocketAddr::from((ip, info.port)));
                        }
                    }
                }
            }
        });
    }
    let knocking = tokio::spawn(knock(code.clone(), tell));
    let mut spot = None;
    let until = tokio::time::Instant::now() + FIND_FOR;
    while let Ok(Some(at)) = tokio::time::timeout_at(until, found.recv()).await {
        if answers(at, &code).await {
            spot = Some(at);
            break;
        }
    }
    knocking.abort();
    if let Some(daemon) = daemon {
        let _ = daemon.shutdown();
    }
    let at = spot.ok_or("No room with that code on this Wi-Fi. Both devices have to be on the same network.")?;
    Ok(Spot { url: format!("ws://{at}/l2g/rooms/{code}/ws"), code, local: true, server: String::new(), host_key: None, password: None, keeper: None })
}

async fn knock(code: String, tell: UnboundedSender<SocketAddr>) {
    let doors: Vec<SocketAddr> = own_addresses().into_iter().flat_map(|ip| {
        let [a, b, c, _] = ip.octets();
        (1..255).map(move |d| SocketAddr::from((Ipv4Addr::new(a, b, c, d), PORT)))
    }).collect();
    futures_util::stream::iter(doors).for_each_concurrent(64, |at| {
        let (code, tell) = (code.clone(), tell.clone());
        async move {
            if matches!(tokio::time::timeout(Duration::from_millis(900), TcpStream::connect(at)).await, Ok(Ok(_))) && answers(at, &code).await {
                let _ = tell.send(at);
            }
        }
    }).await;
    // the announcement may still come
    tokio::time::sleep(FIND_FOR).await;
}

async fn answers(at: SocketAddr, code: &str) -> bool {
    let url = format!("ws://{at}/l2g/rooms/{code}/ws");
    matches!(tokio::time::timeout(Duration::from_secs(2), tokio_tungstenite::connect_async(url)).await, Ok(Ok(_)))
}

pub fn clean_code(typed: &str) -> Option<String> {
    let code: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    (code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())).then_some(code)
}

// a server's address from what was typed, with or without https:// and /l2g
pub fn clean_server(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_end_matches('/').trim_end_matches("/l2g").trim_end_matches('/');
    let full = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
    let url = url::Url::parse(&full).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| h.contains('.') || h == "localhost"))?;
    Some(url.as_str().trim_end_matches('/').to_string())
}

// what a server or a room says no with, in words
pub fn refusal(code: &str) -> String {
    match code {
        "no_such_room" | "gone" => "There's no room with that code.",
        "room_full" => "That room is full.",
        "wrong_password" | "bad_password" | "password" | "need_password" => "That room or server needs a password, or the one you typed is wrong.",
        "old_protocol" => "That room speaks a different version.",
        "kicked" => "The host took you out of the room.",
        "ended" | "host_left" => "The room ended.",
        "idle" => "The room closed because nobody was in it.",
        "replaced" => "You joined this room from somewhere else.",
        "lost" => "Lost the connection to the room.",
        "seat_taken" => "Someone's already sitting there.",
        "suggestions_full" => "There are enough suggestions for now.",
        _ => "The room didn't accept that.",
    }.into()
}

async fn ask(request: reqwest::RequestBuilder, password: &Option<String>) -> Result<Value, String> {
    let request = match password {
        Some(password) => request.header("X-Room-Password", password),
        None => request,
    };
    let response = request.timeout(Duration::from_secs(12)).send().await.map_err(|_| "Couldn't reach that server.")?;
    let good = response.status().is_success();
    let body: Value = serde_json::from_slice(&response.bytes().await.map_err(|_| "Couldn't reach that server.")?).unwrap_or_default();
    if good { Ok(body) } else { Err(refusal(body["error"].as_str().unwrap_or("server"))) }
}

// a room's address has to be on the server it was asked of, so a server can't send people elsewhere
fn socket_of(server: &str, code: &str, said: Option<&str>) -> String {
    let own = format!("{}/l2g/rooms/{code}/ws", server.replacen("http", "ws", 1));
    let host = |u: &str| url::Url::parse(u).ok().and_then(|u| Some((u.host_str()?.to_string(), u.port_or_known_default())));
    said.filter(|s| (s.starts_with("ws://") || s.starts_with("wss://")) && host(s).is_some() && host(s) == host(&own)).map_or(own.clone(), str::to_string)
}

pub async fn make_on(http: &reqwest::Client, server: &str, size: usize, seats: bool, password: Option<String>) -> Result<Spot, String> {
    let server = clean_server(server).ok_or("That server address doesn't look right.")?;
    let mut body = json!({ "size": size, "roomBased": seats });
    if let Some(password) = &password {
        body["password"] = json!(password);
    }
    let made = ask(http.post(format!("{server}/l2g/rooms")).header("Content-Type", "application/json").body(body.to_string()), &password).await?;
    let code = made["code"].as_str().and_then(clean_code).ok_or("That server sent something this app can't read.")?;
    Ok(Spot { url: socket_of(&server, &code, made["socket"].as_str()), code, local: false, server, host_key: made["hostKey"].as_str().map(str::to_string), password, keeper: None })
}

pub async fn join_on(http: &reqwest::Client, server: &str, code: &str, password: Option<String>) -> Result<Spot, String> {
    let server = clean_server(server).ok_or("That server address doesn't look right.")?;
    let code = clean_code(code).ok_or("A room's code is six numbers.")?;
    let info = ask(http.get(format!("{server}/l2g/rooms/{code}")), &password).await?;
    Ok(Spot { url: socket_of(&server, &code, info["socket"].as_str()), code, local: false, server, host_key: None, password, keeper: None })
}

// goes in and stays in, coming back by itself after a drop, until the room ends or the line is dropped
pub fn enter(spot: Spot, name: String, tell: impl Fn(Event) + Send + Sync + 'static) -> Line {
    let (send, mut wanted) = unbounded_channel::<Value>();
    let clock = Arc::new(Mutex::new(Clock::default()));
    let line = Line { tell: send, clock: clock.clone() };
    tokio::spawn(async move {
        // kept until this is over, since dropping it ends the room
        let _keeper = spot.keeper;
        let mut hello = json!({ "t": "hello", "v": room::PROTOCOL, "name": name.chars().take(32).collect::<String>() });
        if let Some(password) = &spot.password {
            hello["password"] = json!(password);
        }
        if let Some(key) = &spot.host_key {
            hello["hostKey"] = json!(key);
        }
        let mut tries = 0;
        loop {
            if let Ok(Ok((socket, _))) = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(&spot.url)).await {
                match talk(socket, &mut hello, &mut wanted, &clock, &tell, &mut tries).await {
                    Over::Left => return,
                    Over::Ended(why) => return tell(Event::Ended(why)),
                    Over::Dropped => {}
                }
            }
            let Some(wait) = WAITS.get(tries) else { return tell(Event::Ended("lost".into())) };
            tries += 1;
            tell(Event::Down);
            tokio::time::sleep(Duration::from_secs(*wait)).await;
        }
    });
    line
}

enum Over {
    Left,
    Ended(String),
    Dropped,
}

async fn talk<S: AsyncRead + AsyncWrite + Unpin>(mut socket: WebSocketStream<S>, hello: &mut Value, wanted: &mut UnboundedReceiver<Value>, clock: &Mutex<Clock>, tell: &impl Fn(Event), tries: &mut usize) -> Over {
    if socket.send(Message::text(hello.to_string())).await.is_err() {
        return Over::Dropped;
    }
    // eight quick pings to find the clock, then one every fifteen seconds to keep it
    let mut pings = 0;
    let mut next_ping = tokio::time::Instant::now() + Duration::from_millis(150);
    loop {
        tokio::select! {
            heard = tokio::time::timeout(QUIET, socket.next()) => {
                let words = match heard {
                    Ok(Some(Ok(Message::Text(words)))) => words,
                    Ok(Some(Ok(Message::Close(_)) | Err(_)) | None) | Err(_) => return Over::Dropped,
                    Ok(Some(Ok(_))) => continue,
                };
                // something this version can't read is skipped rather than ending the room
                let Ok(said) = serde_json::from_str::<Value>(&words) else { continue };
                match said["t"].as_str() {
                    Some("pong") => {
                        if let (Some(sent), Some(server), Ok(mut clock)) = (said["t0"].as_i64(), said["ts"].as_i64(), clock.lock()) {
                            clock.sample(sent, server, now_ms());
                        }
                        continue;
                    }
                    Some("welcome") => {
                        *tries = 0;
                        // the same seat again after a drop
                        hello["memberId"] = said["you"]["memberId"].clone();
                        if let (Some(at), Ok(mut clock)) = (said["serverNow"].as_i64(), clock.lock()) {
                            clock.seed(at, now_ms());
                        }
                    }
                    Some("host") => hello["hostKey"] = said["hostKey"].clone(),
                    Some("bye") => return Over::Ended(said["reason"].as_str().unwrap_or("ended").into()),
                    Some("members") => {
                        let me = said["members"].as_array().and_then(|m| m.iter().find(|m| m["id"] == hello["memberId"]));
                        // a host who handed the room on comes back as a guest
                        if me.is_some_and(|m| m["host"] == false) {
                            hello.as_object_mut().map(|h| h.remove("hostKey"));
                        }
                    }
                    _ => {}
                }
                tell(Event::Said(said));
            }
            say = wanted.recv() => match say {
                Some(message) => {
                    if socket.send(Message::text(message.to_string())).await.is_err() {
                        return Over::Dropped;
                    }
                }
                None => {
                    let _ = socket.close(None).await;
                    return Over::Left;
                }
            },
            _ = tokio::time::sleep_until(next_ping) => {
                pings += 1;
                next_ping = tokio::time::Instant::now() + Duration::from_millis(if pings < 8 { 150 } else { 15_000 });
                if socket.send(Message::text(json!({ "t": "ping", "t0": now_ms() }).to_string())).await.is_err() {
                    return Over::Dropped;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_trusts_quick_replies() {
        let mut clock = Clock::default();
        clock.seed(5_000, 100);
        assert_eq!(clock.server(100), Some(5_000));
        clock.sample(1_000, 11_050, 1_100);
        assert_eq!(clock.server(1_100), Some(11_100));
        // a slow one is left alone, and one that took forever even more so
        clock.sample(2_000, 99_999, 3_000);
        clock.sample(2_000, 99_999, 9_000);
        assert_eq!(clock.server(1_100), Some(11_100));
    }

    #[test]
    fn addresses_and_codes() {
        assert_eq!(clean_server("rooms.example.com/l2g/").as_deref(), Some("https://rooms.example.com"));
        assert_eq!(clean_server("http://192.168.1.4:8787").as_deref(), Some("http://192.168.1.4:8787"));
        assert!(clean_server("").is_none() && clean_server("file:///x").is_none() && clean_server("hello").is_none());
        assert_eq!(clean_code("123 456").as_deref(), Some("123456"));
        assert!(clean_code("12345").is_none() && clean_code("12345a").is_none());
        assert_eq!(socket_of("https://a.example", "123456", Some("wss://evil.example/ws")), "wss://a.example/l2g/rooms/123456/ws");
        assert_eq!(socket_of("https://a.example", "123456", Some("wss://a.example/x")), "wss://a.example/x");
    }

    async fn until(heard: &mut UnboundedReceiver<Event>, kind: &str) -> Value {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), heard.recv()).await.unwrap_or_else(|_| panic!("no {kind}")) {
                Some(Event::Said(said)) if said["t"] == kind => return said,
                Some(Event::Ended(why)) => return json!({ "ended": why }),
                _ => {}
            }
        }
    }

    #[tokio::test]
    #[ignore = "needs a mochy-server, its address in MOCHY_ROOM_SERVER and its password, pw, set"]
    async fn a_room_on_a_real_server() {
        let server = std::env::var("MOCHY_ROOM_SERVER").unwrap();
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let pw = Some("pw".to_string());
        println!("no password: {:?}", make_on(&http, &server, 4, true, None).await.err());
        println!("no such room: {:?}", join_on(&http, &server, "000000", pw.clone()).await.err());
        let host = make_on(&http, &server, 4, true, pw.clone()).await.unwrap();
        let guest = join_on(&http, &server, &host.code, pw).await.unwrap();
        let (tell, mut at_host) = unbounded_channel();
        let host = enter(host, "Roo".into(), move |e| drop(tell.send(e)));
        assert_eq!(until(&mut at_host, "welcome").await["you"]["host"], true);
        let (tell, mut at_guest) = unbounded_channel();
        let guest = enter(guest, "Ann".into(), move |e| drop(tell.send(e)));
        assert_eq!(until(&mut at_guest, "welcome").await["you"]["host"], false);
        host.send(json!({ "t": "play", "positionMs": 0, "track": { "yt": "dQw4w9WgXcQ", "title": "Song", "artists": ["A"] } }));
        let rev = until(&mut at_guest, "load").await["rev"].clone();
        host.send(json!({ "t": "ready", "rev": rev }));
        guest.send(json!({ "t": "ready", "rev": rev }));
        let (a, b) = (until(&mut at_host, "start").await, until(&mut at_guest, "start").await);
        assert!(a["atServerMs"].is_number() && a["atServerMs"] == b["atServerMs"]);
        host.send(json!({ "t": "end" }));
        assert_eq!(until(&mut at_guest, "nothing").await["ended"], "ended");
    }

    #[tokio::test]
    async fn two_devices_hear_a_song_start_together() {
        let host = host_here(4, false).await.unwrap();
        let (code, url) = (host.code.clone(), host.url.clone());
        let (tell, mut at_host) = unbounded_channel();
        let host = enter(host, "Roo".into(), move |e| drop(tell.send(e)));
        assert_eq!(until(&mut at_host, "welcome").await["you"]["host"], true);
        let (tell, mut at_guest) = unbounded_channel();
        let spot = Spot { code: code.clone(), local: true, server: String::new(), url: url.clone(), host_key: None, password: None, keeper: None };
        let guest = enter(spot, "Ann".into(), move |e| drop(tell.send(e)));
        assert_eq!(until(&mut at_guest, "welcome").await["you"]["host"], false);
        host.send(json!({ "t": "play", "positionMs": 0, "track": { "yt": "dQw4w9WgXcQ", "title": "Song", "artists": ["A"] } }));
        let rev = until(&mut at_guest, "load").await["rev"].clone();
        host.send(json!({ "t": "ready", "rev": rev }));
        guest.send(json!({ "t": "ready", "rev": rev }));
        let (a, b) = (until(&mut at_host, "start").await, until(&mut at_guest, "start").await);
        assert_eq!(a["atServerMs"], b["atServerMs"]);
        // both clocks land on the same moment
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!((host.server_now().unwrap() - guest.server_now().unwrap()).abs() < 25);
        // the wrong code isn't let in
        assert!(tokio_tungstenite::connect_async(url.replace(&code, "000000x")).await.is_err());
        host.send(json!({ "t": "end" }));
        assert_eq!(until(&mut at_guest, "nothing").await["ended"], "ended");
    }
}
