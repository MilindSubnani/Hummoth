// playing out of a chromecast, a tv or a network speaker: this app's own sound goes out live over the home network, so effects, crossfades and lyrics all stay here

pub mod chromecast;
pub mod dlna;

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{broadcast, mpsc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Chromecast(SocketAddr),
    // where its play, pause and stop orders go
    Dlna(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Speaker {
    pub name: String,
    pub kind: Kind,
}

// everything on this network that can play, looked for over a few seconds
pub async fn find(http: &reqwest::Client) -> Vec<Speaker> {
    let (casts, dlna) = tokio::join!(chromecast::find(Duration::from_secs(4)), dlna::find(http, Duration::from_secs(4)));
    let mut all: BTreeMap<String, Speaker> = BTreeMap::new();
    // a tv that does both is better off as a chromecast
    for speaker in dlna.into_iter().chain(casts) {
        all.insert(speaker.name.to_lowercase(), speaker);
    }
    all.into_values().collect()
}

// the sound as one endless wav file for whoever has its address
pub struct Live {
    pub rate: u32,
    sound: broadcast::Sender<Arc<[u8]>>,
    port: u16,
    secret: String,
    door: tokio::task::JoinHandle<()>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.door.abort();
    }
}

// whether a caller is on the home network, which on a few networks means an outside looking address right beside this device's own
pub(crate) fn neighbour(caller: IpAddr, own: Option<IpAddr>) -> bool {
    match (caller.to_canonical(), own.map(|o| o.to_canonical())) {
        (IpAddr::V4(ip), _) if ip.is_private() || ip.is_loopback() || ip.is_link_local() => true,
        (IpAddr::V4(ip), Some(IpAddr::V4(own))) => ip.octets()[..3] == own.octets()[..3],
        (IpAddr::V6(ip), _) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        _ => false,
    }
}

// a wav header for two channels of 16 bits with no end in sight
fn wav_header(rate: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend(b"RIFF");
    h.extend(u32::MAX.to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend(1u16.to_le_bytes());
    h.extend(2u16.to_le_bytes());
    h.extend(rate.to_le_bytes());
    h.extend((rate * 4).to_le_bytes());
    h.extend(4u16.to_le_bytes());
    h.extend(16u16.to_le_bytes());
    h.extend(b"data");
    h.extend((u32::MAX - 36).to_le_bytes());
    h
}

impl Live {
    pub async fn open(rate: u32) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.map_err(|e| format!("Couldn't share the sound on this network ({e})."))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        // a few seconds of slack, after which a speaker that's stopped listening skips ahead
        let (sound, _) = broadcast::channel(256);
        let secret = uuid::Uuid::new_v4().simple().to_string();
        let (tell, path) = (sound.clone(), format!("/{secret}.wav"));
        let door = tokio::spawn(async move {
            while let Ok((stream, from)) = listener.accept().await {
                if neighbour(from.ip(), stream.local_addr().ok().map(|a| a.ip())) {
                    tokio::spawn(serve(stream, path.clone(), rate, tell.subscribe()));
                }
            }
        });
        Ok(Self { rate, sound, port, secret, door })
    }

    pub fn push(&self, pcm: Vec<u8>) {
        let _ = self.sound.send(pcm.into());
    }

    pub fn listeners(&self) -> usize {
        self.sound.receiver_count()
    }

    // the address a speaker at `to` can reach this device by
    pub async fn url_for(&self, to: IpAddr) -> Result<String, String> {
        let lost = |_| "Couldn't find a way to that speaker.".to_string();
        let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.map_err(lost)?;
        probe.connect((to, 9)).await.map_err(lost)?;
        let own = probe.local_addr().map_err(lost)?.ip();
        Ok(format!("http://{own}:{}/{}.wav", self.port, self.secret))
    }
}

async fn serve(mut stream: TcpStream, path: String, rate: u32, mut sound: broadcast::Receiver<Arc<[u8]>>) -> Option<()> {
    let _ = stream.set_nodelay(true);
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await.ok()?.ok()?;
        if n == 0 || head.len() > 8192 {
            return None;
        }
        head.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&head);
    let mut first = head.lines().next()?.split(' ');
    let (method, asked) = (first.next()?, first.next()?);
    if asked != path || !matches!(method, "GET" | "HEAD") {
        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.ok()?;
        return None;
    }
    let answer = "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nCache-Control: no-store\r\nAccept-Ranges: none\r\nAccess-Control-Allow-Origin: *\r\ntransferMode.dlna.org: Streaming\r\nConnection: close\r\n\r\n";
    stream.write_all(answer.as_bytes()).await.ok()?;
    if method == "HEAD" {
        return None;
    }
    stream.write_all(&wav_header(rate)).await.ok()?;
    // a second and a half of silence up front, which fills the speaker's buffer at once instead of making people wait for it
    stream.write_all(&vec![0u8; rate as usize * 4 * 3 / 2]).await.ok()?;
    loop {
        match sound.recv().await {
            Ok(pcm) => stream.write_all(&pcm).await.ok()?,
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

pub enum News {
    Playing,
    // how far behind this device the speaker is, in seconds
    Behind(f64),
    // it stopped, or someone took it over, with why when there's a reason to give
    Ended(Option<String>),
}

// a speaker that's playing, which stops when this is dropped
pub struct Session {
    pub speaker: Speaker,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    pub news: Arc<Mutex<mpsc::UnboundedReceiver<News>>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

pub fn start(http: reqwest::Client, speaker: Speaker, live: Arc<Live>, wake: impl Fn() + Send + Sync + 'static) -> Session {
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let (tell, news) = mpsc::unbounded_channel();
    let to = speaker.kind.clone();
    tokio::spawn(async move {
        let say = |news: News| {
            let _ = tell.send(news);
            wake();
        };
        let ended = match &to {
            Kind::Chromecast(at) => chromecast::play(*at, &live, &say, stopped).await,
            Kind::Dlna(control) => dlna::play(&http, control, &live, &say, stopped).await,
        };
        say(News::Ended(ended.err()));
    });
    Session { speaker, stop: Some(stop), news: Arc::new(Mutex::new(news)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_home_network_gets_in() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(neighbour(ip("192.168.1.7"), None) && neighbour(ip("::ffff:10.0.0.4"), None) && neighbour(ip("fe80::1"), None));
        assert!(neighbour(ip("192.0.2.9"), Some(ip("192.0.2.2"))));
        assert!(!neighbour(ip("8.8.8.8"), Some(ip("192.168.1.2"))) && !neighbour(ip("2001:db8::1"), None));
    }

    #[tokio::test]
    async fn the_sound_goes_out_as_an_endless_wav() {
        let live = Live::open(48_000).await.unwrap();
        let url = live.url_for("127.0.0.1".parse().unwrap()).await.unwrap();
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(http.get(format!("http://127.0.0.1:{}/guess.wav", live.port)).send().await.unwrap().status(), 404);
        let mut heard = http.get(&url).send().await.unwrap();
        assert_eq!(heard.headers()["content-type"], "audio/wav");
        live.push(vec![7; 400]);
        let mut got = Vec::new();
        while got.len() < 44 + 288_000 + 400 {
            got.extend_from_slice(&tokio::time::timeout(Duration::from_secs(5), heard.chunk()).await.unwrap().unwrap().unwrap());
        }
        assert_eq!((&got[..4], &got[8..16], u32::from_le_bytes(got[24..28].try_into().unwrap())), (&b"RIFF"[..], &b"WAVEfmt "[..], 48_000));
        assert!(got[44..44 + 288_000].iter().all(|b| *b == 0) && got[44 + 288_000..].iter().all(|b| *b == 7));
        assert_eq!(live.listeners(), 1);
    }
}
