// the shell's side of the system's media controls, keeping windows' taskbar and the iphone's lock screen in step with the player

use std::time::{Duration, Instant};

use souvlaki::{MediaControlEvent, MediaPosition, SeekDirection};

use super::Shell;
use crate::smtc::{Playback, SmtcService, Track};

// how close a seek has to land before the player's own position is trusted again
const SEEK_SETTLE: f64 = 1.2;
// a seek waits for the player this long before windows goes back to the player's position
const SEEK_HOLD: Duration = Duration::from_secs(2);
// how far windows' fast forward and rewind buttons jump
const SEEK_STEP: f64 = 10.0;

#[derive(Default)]
pub(crate) struct SmtcState {
    service: Option<SmtcService>,
    last_sent: Option<Published>,
    // where a seek is heading, shown until the player catches up so windows' bar doesn't snap back
    seek_hold: Option<(f64, Instant)>,
    // the lock screen only takes a picture from a file, so each cover is saved first; its address, then the file once it's there
    #[cfg(target_os = "ios")]
    lock_cover: (String, Option<String>),
}

// everything windows shows, kept so only real changes are sent
#[derive(Clone, PartialEq)]
struct Published {
    id: String,
    title: String,
    artist: String,
    album: String,
    cover: String,
    duration: Duration,
    playback: Playing,
    position: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Playing {
    Stopped,
    Paused,
    Playing,
}

impl Shell {
    pub fn start_smtc(&mut self, hwnd: Option<*mut std::ffi::c_void>) {
        self.smtc.service = if cfg!(windows) && hwnd.is_none() { None } else { SmtcService::start(hwnd, self.wake.clone()) };
        self.sync_smtc();
    }

    // runs what windows' media controls asked for since the last frame
    pub(crate) fn poll_smtc(&mut self) {
        let Some(service) = self.smtc.service.as_ref() else { return };
        let events = service.events();
        for event in events {
            match event {
                _ if self.profiles.gate => {}
                MediaControlEvent::Play => self.resume_or_retry(),
                MediaControlEvent::Pause => self.pause_playback(),
                MediaControlEvent::Toggle => self.toggle_play(),
                MediaControlEvent::Stop => self.stop_playback(),
                MediaControlEvent::Next => self.next(),
                MediaControlEvent::Previous => self.previous(),
                MediaControlEvent::Seek(direction) => self.smtc_jump(direction, SEEK_STEP),
                MediaControlEvent::SeekBy(direction, amount) => self.smtc_jump(direction, amount.as_secs_f64()),
                MediaControlEvent::SetPosition(MediaPosition(position)) => {
                    let target = position.as_secs_f64().max(0.0);
                    self.seek(target);
                    self.smtc.seek_hold = Some((target, Instant::now()));
                }
                MediaControlEvent::SetVolume(volume) => {
                    self.player.set_volume(volume.clamp(0.0, 1.0) as f32);
                    self.save_volume();
                }
                _ => {}
            }
        }
    }

    // sends windows what it should show, only when something really changed
    pub(crate) fn sync_smtc(&mut self) {
        if self.smtc.service.is_none() {
            return;
        }
        let next = self.smtc_snapshot();
        if self.smtc.last_sent.as_ref() == Some(&next) {
            return;
        }
        let metadata_changed = self.smtc.last_sent.as_ref().is_none_or(|prev| {
            prev.id != next.id
                || prev.title != next.title
                || prev.artist != next.artist
                || prev.album != next.album
                || prev.cover != next.cover
                || prev.duration != next.duration
        });
        #[cfg(target_os = "ios")]
        if next.playback == Playing::Playing && self.smtc.last_sent.as_ref().is_none_or(|prev| prev.playback != Playing::Playing) {
            crate::ios::activate();
        }
        self.smtc.last_sent = Some(next.clone());
        let Some(service) = self.smtc.service.as_mut() else { return };
        if metadata_changed {
            service.set_metadata(Track {
                title: &next.title,
                artist: &next.artist,
                album: &next.album,
                cover: &next.cover,
                duration: (next.duration > Duration::ZERO).then_some(next.duration),
            });
        }
        service.set_playback(match next.playback {
            Playing::Stopped => Playback::Stopped,
            Playing::Paused => Playback::Paused(next.position as f64),
            Playing::Playing => Playback::Playing(next.position as f64),
        });
    }

    fn smtc_jump(&mut self, direction: SeekDirection, amount: f64) {
        let offset = match direction {
            SeekDirection::Forward => amount,
            SeekDirection::Backward => -amount,
        };
        let duration = self.player.duration();
        let target = self.player.position().max(0.0) + offset;
        if duration > 0.0 && target >= duration {
            self.next();
        } else {
            let target = target.max(0.0);
            self.seek(target);
            self.smtc.seek_hold = Some((target, Instant::now()));
        }
    }

    // the position to report, holding a fresh seek's target and noticing when the song changed
    fn resolve_smtc_position(&mut self, song_id: &str, playback: Playing) -> f64 {
        let prev_id = self.smtc.last_sent.as_ref().map(|sent| sent.id.as_str()).unwrap_or("");
        if song_id != prev_id {
            self.smtc.seek_hold = None;
        }
        if playback == Playing::Stopped {
            self.smtc.seek_hold = None;
            return 0.0;
        }
        let actual = self.player.position().max(0.0);
        if let Some((target, at)) = self.smtc.seek_hold {
            if (actual - target).abs() <= SEEK_SETTLE || at.elapsed() > SEEK_HOLD {
                self.smtc.seek_hold = None;
                return actual;
            }
            return target;
        }
        actual
    }

    #[cfg(target_os = "ios")]
    fn lock_cover(&mut self, url: String) -> String {
        if self.smtc.lock_cover.0 != url {
            self.smtc.lock_cover = (url.clone(), None);
            if !url.is_empty() {
                self.backend.lock_cover(url);
            }
        }
        self.smtc.lock_cover.1.clone().unwrap_or_default()
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn accept_lock_cover(&mut self, url: String, file: String) {
        if self.smtc.lock_cover.0 == url {
            self.smtc.lock_cover.1 = Some(file);
        }
    }

    fn smtc_snapshot(&mut self) -> Published {
        let has_track = self.current.is_some();
        let playback = if !has_track || (!self.player.has_song() && self.play.want_now.is_none()) {
            Playing::Stopped
        } else if self.playing() {
            Playing::Playing
        } else {
            Playing::Paused
        };
        let song_id = self.current.as_ref().map(|song| song.id.clone()).unwrap_or_default();
        let position = self.resolve_smtc_position(&song_id, playback);
        let (title, artist, album, cover, song_duration) = match &self.current {
            Some(song) => (
                song.title.clone(),
                song.artists.iter().map(|artist| artist.name.trim()).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(", "),
                song.album.as_ref().map(|album| album.name.clone()).unwrap_or_default(),
                song.thumbnail.clone(),
                song.duration.filter(|secs| *secs > 0).map(|secs| secs as f64),
            ),
            None => (String::new(), String::new(), String::new(), String::new(), None),
        };
        #[cfg(target_os = "ios")]
        let cover = self.lock_cover(cover);
        let player_duration = self.player.duration();
        let duration = if player_duration.is_finite() && player_duration > 0.0 {
            player_duration
        } else {
            song_duration.unwrap_or(0.0)
        };
        Published {
            id: song_id,
            title,
            artist,
            album,
            cover,
            duration: Duration::from_secs_f64(duration.max(0.0)),
            playback,
            // whole seconds keep windows from being updated for every clock tick
            position: position.max(0.0) as u64,
        }
    }
}
