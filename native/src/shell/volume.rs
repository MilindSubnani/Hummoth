// the full player's volume, a speaker disc that opens into a tall pill slider when it's tapped or dragged, with the level beside it

use super::Shell;
use crate::gfx::Color;
use crate::theme::{bold, font, ACCENT, SURFACE_HOVER, TEXT, TEXT_SECONDARY};
use crate::ui::{div, icon, id, row, text, El, Ui};
use crate::widgets::hover;

// a drag on a steered phone's volume goes over this often, so it isn't a request every frame
const SEND_EVERY: f32 = 0.12;
// the dragged level stays on the slider this long after letting go, until the phone's own answer catches up
const HOLD_WANTED: f32 = 1.5;

pub(crate) struct VolumeUi {
    // the saved volume has been read once, after that this window's own changes win over late settings replies
    restored: bool,
    // where a steered phone's volume was dragged to, when it last went over, and how long to keep showing it
    wanted: Option<f32>,
    sent_at: f32,
    wanted_until: f32,
    // the device output page's bar moved in this drag, kept apart from the pill so neither settles the other's drag
    bar_unsaved: bool,
    // the bottom bar's horizontal slider drag state and pre-mute memory
    mini_unsaved: bool,
    prev_volume: f32,
    // whether the volume was at zero last time, and whether that is what paused the song
    silent: bool,
    paused_by_mute: bool,
}

impl Default for VolumeUi {
    fn default() -> Self {
        Self {
            restored: false,
            wanted: None,
            sent_at: 0.0,
            wanted_until: 0.0,
            bar_unsaved: false,
            mini_unsaved: false,
            prev_volume: 0.7,
            silent: false,
            paused_by_mute: false,
        }
    }
}

impl Shell {
    // the level saved last time comes back on the first settings that land
    pub(crate) fn restore_volume(&mut self) {
        if self.volume.restored {
            return;
        }
        self.volume.restored = true;
        self.player.set_volume(self.settings.player_volume as f32);
    }

    // the volume is the app's own, the same for every song, and it's kept with the settings for next launch
    pub(crate) fn save_volume(&mut self) {
        self.settings.player_volume = self.player.volume() as f64;
        self.backend.update_settings(self.settings.clone());
    }

    // with pause when muted on, the song stops as the volume reaches zero and carries on when it comes back up
    pub(crate) fn follow_mute(&mut self) {
        let silent = self.steer.is_none() && self.player.volume() <= 0.0 && super::settings_prefs::pref_bool(&self.settings, &["playback", "pauseOnMute"], false);
        if silent == self.volume.silent {
            return;
        }
        self.volume.silent = silent;
        if silent {
            self.volume.paused_by_mute = self.playing();
            if self.playing() {
                self.pause_playback();
            }
        } else if std::mem::take(&mut self.volume.paused_by_mute) && !self.playing() {
            self.resume_or_retry();
        }
    }

    // the level the slider shows, a steered phone's when it says, otherwise this computer's
    pub(crate) fn shown_volume(&self) -> f32 {
        match self.steered().and_then(|r| r.volume) {
            Some(theirs) => self.volume.wanted.unwrap_or(theirs),
            None => self.player.volume(),
        }
    }

    // moves this computer's volume, or the steered phone's a few times a second while the drag goes on
    fn move_volume(&mut self, level: f32, now: f32) {
        if self.steered().and_then(|r| r.volume).is_none() {
            self.player.set_volume(level);
            return;
        }
        self.volume.wanted = Some(level);
        self.volume.wanted_until = now + HOLD_WANTED;
        if now - self.volume.sent_at >= SEND_EVERY {
            self.volume.sent_at = now;
            self.backend.link_remote_set("volume", serde_json::json!(level));
        }
    }

    // a finished drag, the last spot goes to the phone, and this computer's own level is saved
    fn settle_volume(&mut self, now: f32) {
        match self.volume.wanted.filter(|_| self.steered().is_some()) {
            Some(level) => {
                self.volume.sent_at = now;
                self.volume.wanted_until = now + HOLD_WANTED;
                self.backend.link_remote_set("volume", serde_json::json!(level));
            }
            None => self.save_volume(),
        }
    }
}

// the same volume as a slider on the play on page
pub(super) fn bar<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let me = id("po-volume");
    let now = ui.time();
    let level = shell.shown_volume();
    let (track, moved) = crate::widgets::slider(ui, me, level, 0.0, 1.0, 0.0);
    if let Some(level) = moved {
        shell.move_volume(level, now);
        shell.volume.bar_unsaved = true;
    } else if !ui.dragging(me) && std::mem::take(&mut shell.volume.bar_unsaved) {
        shell.settle_volume(now);
    } else if !ui.dragging(me) && now > shell.volume.wanted_until {
        shell.volume.wanted = None;
    }
    let level = moved.unwrap_or(level);
    let percent = text(format!("{}%", (level * 100.0).round() as i32), font(15.0, TEXT_SECONDARY));
    crate::ui::col().w_full().no_shrink().child(row().w_full().justify_between().child(text("Volume", bold(16.0, TEXT))).child(percent)).child(track)
}

// compact horizontal mute button + slider for the docked bottom player bar
pub(super) fn mini<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let mute_id = id("pill-mute");
    let bar_id = id("pill-volume");
    let now = ui.time();

    if ui.clicked(mute_id) {
        let cur = shell.shown_volume();
        let next = if cur <= 0.001 {
            shell.volume.prev_volume.clamp(0.1, 1.0)
        } else {
            shell.volume.prev_volume = cur;
            0.0
        };
        shell.move_volume(next, now);
        shell.settle_volume(now);
    }

    if ui.dragging(bar_id) || ui.clicked(bar_id) {
        if let (Some(r), Some((px, _))) = (ui.rect(bar_id), ui.input.pointer) {
            let level = ((px - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
            if (level - shell.shown_volume()).abs() > 0.001 {
                shell.move_volume(level, now);
                shell.volume.mini_unsaved = true;
            }
        }
    } else if ui.nudged(bar_id) != 0.0 {
        shell.move_volume((shell.shown_volume() + 0.05 * ui.nudged(bar_id)).clamp(0.0, 1.0), now);
        shell.volume.mini_unsaved = true;
    } else if shell.volume.mini_unsaved {
        shell.volume.mini_unsaved = false;
        shell.settle_volume(now);
    } else if now > shell.volume.wanted_until {
        shell.volume.wanted = None;
    }

    let level = shell.shown_volume().clamp(0.0, 1.0);
    let mute_lit = hover(ui, mute_id);
    let bar_lit = hover(ui, bar_id).max(if ui.dragging(bar_id) { 1.0 } else { 0.0 });
    let speaker = if level <= 0.001 { "mute" } else { "volume" };
    let track_h = 3.0 + 2.0 * bar_lit;

    row()
        .gap(4.0)
        .align_center()
        .no_shrink()
        .child(
            row()
                .id(mute_id)
                .says(if level <= 0.001 { "Unmute" } else { "Mute" })
                .size(28.0, 28.0)
                .radius(8.0)
                .center()
                .no_shrink()
                .bg(SURFACE_HOVER.with_alpha(mute_lit))
                .child(icon(speaker, 14.0, TEXT_SECONDARY.lerp(TEXT, mute_lit))),
        )
        .child(
            div()
                .id(bar_id)
                .says(format!("{}, {} %", crate::i18n::tr_str("Volume"), (level * 100.0).round()))
                .w(72.0)
                .h(20.0)
                .no_shrink()
                .child(
                    div()
                        .absolute(Some((20.0 - track_h) * 0.5), Some(0.0), None, Some(0.0))
                        .h(track_h)
                        .radius(track_h * 0.5)
                        .bg(Color::WHITE.with_alpha(0.14))
                        .clip()
                        .child(
                            div()
                                .absolute(Some(0.0), None, Some(0.0), Some(0.0))
                                .w_pct(level)
                                .bg(ACCENT.with_alpha(0.88 + 0.12 * bar_lit)),
                        ),
                ),
        )
}
