// the way sound gets to a speaker on the network: while a tap is open the speaker here goes quiet and what it would have played is sent on instead

use mochy_core::cast::Live;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Tap {
    on: AtomicBool,
    rate: AtomicU32,
    ring: Mutex<Option<rtrb::Producer<[f32; 2]>>>,
}

impl Tap {
    // called with every block on its way to the speaker, which it takes the sound out of
    pub fn take(&self, out: &mut [f32], channels: usize, rate: u32) {
        if !self.on.load(Ordering::Acquire) {
            return;
        }
        self.rate.store(rate, Ordering::Relaxed);
        // the other side only ever holds this for the moment a tap opens or closes, and the speaker mustn't wait even that long
        if let Ok(mut ring) = self.ring.try_lock() {
            if let Some(ring) = ring.as_mut() {
                for frame in out.chunks_exact(channels) {
                    let _ = ring.push([frame[0], frame[(channels - 1).min(1)]]);
                }
            }
        }
        out.fill(0.0);
    }

    // sends the sound to live until the switch it gives back is turned off
    pub fn open(self: &Arc<Self>, live: Arc<Live>) -> Arc<AtomicBool> {
        let (put, mut take) = rtrb::RingBuffer::new(96_000);
        if let Ok(mut ring) = self.ring.lock() {
            *ring = Some(put);
        }
        self.on.store(true, Ordering::Release);
        let running = Arc::new(AtomicBool::new(true));
        let (tap, stop) = (self.clone(), running.clone());
        std::thread::spawn(move || {
            let (started, mut sent) = (Instant::now(), 0u64);
            let mut fit = Fit::default();
            while stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(20));
                let mut frames = Vec::new();
                while let Ok(frame) = take.pop() {
                    frames.push(frame);
                }
                let from = tap.rate.load(Ordering::Relaxed);
                let mut pcm = fit.run(&frames, if from == 0 { live.rate } else { from }, live.rate);
                sent += pcm.len() as u64 / 4;
                // with no song loaded nothing comes out here, and a speaker that hears nothing at all hangs up
                let due = (started.elapsed().as_secs_f64() * f64::from(live.rate)) as u64;
                if frames.is_empty() && due > sent + u64::from(live.rate) / 5 {
                    pcm.resize(((due - sent) * 4) as usize, 0);
                    sent = due;
                }
                if !pcm.is_empty() {
                    live.push(pcm);
                }
            }
        });
        running
    }

    pub fn close(&self, running: &AtomicBool) {
        running.store(false, Ordering::Release);
        self.on.store(false, Ordering::Release);
        if let Ok(mut ring) = self.ring.lock() {
            *ring = None;
        }
    }
}

// two channels at one rate turned into 16 bit samples at another, straight through when they're the same
#[derive(Default)]
struct Fit {
    phase: f64,
    last: [f32; 2],
}

impl Fit {
    fn run(&mut self, frames: &[[f32; 2]], from: u32, to: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(frames.len() * 4);
        let mut put = |frame: [f32; 2]| frame.iter().for_each(|s| out.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
        if from == to {
            frames.iter().for_each(|f| put(*f));
            return out;
        }
        let step = f64::from(from) / f64::from(to);
        for frame in frames {
            while self.phase < 1.0 {
                let t = self.phase as f32;
                put([0, 1].map(|c| self.last[c] + (frame[c] - self.last[c]) * t));
                self.phase += step;
            }
            self.phase -= 1.0;
            self.last = *frame;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_rate_keeps_the_length_and_the_sound() {
        let tone: Vec<[f32; 2]> = (0..96_000).map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / 96_000.0).sin() * 0.5, 0.25]).collect();
        let mut fit = Fit::default();
        let out: Vec<u8> = tone.chunks(700).flat_map(|c| fit.run(c, 96_000, 48_000)).collect();
        assert!((out.len() as i64 / 4 - 48_000).abs() <= 1);
        let at = |i: usize| i16::from_le_bytes([out[i * 4], out[i * 4 + 1]]) as f32 / 32767.0;
        let wanted = (1_000.0 * 440.0 * std::f32::consts::TAU / 48_000.0f32).sin() * 0.5;
        assert!((at(1_000) - wanted).abs() < 0.04, "{} {wanted}", at(1_000));
        assert_eq!(Fit::default().run(&[[1.0, -1.0]], 48_000, 48_000), [0xff, 0x7f, 0x01, 0x80]);
    }

    #[test]
    fn the_speaker_here_goes_quiet_only_while_the_tap_is_open() {
        let tap = Tap::default();
        let mut block = [0.5; 8];
        tap.take(&mut block, 2, 48_000);
        assert_eq!(block, [0.5; 8]);
        let (put, mut take) = rtrb::RingBuffer::new(16);
        *tap.ring.lock().unwrap() = Some(put);
        tap.on.store(true, Ordering::Release);
        tap.take(&mut block, 4, 48_000);
        assert_eq!((block, take.pop(), take.pop(), take.pop().is_err()), ([0.0; 8], Ok([0.5; 2]), Ok([0.5; 2]), true));
    }
}
