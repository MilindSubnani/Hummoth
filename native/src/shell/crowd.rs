// a page friends open by scanning a code, with one button on it that says this is fire

use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PAGE: &str = include_str!("crowd.html");
// one from each phone in this long, so nobody can lean on it
const REST: Duration = Duration::from_millis(1500);

pub(crate) struct Crowd {
    pub link: String,
    // the code's dark squares, row by row
    pub code: Vec<Vec<bool>>,
    taps: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    // taps already told to the dj
    seen: u32,
}

impl Crowd {
    // it answers for as long as this is kept, and only to those who have the link
    pub fn open(home: &str) -> Option<Self> {
        let listener = TcpListener::bind(("0.0.0.0", 0)).ok()?;
        listener.set_nonblocking(true).ok()?;
        // a random word, so the page can't be found by trying the port
        let word = mochy_core::link::secret_word();
        let link = format!("http://{home}:{}/{word}", listener.local_addr().ok()?.port());
        let drawn = qrcodegen::QrCode::encode_text(&link, qrcodegen::QrCodeEcc::Medium).ok()?;
        let code = (0..drawn.size()).map(|y| (0..drawn.size()).map(|x| drawn.get_module(x, y)).collect()).collect();
        let (taps, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (count, done) = (taps.clone(), stop.clone());
        std::thread::Builder::new()
            .name("friends".into())
            .spawn(move || {
                let last: Arc<Mutex<Vec<(IpAddr, Instant)>>> = Arc::default();
                let busy = Arc::new(());
                while !done.load(Ordering::Relaxed) {
                    let Ok((call, from)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(120));
                        continue;
                    };
                    // a party's worth of phones at once and no more
                    if Arc::strong_count(&busy) > 24 {
                        continue;
                    }
                    let (word, count, last, busy) = (word.clone(), count.clone(), last.clone(), busy.clone());
                    std::thread::spawn(move || {
                        let _ = answer(call, &word, || {
                            let mut last = last.lock().unwrap();
                            last.retain(|(_, at)| at.elapsed() < REST);
                            if last.iter().all(|(who, _)| *who != from.ip()) {
                                last.push((from.ip(), Instant::now()));
                                count.fetch_add(1, Ordering::Relaxed);
                            }
                        });
                        drop(busy);
                    });
                }
            })
            .ok()?;
        Some(Self { link, code, taps, stop, seen: 0 })
    }

    pub fn taps(&self) -> u32 {
        self.taps.load(Ordering::Relaxed)
    }

    // how many came since it was last asked
    pub fn fresh(&mut self) -> u32 {
        let all = self.taps();
        all - std::mem::replace(&mut self.seen, all)
    }
}

impl Drop for Crowd {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn answer(mut call: TcpStream, word: &str, fire: impl FnOnce()) -> std::io::Result<()> {
    call.set_nonblocking(false)?;
    call.set_read_timeout(Some(Duration::from_secs(4)))?;
    call.set_write_timeout(Some(Duration::from_secs(4)))?;
    let (mut asked, mut some, since) = (Vec::new(), [0u8; 1024], Instant::now());
    while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = call.read(&mut some)?;
        if n == 0 || asked.len() > 8192 || since.elapsed() > Duration::from_secs(8) {
            return Ok(());
        }
        asked.extend(&some[..n]);
    }
    let first = String::from_utf8_lossy(asked.split(|b| *b == b'\r').next().unwrap_or_default()).into_owned();
    let mut words = first.split(' ');
    let (how, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let (status, body) = match (how, path.strip_prefix('/').unwrap_or_default()) {
        ("GET", p) if p == word => ("200 OK", PAGE),
        ("POST", p) if p.strip_suffix("/fire") == Some(word) => {
            fire();
            ("200 OK", "")
        }
        _ => ("404 Not Found", ""),
    };
    write!(call, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}", body.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(at: &str, what: &str) -> String {
        let mut c = TcpStream::connect(at).unwrap();
        c.write_all(what.as_bytes()).unwrap();
        let mut said = String::new();
        c.read_to_string(&mut said).unwrap();
        said
    }

    #[test]
    fn friends_can_tap_fire_and_nothing_else() {
        let mut crowd = Crowd::open("127.0.0.1").unwrap();
        let (at, word) = crowd.link.trim_start_matches("http://").split_once('/').map(|(a, w)| (a.to_string(), w.to_string())).unwrap();
        assert!(word.len() >= 8 && crowd.code.len() >= 21);
        assert!(ask(&at, &format!("GET /{word} HTTP/1.1\r\n\r\n")).contains("Fire"));
        assert!(ask(&at, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        assert!(ask(&at, "POST /nope/fire HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        assert_eq!(crowd.fresh(), 0);
        // leaning on it counts once
        (0..3).for_each(|_| assert!(ask(&at, &format!("POST /{word}/fire HTTP/1.1\r\n\r\n")).starts_with("HTTP/1.1 200")));
        assert_eq!((crowd.fresh(), crowd.fresh(), crowd.taps()), (1, 0, 1));
        drop(crowd);
        std::thread::sleep(Duration::from_millis(400));
        assert!(TcpStream::connect(&at).is_err(), "it's gone when it's turned off");
    }
}
