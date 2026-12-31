// playback, the song downloads into memory, a decoder thread turns it into samples and the speaker plays them from a ring

mod decode;
pub mod eq;
pub mod fx;
pub mod mic;
pub mod mixer;
pub mod room;
mod output;
pub(crate) mod stems;
pub mod stream;
mod tap;
pub(crate) mod touch;

pub use output::{devices as output_devices, OutputChoice};

use decode::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use stream::StreamBuffer;

pub(crate) use decode::{listen, listen_voice};

pub(crate) fn verify_download(path: std::path::PathBuf) -> Result<(), String> {
    let buffer = StreamBuffer::from_file(path).ok_or("Couldn't open the downloaded audio.")?;
    decode::verify(buffer)
}

// half a second of sound queued ahead of the speaker
const RING_SECONDS: f32 = 0.5;

// how often the default output is checked, so plugging in headphones moves the sound over before anyone notices
const DEVICE_CHECK: Duration = Duration::from_millis(400);
// how often a picked speaker that's unplugged is looked for again, listing every speaker is slow on some systems
const PICKED_CHECK: Duration = Duration::from_secs(10);

// a speaker the system hasn't asked for sound in this long is treated as gone and opened again
// (the system asks every ~10 ms, paused or not, so this is a long gap)
const SPEAKER_SILENT: Duration = Duration::from_millis(1500);
// shorter than that, just enough to tell a speaker that stopped asking from one that's asking with nothing to give
const SPEAKER_IDLE: Duration = Duration::from_millis(500);

// a new output that isn't ready yet (bluetooth headphones the system made default a moment early) is tried again this often
const OUTPUT_RETRY: Duration = Duration::from_millis(250);
// and given up on after this long, with an error the player can show
const OUTPUT_GIVE_UP: Duration = Duration::from_secs(20);

// a song whose speaker went away and couldn't be opened again yet, kept at the second it was on
struct Stalled {
    at: f64,
    since: Instant,
    tried: Instant,
}

// what the symphonia decoder opened, written once per track for the stream info sheet
#[derive(Clone, Debug, Default)]
pub struct DecodedMeta {
    pub codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<usize>,
    pub bit_depth: Option<u32>,
    pub resampled_from: Option<u32>,
    pub resampled_to: Option<u32>,
}

// snapshot of the active decoder, resampler, dsp and speaker output for stream info
#[derive(Clone, Debug)]
pub struct AudioStats {
    pub decoded: DecodedMeta,
    pub output_device: Option<String>,
    pub output_rate: u32,
    pub output_channels: usize,
    pub volume: f32,
    pub eq_bands: Option<usize>,
    pub crossfade_secs: f32,
}

// what the decoder, the speaker and the ui share, all without locks except the rare error
pub(crate) struct Shared {
    // where the sound goes while it plays on a network speaker instead
    pub tap: Arc<tap::Tap>,
    pub touch: Arc<touch::Touch>,
    // the playing song's parts and the next one's, kept ahead of the speaker while they're wanted
    pub stems: Mutex<Vec<Arc<stems::Stems>>>,
    pub paused: AtomicBool,
    // the volume as f32 bits, while each song's own loudness evening is applied by the decoder
    pub gain: AtomicU32,
    pub playback_rate: AtomicU32,
    // the pitch everything is moved to, 1 being the song's own
    pub tune: AtomicU32,
    pub measure_theme_audio: AtomicBool,
    pub theme_audio: AtomicU32,
    // frames the speaker has played since the position was last set
    pub played: AtomicU64,
    pub load_generation: AtomicU64,
    pub loaded_generation: AtomicU64,
    // where in the song that counting started, in milliseconds
    pub base_ms: AtomicU64,
    // set by the decoder after a seek or a new song, and the speaker drops everything queued and clears it
    pub flush: AtomicBool,
    pub decoded_all: AtomicBool,
    pub ended: AtomicBool,
    // the output frame where the next song begins (none is the u64 max) and the speaker's word that it got there
    pub switch_at: AtomicU64,
    pub switched: AtomicBool,
    // where in the next song that is, in milliseconds, for one that comes in partway
    pub switch_base: AtomicU64,
    // the dj has two songs going and the next hasn't settled yet
    pub mixing: AtomicBool,
    // the way they really go over, which isn't always the way it was planned
    pub on_air: Mutex<Option<crate::dj::plan::Mix>>,
    // the power of what the speaker is playing right now as f32 bits, for telling the room's noise from it
    pub loud: AtomicU32,
    pub crossfade_ms: AtomicU32,
    // the sound output went away (unplugged, switched off), so the player opens it again
    pub lost: AtomicBool,
    // counts the speaker's calls for sound, a count that stops moving means the system quietly stopped playing us
    pub beats: AtomicU64,
    pub error: Mutex<Option<String>>,
    pub decoded: Mutex<DecodedMeta>,
    pub eq: eq::EqControl,
    pub fx: fx::FxControl,
    // long quiet stretches are left out while this is on, and each cut (or a bent tempo's gain or loss) is noted where it falls in the output so the position stays right
    pub skip_silence: AtomicBool,
    pub cuts: Mutex<Vec<(u64, i64)>>,
    // every frame the speaker has taken since it opened, counted the way the decoder counts what it puts in
    pub consumed: AtomicU64,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            tap: Arc::default(),
            touch: Arc::default(),
            stems: Mutex::default(),
            paused: AtomicBool::new(false),
            gain: AtomicU32::new(1.0f32.to_bits()),
            playback_rate: AtomicU32::new(1.0f32.to_bits()),
            tune: AtomicU32::new(1.0f32.to_bits()),
            measure_theme_audio: AtomicBool::new(false),
            theme_audio: AtomicU32::new(0),
            played: AtomicU64::new(0),
            load_generation: AtomicU64::new(0),
            loaded_generation: AtomicU64::new(0),
            base_ms: AtomicU64::new(0),
            flush: AtomicBool::new(false),
            decoded_all: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            switch_at: AtomicU64::new(u64::MAX),
            switched: AtomicBool::new(false),
            switch_base: AtomicU64::new(0),
            mixing: AtomicBool::new(false),
            on_air: Mutex::new(None),
            loud: AtomicU32::new(0),
            crossfade_ms: AtomicU32::new(0),
            lost: AtomicBool::new(false),
            beats: AtomicU64::new(0),
            error: Mutex::new(None),
            decoded: Mutex::new(DecodedMeta::default()),
            eq: eq::EqControl::default(),
            fx: fx::FxControl::default(),
            skip_silence: AtomicBool::new(false),
            cuts: Mutex::new(Vec::new()),
            consumed: AtomicU64::new(0),
        }
    }
}

impl Shared {
    // frames left out of this song before the one playing now
    fn cut_so_far(&self) -> i64 {
        let consumed = self.consumed.load(Ordering::Acquire);
        let began = consumed.saturating_sub(self.played.load(Ordering::Acquire));
        self.cuts.lock().map_or(0, |cuts| cuts.iter().filter(|(at, _)| *at > began && *at <= consumed).map(|(_, frames)| frames).sum())
    }

    pub fn fail(&self, message: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(message);
        }
    }
}

// a song handed to the player with its bytes, its length and its loudness evening
#[derive(Clone)]
struct Song {
    source: Arc<StreamBuffer>,
    duration: f64,
    gain: f32,
    mix: Option<decode::Mixed>,
}

pub struct Player {
    shared: Arc<Shared>,
    commands: Option<Sender<Command>>,
    output: Option<output::Output>,
    current: Option<Song>,
    queued: Option<Song>,
    volume: f32,
    transfer_muted: bool,
    eq: eq::EqSettings,
    fx: fx::FxSettings,
    mixer: Option<mixer::Mixer>,
    device_checked: Instant,
    // the speaker's beat count last seen and when it last moved
    heard: (u64, Instant),
    // the speaker picked on the device output page, none follows the system's default
    preferred: Option<String>,
    picked_checked: Instant,
    // set while the output is being opened again after a switch failed, so the song carries on from the same second
    stalled: Option<Stalled>,
    // turned off to bring the sound back from a network speaker
    tapped: Option<Arc<AtomicBool>>,
    // takes songs apart while someone sings or plays along
    splitting: Option<std::thread::JoinHandle<()>>,
    // held while a build up with its singer left out is on, letting go of it calls it off
    winding: Option<decode::PartsSlot>,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn set_playback_rate(&self, rate: f32) {
        let rate = if rate.is_finite() { rate.clamp(0.5, 2.0) } else { 1.0 };
        self.shared.playback_rate.store(rate.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn set_tune(&self, tune: f32) {
        self.shared.tune.store(if tune.is_finite() { tune.clamp(0.33, 3.0) } else { 1.0 }.to_bits(), Ordering::Relaxed);
    }

    pub fn playback_rate(&self) -> f32 {
        f32::from_bits(self.shared.playback_rate.load(Ordering::Relaxed))
    }

    pub(crate) fn measure_theme_audio(&self, enabled: bool) {
        self.shared.measure_theme_audio.store(enabled, Ordering::Relaxed);
    }

    pub(crate) fn theme_audio(&self) -> [f32; 4] {
        let levels = self.shared.theme_audio.load(Ordering::Relaxed).to_le_bytes();
        levels.map(|level| f32::from(level) / 255.0)
    }

    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared::default()),
            commands: None,
            output: None,
            current: None,
            queued: None,
            volume: 1.0,
            transfer_muted: false,
            eq: eq::EqSettings::default(),
            fx: fx::FxSettings::default(),
            mixer: None,
            device_checked: Instant::now(),
            heard: (0, Instant::now()),
            preferred: None,
            picked_checked: Instant::now(),
            stalled: None,
            tapped: None,
            splitting: None,
            winding: None,
        }
    }

    // the sound goes out live over the network from here on, and comes back to this speaker with none
    pub fn send_to(&mut self, live: Option<Arc<mochy_core::cast::Live>>) {
        if let Some(running) = self.tapped.take() {
            self.shared.tap.close(&running);
        }
        self.tapped = live.map(|live| self.shared.tap.open(live));
    }

    // plays on this speaker from now on, the song carrying on from where it was, and none goes back to the system's default
    pub fn set_output(&mut self, preferred: Option<String>) {
        if self.preferred == preferred {
            return;
        }
        self.preferred = preferred;
        if self.output.is_some() {
            self.reopen();
        }
    }

    // the speaker in use right now, the stream info and the device output page say it
    pub fn output_id(&self) -> Option<String> {
        self.output.as_ref().and_then(|o| o.device.as_ref()).map(|d| d.to_string())
    }

    // starts a downloaded (or downloading) song from the top, and loudness_db is youtube's measure used to even songs out
    pub fn load(&mut self, source: Arc<StreamBuffer>, duration: f64, loudness_db: Option<f64>) {
        self.load_at(source, duration, loudness_db, 0.0);
    }

    pub fn load_at(&mut self, source: Arc<StreamBuffer>, duration: f64, loudness_db: Option<f64>, position: f64) {
        let position = if duration > 0.0 { position.clamp(0.0, (duration - 0.05).max(0.0)) } else { position.max(0.0) };
        self.start(Song { source, duration, gain: evening(loudness_db), mix: None }, position);
    }

    // starts the song that was queued to follow right now from its top, false when there wasn't one
    pub fn play_queued(&mut self) -> bool {
        match self.queued.take() {
            Some(song) => {
                self.start(song, 0.0);
                true
            }
            None => false,
        }
    }

    fn start(&mut self, song: Song, position: f64) {
        let waiting = self.stalled.take();
        if let Err(e) = self.ensure_output() {
            // an output that's mid-switch (bluetooth the system made default a moment early) gets the same retries as a playing song
            let now = Instant::now();
            let since = waiting.map_or(now, |s| s.since);
            if since.elapsed() >= OUTPUT_GIVE_UP {
                self.shared.fail(e);
                return;
            }
            self.let_go(Some(&song.source));
            self.shared.paused.store(false, Ordering::Release);
            self.current = Some(song);
            self.stalled = Some(Stalled { at: position, since, tried: now });
            return;
        }
        if let Ok(mut e) = self.shared.error.lock() {
            *e = None;
        }
        self.let_go(Some(&song.source));
        self.shared.paused.store(false, Ordering::Release);
        self.shared.switched.store(false, Ordering::Release);
        self.send_load(&song, position);
        self.current = Some(song);
    }

    // the song that follows, faded into (or joined with no gap) when this one ends
    pub fn queue_next(&mut self, source: Arc<StreamBuffer>, duration: f64, loudness_db: Option<f64>) {
        self.queue(Song { source, duration, gain: evening(loudness_db), mix: None });
    }

    // the song that follows, brought in the way the dj planned it
    pub fn queue_mix(&mut self, source: Arc<StreamBuffer>, duration: f64, loudness_db: Option<f64>, mix: crate::dj::plan::Mix, tone: (f32, f32), extras: Vec<(Arc<StreamBuffer>, Option<f64>, crate::dj::extras::Extra)>) {
        let gain = evening(loudness_db);
        let ours = self.current.as_ref().map_or(1.0, |s| s.gain);
        let trim = (mix.level + 20.0 * (ours / gain).log10()).clamp(-6.0, 6.0);
        let parts: [decode::PartsSlot; 2] = Default::default();
        let fine = decode::FineSlot::default();
        if let Some(ours) = self.source().filter(|_| mix.hands.is_some() || mix.spare.is_some()) {
            // well before the mix, on a thread of its own, and given up on when the plan changes
            let (mix, slots, songs, rate) = (mix.clone(), parts.each_ref().map(Arc::downgrade), [ours, source.clone()], self.output.as_ref().map_or(48_000, |o| o.rate));
            let sound = self.commands.clone();
            // the playing song as it really sounds, for a singer to be taken out of it
            let playing = self.current.as_ref().map(|s| (s.source.clone(), s.gain, s.mix.as_ref().map(|m| m.tone)));
            // how loud each of the others is beside the playing song
            let extras: Vec<_> = extras.into_iter().map(|(song, loudness, extra)| (song, 20.0 * evening(loudness).log10(), extra)).collect();
            let fine = Arc::downgrade(&fine);
            std::thread::spawn(move || {
                let own = playing.as_ref().map_or((1.0, None), |p| (p.1, p.2));
                if let Some((from, to)) = mix.spare {
                    let at = |beat: f32| mix.out_start + f64::from(beat) * mix.out_beat;
                    let [ours, _] = songs;
                    if let (Some(singer), Some(sound)) = (decode::apart_singer(ours, rate, at(from), at(to), false, own, slots[0].clone()), &sound) {
                        crate::diag::log(&format!("the dj keeps the singer out of the drop at {:.0} s", at(mix.length) / 1000.0));
                        let _ = sound.send(Command::Singer(singer));
                    }
                    return;
                }
                decode::ready_parts(&mix, &slots, songs, rate);
                if let [Some(ours), Some(theirs)] = slots.each_ref().map(Weak::upgrade) {
                    if let Some(settled) = ours.get().zip(theirs.get()).and_then(|(a, b)| decode::settle(&mix, [a, b])) {
                        crate::diag::log(&format!("the dj changes singers {}", if settled.cut { "mid-line, there was no breath" } else { "between two lines" }));
                        if let (Some(ring), Some(sound)) = (ours.get().and_then(|p| decode::ring_out(&mix, &settled, p, rate, own.0, slots[0].clone())), &sound) {
                            let _ = sound.send(Command::Over(ring));
                        }
                        if let Some(fine) = fine.upgrade() {
                            let _ = fine.set(settled);
                        }
                    }
                }
                // how fast this device is at it, for when someone's log says a set didn't sound right
                crate::diag::log(&format!("the dj took two songs apart, {:.2} s for each second", crate::dj::split::pace()));
                for (song, level, extra) in extras {
                    crate::diag::log(&format!("the dj slips in a bit of another song: {:?} at {:.0} s", extra.kind, extra.at / 1000.0));
                    if let Some((over, sound)) = decode::make_over(song, &extra, rate, level, playing.clone(), slots[0].clone()).zip(sound.as_ref()) {
                        let _ = sound.send(Command::Over(over));
                    }
                }
            });
        }
        self.queue(Song { source, duration, gain, mix: Some(decode::Mixed { mix, tone, trim, parts, fine }) });
    }

    fn queue(&mut self, song: Song) {
        self.send(Command::Queue { buffer: song.source.clone(), gain: song.gain, duration: song.duration, mix: song.mix.clone() });
        self.queued = Some(song);
    }

    // winds the playing song up over sixteen beats and lets it go
    pub fn build_up(&self, at: f64, beat: f64, bar: f32, softly: bool) {
        self.send(Command::BuildUp { at, beat, bar, softly });
    }

    // the same with the song's own singer left out of it, singing on as the band is wound up, for one that's still far enough away
    pub fn build_up_under(&mut self, at: f64, beat: f64, bar: f32) {
        let Some(song) = self.source() else { return };
        let own = self.current.as_ref().map_or((1.0, None), |s| (s.gain, s.mix.as_ref().map(|m| m.tone)));
        let (rate, sound) = (self.output.as_ref().map_or(48_000, |o| o.rate), self.commands.clone());
        let token = decode::PartsSlot::default();
        let until = Arc::downgrade(&token);
        self.winding = Some(token);
        std::thread::spawn(move || {
            let singer = decode::apart_singer(song, rate, at, at + beat * f64::from(bar) * 4.0, true, own, until);
            let Some(sound) = sound else { return };
            let softly = singer.is_none();
            if let Some(singer) = singer {
                let _ = sound.send(Command::Singer(singer));
            }
            let _ = sound.send(Command::BuildUp { at, beat, bar, softly });
        });
    }

    // what taking the two songs apart said about their lines: where they are, and that one would be cut after all
    pub(crate) fn mix_lines(&self) -> Option<(bool, [(f64, f64, Vec<crate::dj::lines::Line>); 2])> {
        self.queued.as_ref()?.mix.as_ref()?.fine.get().map(|f| (f.cut, f.lines.clone()))
    }

    // the next song is coming in or still settling
    pub fn mixing(&self) -> bool {
        self.shared.mixing.load(Ordering::Acquire)
    }

    // the hand-over that's being heard, once it has begun
    pub(crate) fn on_air(&self) -> Option<crate::dj::plan::Mix> {
        self.shared.on_air.lock().ok()?.clone().filter(|_| self.mixing())
    }

    pub fn hear_the_room(&self, room: &mut room::Room) {
        room.start(self.shared.clone());
    }

    pub(crate) fn touch(&self) -> &touch::Touch {
        &self.shared.touch
    }

    // called on every frame, on while someone sings or plays along: keeps the playing song and the next one taken apart ahead of the speaker
    // the id is given when the song's beats are wanted too
    pub(crate) fn keep_apart(&mut self, on: bool, beats_of: Option<&str>) {
        if on != self.shared.touch.on() {
            self.shared.touch.turn(on);
        }
        let rate = self.output.as_ref().map_or(0, |o| o.rate);
        let now = (self.position() * f64::from(rate)) as u64;
        let songs: Vec<(Arc<StreamBuffer>, f64)> = [&self.current, &self.queued].into_iter().flatten().map(|s| (s.source.clone(), s.duration)).collect();
        let Ok(mut held) = self.shared.stems.lock() else { return };
        if rate == 0 || !on {
            // the playing song's are kept a while, for someone who only stepped out
            held.retain(|h| rate > 0 && songs.first().is_some_and(|(s, _)| Arc::ptr_eq(s, &h.song)));
            return;
        }
        if held.len() != songs.len() || !held.iter().zip(&songs).all(|(h, (s, _))| h.rate == rate && Arc::ptr_eq(&h.song, s)) {
            *held = songs.iter().enumerate().map(|(n, (song, duration))| held.iter().find(|h| h.rate == rate && Arc::ptr_eq(&h.song, song)).cloned().unwrap_or_else(|| Arc::new(stems::Stems::new(song.clone(), *duration, rate, if n == 0 { now } else { 0 })))).collect();
        }
        if let (Some(id), Some(stems)) = (beats_of, held.first()) {
            if let Some([first, .., last]) = stems.beats.get().map(|b| b.0.as_slice()) {
                self.shared.touch.tempo(((last - first) / 1000.0 / (stems.beats.get().map_or(2, |b| b.0.len()) - 1) as f64) as f32);
            }
            if !stems.listening.swap(true, Ordering::Relaxed) {
                let (stems, id) = (stems.clone(), id.to_string());
                std::thread::spawn(move || {
                    let heard = crate::dj::known::heard(&id).or_else(|| listen(stems.song.clone()));
                    if let Some(heard) = heard.filter(|h| h.steady()) {
                        let bar = heard.bars.first().copied().unwrap_or(0);
                        let _ = stems.beats.set((heard.beats, bar));
                    }
                });
            }
        }
        drop(held);
        if self.splitting.as_ref().is_none_or(std::thread::JoinHandle::is_finished) {
            let shared = Arc::downgrade(&self.shared);
            self.splitting = std::thread::Builder::new().name("hummoth-parts".into()).spawn(move || stems::work(shared)).ok();
        }
    }

    // the parts are ready for what's playing now
    pub(crate) fn taken_apart(&self) -> bool {
        let rate = self.output.as_ref().map_or(48_000, |o| o.rate);
        let at = (self.position() * f64::from(rate)) as u64;
        self.shared.stems.lock().is_ok_and(|s| s.first().is_some_and(|s| s.has(at)))
    }

    // the bytes of the playing song, for the dj to listen to
    pub fn source(&self) -> Option<Arc<StreamBuffer>> {
        self.current.as_ref().map(|s| s.source.clone())
    }

    pub fn unqueue(&mut self) {
        if self.queued.take().is_some() {
            self.send(Command::Unqueue);
        }
    }

    // true once, when the speaker has moved on to the queued song by itself
    pub fn take_switched(&mut self) -> bool {
        if !self.shared.switched.swap(false, Ordering::AcqRel) {
            return false;
        }
        if let Some(next) = self.queued.take() {
            self.current = Some(next);
        }
        true
    }

    pub fn stop(&mut self) {
        self.stalled = None;
        self.let_go(None);
        self.send(Command::Stop);
    }

    // drops the playing and queued songs and stops their downloads, so the decoder is never left waiting on a song nobody wants
    fn let_go(&mut self, keep: Option<&Arc<StreamBuffer>>) {
        for song in [self.current.take(), self.queued.take()].into_iter().flatten() {
            if keep.is_none_or(|k| !Arc::ptr_eq(k, &song.source)) {
                song.source.abandon();
            }
        }
    }

    // throws away the speaker and the decoder, and the next song opens new ones the way reopening the app would
    pub fn reset(&mut self) {
        self.stop();
        self.shared = self.fresh_shared();
        self.commands = None;
        self.output = None;
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Release);
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.load(Ordering::Acquire)
    }

    pub fn seek(&mut self, seconds: f64) {
        self.request_seek(seconds, None);
    }

    pub fn seek_for_handoff(&mut self, seconds: f64) -> mpsc::Receiver<bool> {
        let (result, receiver) = mpsc::channel();
        self.request_seek(seconds, Some(result));
        receiver
    }

    fn request_seek(&mut self, seconds: f64, result: Option<Sender<bool>>) {
        let seconds = seconds.clamp(0.0, self.duration().max(0.0));
        if let Some(stalled) = &mut self.stalled {
            stalled.at = seconds;
        }
        self.shared.ended.store(false, Ordering::Release);
        self.send(Command::Seek(seconds, result));
    }

    // the equalizer takes effect within one audio callback, with no gap in the sound
    pub fn set_eq(&mut self, settings: eq::EqSettings) {
        self.eq = settings.clone();
        self.shared.eq.set(settings);
    }

    pub fn set_fx(&mut self, settings: fx::FxSettings) {
        self.fx = settings.clone();
        self.shared.fx.set(settings);
    }

    // the mix belongs to the engine, so it outlives any one speaker
    pub fn set_mixer(&mut self, mixer: mixer::Mixer) {
        mixer.apply(self.mixer.as_ref());
        if self.mixer.is_some() || mixer.enabled {
            self.mixer = Some(mixer);
        }
    }

    pub fn set_skip_silence(&self, on: bool) {
        self.shared.skip_silence.store(on, Ordering::Release);
    }

    pub fn set_crossfade(&self, seconds: f32) {
        self.shared.crossfade_ms.store((seconds.clamp(0.0, 12.0) * 1000.0) as u32, Ordering::Release);
    }

    pub fn crossfade(&self) -> f32 {
        self.shared.crossfade_ms.load(Ordering::Acquire) as f32 / 1000.0
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.shared.gain.store(self.effective_volume().to_bits(), Ordering::Release);
    }

    pub fn mute_transfer(&mut self, muted: bool) {
        self.transfer_muted = muted;
        self.shared.gain.store(self.effective_volume().to_bits(), Ordering::Release);
    }

    fn effective_volume(&self) -> f32 {
        if self.transfer_muted { 0.0 } else { self.volume }
    }

    // seconds into the song, from what the speaker has actually played
    pub fn position(&self) -> f64 {
        if let Some(stalled) = &self.stalled {
            return stalled.at;
        }
        if self.current.is_none() {
            return 0.0;
        }
        let rate = self.output.as_ref().map_or(48_000, |o| o.rate) as f64;
        let base = self.shared.base_ms.load(Ordering::Acquire) as f64 / 1000.0;
        let position = base + (self.shared.played.load(Ordering::Acquire) as i64 + self.shared.cut_so_far()).max(0) as f64 / rate;
        let duration = self.duration();
        if duration > 0.0 { position.min(duration) } else { position }
    }

    pub fn duration(&self) -> f64 {
        self.current.as_ref().map_or(0.0, |s| s.duration)
    }

    pub fn has_song(&self) -> bool {
        self.current.is_some()
    }

    // waiting for a sound output to come back, so the song isn't stuck, only silent until it does
    pub fn output_stalled(&self) -> bool {
        self.stalled.is_some()
    }

    // the speaker hasn't asked for sound lately (it asks every ~10 ms even with nothing to play), so a song that isn't moving is the output's fault, not the download's
    pub fn speaker_idle(&self) -> bool {
        self.output.is_none() || self.heard.1.elapsed() >= SPEAKER_IDLE
    }

    // active audio path numbers for the stream info sheet
    pub fn stats(&self) -> Option<AudioStats> {
        let out = self.output.as_ref()?;
        let decoded = self.shared.decoded.lock().ok().map(|d| d.clone()).unwrap_or_default();
        Some(AudioStats {
            decoded,
            output_device: out.device_name.clone(),
            output_rate: out.rate,
            output_channels: out.channels,
            volume: self.volume,
            eq_bands: self.eq.enabled.then_some(self.eq.bands.len()),
            crossfade_secs: self.crossfade(),
        })
    }

    // a song is loaded and asked to play, but nothing has reached the speaker yet
    pub fn buffering(&self) -> bool {
        self.current.is_some() && !self.paused() && !self.has_played_samples() && self.error().is_none()
    }

    pub fn has_played_samples(&self) -> bool {
        self.shared.loaded_generation.load(Ordering::Acquire) == self.shared.load_generation.load(Ordering::Acquire)
            && !self.shared.flush.load(Ordering::Acquire)
            && self.shared.played.load(Ordering::Acquire) > 0
    }

    // true once, when the song has played to its end
    pub fn take_ended(&self) -> bool {
        self.shared.ended.swap(false, Ordering::AcqRel)
    }

    pub fn error(&self) -> Option<String> {
        let failed_download = self.current.as_ref().is_some_and(|s| s.source.failed() && s.source.len() == 0);
        let message = self.shared.error.lock().ok().and_then(|e| e.clone());
        message.or_else(|| failed_download.then(|| "Couldn't play this song. Check your connection and try again.".to_string()))
    }

    // opens the sound output again when it went away, went quiet or the system's default output changed, true when it did
    pub fn keep_output_alive(&mut self) -> bool {
        if self.output.is_none() {
            return self.retry_stalled();
        }
        let lost = self.shared.lost.load(Ordering::Acquire) || self.speaker_went_quiet();
        let moved = !lost && self.device_checked.elapsed() >= DEVICE_CHECK && {
            self.device_checked = Instant::now();
            self.should_move()
        };
        if !lost && !moved {
            return false;
        }
        self.reopen()
    }

    // the speaker in use isn't the right one, the picked one is plugged back in, or nothing is picked and the system's default changed
    fn should_move(&mut self) -> bool {
        let current = self.output_id();
        if let Some(picked) = self.preferred.clone() {
            if current.as_deref() == Some(picked.as_str()) {
                return false;
            }
            if self.picked_checked.elapsed() >= PICKED_CHECK {
                self.picked_checked = Instant::now();
                if output::has_device(&picked) {
                    return true;
                }
            }
        }
        let now = output::default_device().map(|d| d.to_string());
        now.is_some() && current != now
    }

    // a switch that left no output open is tried again every second, so the song isn't stuck silent until it's started over
    fn retry_stalled(&mut self) -> bool {
        let Some(stalled) = &self.stalled else { return false };
        if stalled.tried.elapsed() < OUTPUT_RETRY {
            return false;
        }
        if stalled.since.elapsed() >= OUTPUT_GIVE_UP {
            self.stalled = None;
            self.shared.fail("Couldn't open the sound output. Check your speakers or headphones.".to_string());
            return false;
        }
        self.reopen()
    }

    // the speaker opened again from scratch, with the song and the one queued after it carrying on where they were
    fn reopen(&mut self) -> bool {
        let at = self.position();
        self.shared = self.fresh_shared();
        self.commands = None;
        self.output = None;
        if self.ensure_output().is_err() {
            if self.current.is_some() {
                let now = Instant::now();
                let since = self.stalled.as_ref().map_or(now, |s| s.since);
                self.stalled = Some(Stalled { at, since, tried: now });
            }
            return false;
        }
        self.stalled = None;
        if let Some(song) = self.current.clone() {
            self.send_load(&song, at);
        }
        if let Some(next) = self.queued.clone() {
            self.send(Command::Queue { buffer: next.source, gain: next.gain, duration: next.duration, mix: next.mix });
        }
        true
    }

    // the system stopped asking for sound without any error, which some wakes and output switches do, and every song would then sit at zero
    fn speaker_went_quiet(&mut self) -> bool {
        let beats = self.shared.beats.load(Ordering::Relaxed);
        if beats != self.heard.0 {
            self.heard = (beats, Instant::now());
            return false;
        }
        self.heard.1.elapsed() >= SPEAKER_SILENT
    }

    // a new shared block keeping the volume, pause, crossfade and eq, so an old decoder thread winding down can't touch the new one's numbers
    fn fresh_shared(&self) -> Arc<Shared> {
        // a song taken apart stays so when only the speaker changed
        let stems = self.shared.stems.lock().map(|s| s.clone()).unwrap_or_default();
        let fresh = Arc::new(Shared { touch: self.shared.touch.clone(), stems: Mutex::new(stems), ..Shared::default() });
        fresh.paused.store(self.paused(), Ordering::Release);
        fresh.gain.store(self.effective_volume().to_bits(), Ordering::Release);
        fresh.crossfade_ms.store(self.shared.crossfade_ms.load(Ordering::Acquire), Ordering::Release);
        fresh.eq.set(self.eq.clone());
        fresh.fx.set(self.fx.clone());
        fresh.skip_silence.store(self.shared.skip_silence.load(Ordering::Acquire), Ordering::Release);
        fresh
    }

    fn send(&self, command: Command) {
        if let Some(c) = &self.commands {
            let _ = c.send(command);
        }
    }

    fn send_load(&self, song: &Song, position: f64) {
        let position = if song.duration > 0.0 { position.min((song.duration - 0.05).max(0.0)) } else { position };
        let generation = self.shared.load_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.send(Command::Load { buffer: song.source.clone(), gain: song.gain, duration: song.duration, position, generation });
    }

    // the speaker and the decoder thread start with the first song, not with the app
    fn ensure_output(&mut self) -> Result<(), String> {
        if self.output.is_some() {
            return Ok(());
        }
        let (send, receive) = mpsc::channel();
        let shared = self.shared.clone();
        let mut producer = None;
        let output = output::open(shared.clone(), self.preferred.as_deref(), |rate, channels| {
            let capacity = ((rate as f32 * RING_SECONDS) as usize * channels).max(4096);
            let (p, c) = rtrb::RingBuffer::new(capacity);
            producer = Some(p);
            c
        })?;
        let producer = producer.ok_or("Couldn't set up playback.")?;
        let (rate, channels) = (output.rate, output.channels);
        std::thread::Builder::new()
            .name("mochy-decoder".into())
            .spawn(move || decode::run(receive, producer, shared, rate, channels))
            .map_err(|_| "Couldn't start playback. Try restarting the app.".to_string())?;
        self.commands = Some(send);
        self.output = Some(output);
        self.device_checked = Instant::now();
        self.heard = (self.shared.beats.load(Ordering::Relaxed), Instant::now());
        Ok(())
    }
}

// loudness evening, louder songs come down and quiet ones up a little, within limits
// a hand-over as a little song of its own, to be listened to, with its length in seconds
pub(crate) fn sample(mix: &crate::dj::plan::Mix, tone: (f32, f32), songs: [Arc<StreamBuffer>; 2], gains: [f32; 2]) -> Option<(Arc<StreamBuffer>, f64)> {
    const RATE: u32 = 44_100;
    let trim = (mix.level + 20.0 * (gains[0] / gains[1]).log10()).clamp(-6.0, 6.0);
    let (mut sound, ..) = decode::through(mix, tone, trim, songs, gains, RATE, 14.0)?;
    let (all, edge) = (sound.len() / 2, RATE as usize / 2);
    sound.chunks_exact_mut(2).enumerate().for_each(|(i, f)| { let g = (i.min(all - 1 - i) as f32 / edge as f32).min(1.0); f.iter_mut().for_each(|v| *v *= g) });
    let data = (sound.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    [1u16, 2].iter().for_each(|v| bytes.extend(v.to_le_bytes()));
    [RATE, RATE * 4].iter().for_each(|v| bytes.extend(v.to_le_bytes()));
    [4u16, 16].iter().for_each(|v| bytes.extend(v.to_le_bytes()));
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    sound.iter().for_each(|s| bytes.extend(((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes()));
    let song = StreamBuffer::new();
    song.push(&bytes);
    song.finish(true);
    Some((song, all as f64 / f64::from(RATE)))
}

// plays each way of doing a hand-over through without a sound, and puts the one that really sounds best first
pub(crate) fn rehearsed(mixes: &mut Vec<crate::dj::plan::Mix>, tone: (f32, f32), songs: [Arc<StreamBuffer>; 2], gains: [f32; 2]) {
    let began = std::time::Instant::now();
    let mut heard: Vec<(f32, crate::dj::plan::Mix)> = Vec::new();
    for (n, mix) in mixes.iter().enumerate() {
        let trim = (mix.level + 20.0 * (gains[0] / gains[1]).log10()).clamp(-6.0, 6.0);
        // one that couldn't be tried keeps its place behind those that could
        let judged = decode::rehearse(mix, tone, trim, songs.clone(), gains);
        // the planner knows about singers and what people wait for, so it takes more than a hair to overrule it
        // and a word cut in two spoils one whatever the beats do
        heard.push((judged.map_or(0.0, |j| j.whole()) - 0.03 * n as f32 - 0.35 * mix.rude, mix.clone()));
        crate::diag::log(&format!("the dj tried {:?} over {} beats at {:.0} s: {judged:.2?}", mix.mv, mix.length, mix.out_start / 1000.0));
    }
    heard.sort_by(|a, b| b.0.total_cmp(&a.0));
    *mixes = heard.into_iter().map(|h| h.1).collect();
    crate::diag::log(&format!("the dj tried {} ways in {:.1} s", mixes.len(), began.elapsed().as_secs_f32()));
}

pub(crate) fn evening(loudness_db: Option<f64>) -> f32 {
    loudness_db.map_or(1.0, |db| 10f32.powf(-db as f32 / 20.0).clamp(0.18, 1.4))
}
