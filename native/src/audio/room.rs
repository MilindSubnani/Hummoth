// how lively the room is, from the microphone and with our own music taken away; nothing it hears is kept or sent anywhere

use super::Shared;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Room {
    on: Arc<AtomicBool>,
    lively: Arc<AtomicU32>,
    failed: Arc<AtomicBool>,
}

impl Room {
    // 0 for a room that only has our music in it, up to 1 for one that's shouting over it
    pub fn lively(&self) -> f32 {
        f32::from_bits(self.lively.load(Ordering::Relaxed))
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    // true once when the microphone couldn't be opened
    pub fn failed(&self) -> bool {
        self.failed.swap(false, Ordering::Relaxed)
    }

    pub(crate) fn start(&mut self, shared: Arc<Shared>) {
        if self.is_on() {
            return;
        }
        *self = Self::default();
        self.on.store(true, Ordering::Relaxed);
        let (on, lively, failed) = (self.on.clone(), self.lively.clone(), self.failed.clone());
        std::thread::spawn(move || {
            #[cfg(target_os = "ios")]
            crate::ios::hearing_the_room(true);
            if listen(&shared, &on, &lively).is_none() && on.swap(false, Ordering::Relaxed) {
                failed.store(true, Ordering::Relaxed);
            }
            #[cfg(target_os = "ios")]
            crate::ios::hearing_the_room(false);
        });
    }

    pub fn stop(&self) {
        self.on.store(false, Ordering::Relaxed);
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.stop();
    }
}

fn listen(shared: &Shared, on: &AtomicBool, lively: &AtomicU32) -> Option<()> {
    let device = cpal::default_host().default_input_device()?;
    let config = device.default_input_config().ok()?;
    let (rate, channels) = (config.sample_rate() as f32, config.channels() as usize);
    // only how loud it is ever leaves the callback, never the sound
    let level = Arc::new(Mutex::new((0.0f64, 0u32)));
    // voices and clapping sit above the room's rumble and the music's bass
    let step = 1.0 - (-std::f32::consts::TAU * 500.0 / rate).exp();
    macro_rules! open {
        ($kind:ty, $fit:expr) => {{
            let (level, mut low) = (level.clone(), 0.0f32);
            let take = move |data: &[$kind], _: &cpal::InputCallbackInfo| {
                let mut sum = 0.0f64;
                for frame in data.chunks(channels) {
                    let v: f32 = $fit(&frame[0]);
                    low += step * (v - low);
                    sum += f64::from((v - low) * (v - low));
                }
                if let Ok(mut level) = level.try_lock() {
                    *level = (level.0 + sum, level.1 + (data.len() / channels) as u32);
                }
            };
            device.build_input_stream::<$kind, _, _>(config.config(), take, |_| {}, None)
        }};
    }
    let stream = match config.sample_format() {
        cpal::SampleFormat::I16 => open!(i16, |s: &i16| f32::from(*s) / 32768.0),
        cpal::SampleFormat::I32 => open!(i32, |s: &i32| *s as f32 / 2_147_483_648.0),
        _ => open!(f32, |s: &f32| *s),
    };
    let stream = stream.ok()?;
    stream.play().ok()?;
    let (mut crowd, mut nothing) = (Crowd::default(), 0);
    while on.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
        let (sum, count) = std::mem::take(&mut *level.lock().ok()?);
        // a system that says no often still opens the microphone and sends silence
        nothing = if sum <= f64::from(count) * 1e-10 { nothing + 1 } else { 0 };
        if nothing > 40 {
            return None;
        }
        if count > 0 {
            let ours = if shared.paused.load(Ordering::Relaxed) { 0.0 } else { f32::from_bits(shared.loud.load(Ordering::Relaxed)) };
            lively.store(crowd.hear((sum / f64::from(count)) as f32, ours).to_bits(), Ordering::Relaxed);
        }
    }
    Some(())
}

// how far the room is above what our own music makes of it, which is learned as the evening goes
#[derive(Default)]
struct Crowd {
    // db the room was above our music for the last two minutes
    above: VecDeque<f32>,
    now: f32,
}

impl Crowd {
    fn hear(&mut self, room: f32, ours: f32) -> f32 {
        let db = |v: f32| 10.0 * (v + 1e-9).log10();
        // our own quiet moments say nothing, since any room is louder than those
        if ours > 1e-5 {
            self.above.push_back(db(room) - db(ours));
            if self.above.len() > 600 {
                self.above.pop_front();
            }
            let mut sorted: Vec<f32> = self.above.iter().copied().collect();
            sorted.sort_unstable_by(f32::total_cmp);
            // the quietest it has been is just our music, and it takes a few seconds to know that
            let own = sorted[sorted.len() / 10];
            let extra = if sorted.len() < 25 { 0.0 } else { ((db(room) - db(ours) - own - 3.0) / 12.0).clamp(0.0, 1.0) };
            self.now += (extra - self.now) * if extra > self.now { 0.12 } else { 0.03 };
        }
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cheer_is_told_from_the_music_getting_louder() {
        let mut crowd = Crowd::default();
        let mut run = |ticks: usize, ours: f32, people: f32| (0..ticks).map(|i| crowd.hear(ours * 0.05 * (1.0 + 0.3 * (i as f32).sin()) + people, ours)).last().unwrap();
        assert!(run(100, 0.01, 0.0) < 0.1);
        // ten times the music is still only music
        assert!(run(50, 0.1, 0.0) < 0.1);
        assert!(run(30, 0.02, 0.05) > 0.5, "a cheer");
        assert!(run(200, 0.02, 0.0) < 0.15);
    }
}
