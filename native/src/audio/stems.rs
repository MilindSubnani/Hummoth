// the playing song and the one after it taken apart a few seconds ahead of the speaker, so a singer can step out and every part can be played with

use super::decode::{self, Parts};
use super::stream::StreamBuffer;
use super::Shared;
use crate::dj::split;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

// pieces of about five seconds kept ready ahead, each about three megabytes
const AHEAD: u64 = 9;

pub(crate) struct Stems {
    pub song: Arc<StreamBuffer>,
    pub rate: u32,
    frames: u64,
    // in milliseconds, with the first one that starts a bar, unknown until the song has been listened to
    pub beats: OnceLock<(Vec<f64>, usize)>,
    pub listening: AtomicBool,
    pieces: Mutex<BTreeMap<u64, Arc<Parts>>>,
    // the frame the decoder is at
    at: AtomicU64,
}

impl Stems {
    pub fn new(song: Arc<StreamBuffer>, duration: f64, rate: u32, from: u64) -> Self {
        let frames = if duration > 0.0 { (duration * f64::from(rate)) as u64 } else { u64::MAX };
        Self { song, rate, frames, beats: OnceLock::new(), listening: AtomicBool::new(false), pieces: Mutex::default(), at: AtomicU64::new(from) }
    }

    // where in its beats a moment of the song is, below zero when they aren't known
    pub fn beat(&self, ms: f64) -> f32 {
        let Some((beats, bar)) = self.beats.get() else { return -1.0 };
        let [first, .., last] = beats.as_slice() else { return -1.0 };
        let period = (last - first) / (beats.len() - 1) as f64;
        // the intro and the ending go on counting at the song's own tempo, and the count never goes below nothing
        let at = if ms < *first {
            (ms - first) / period
        } else if ms >= *last {
            (beats.len() - 1) as f64 + (ms - last) / period
        } else {
            let after = beats.partition_point(|b| *b <= ms);
            let (a, b) = (beats[after - 1], beats[after]);
            (after - 1) as f64 + (ms - a) / (b - a).max(1.0)
        };
        // counted so that every fourth one starts a bar
        let before = (first / period).ceil().max(0.0) as usize;
        (at + (before + (4 - (before + bar) % 4) % 4) as f64).max(0.0) as f32
    }

    // the voice, drums and bass from this frame on, laid into every frame of wide sound after the stereo and marked as known
    pub fn lay(&self, wide: &mut [f32], first: u64) {
        self.at.store(first, Ordering::Relaxed);
        let long = split::piece_frames(self.rate).0 as u64;
        let lean = (split::lean_frames(self.rate) / 2) as u64;
        let last = first + (wide.len() / decode::WIDE) as u64;
        // one before and one after, since the pieces lean into each other
        let near: BTreeMap<u64, Arc<Parts>> = match self.pieces.lock() {
            Ok(pieces) => pieces.range((first / long).saturating_sub(1)..=last / long + 1).map(|(k, p)| (*k, p.clone())).collect(),
            Err(_) => return,
        };
        for (n, frame) in wide.chunks_exact_mut(decode::WIDE).enumerate() {
            let at = first + n as u64;
            let (k, into) = (at / long, at % long);
            let Some(own) = near.get(&k) else { continue };
            // half and half right on the seam
            let (beside, share) = if into < lean { (k.checked_sub(1), (lean - into) as f32 / (lean * 2) as f32) } else if long - into < lean { (Some(k + 1), (lean - (long - into)) as f32 / (lean * 2) as f32) } else { (None, 0.0) };
            let mut sound = own.at(at);
            if let Some(other) = beside.and_then(|k| near.get(&k)) {
                sound.iter_mut().zip(other.at(at)).for_each(|(a, b)| *a += (b - *a) * share);
            }
            frame[2..8].copy_from_slice(&sound);
            frame[8] = 1.0;
        }
    }

    pub fn put(&self, piece: u64, parts: Parts) {
        if let Ok(mut pieces) = self.pieces.lock() {
            pieces.insert(piece, Arc::new(parts));
        }
    }

    pub fn has(&self, frame: u64) -> bool {
        self.pieces.lock().is_ok_and(|p| p.contains_key(&(frame / split::piece_frames(self.rate).0 as u64)))
    }

    // the next piece worth making, and how many pieces from now it's needed
    fn wants(&self, ahead: u64) -> Option<(u64, u64)> {
        let long = split::piece_frames(self.rate).0 as u64;
        let now = self.at.load(Ordering::Relaxed) / long;
        let mut pieces = self.pieces.lock().ok()?;
        // what's far behind or was ahead of a place the song has left makes room
        pieces.retain(|k, _| *k + 1 >= now && *k <= now + AHEAD + 1);
        // a piece the song will have gone past by the time it's made is left out
        let soon = (self.at.load(Ordering::Relaxed) + (split::pace().min(1.5) * 0.8 * long as f32) as u64) / long;
        (soon..=now + ahead.max(1)).find(|k| k * long < self.frames && !pieces.contains_key(k)).map(|k| (k, k - now))
    }
}

// one thread that stays ahead of the songs for as long as somebody is singing or playing along
pub(crate) fn work(shared: Weak<Shared>) {
    loop {
        let Some((songs, on)) = shared.upgrade().map(|s| (s.stems.lock().map(|l| l.clone()).unwrap_or_default(), s.touch.on())) else { return };
        if !on || songs.is_empty() {
            return;
        }
        let Some((song, piece, away)) = songs.iter().enumerate().find_map(|(n, s)| s.wants(if n == 0 { AHEAD } else { 0 }).map(|(k, away)| (s.clone(), k, away))) else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let wanted = || shared.upgrade().is_some_and(|s| s.touch.on() && s.stems.lock().is_ok_and(|l| l.iter().any(|x| Arc::ptr_eq(x, &song))));
        let began = Instant::now();
        match decode::piece(song.song.clone(), song.rate, piece, wanted) {
            Some(parts) => {
                song.put(piece, parts);
                // only the first ones are in a hurry, and a phone in a pocket is stopped for keeping its processor busy
                if away > 1 {
                    std::thread::sleep(began.elapsed());
                }
            }
            None => std::thread::sleep(Duration::from_millis(300)),
        }
    }
}
