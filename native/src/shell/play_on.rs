// the device output page in the song menu, the volume, where the song plays, this computer, a paired phone it hands the song over to or a speaker on the network, and which speaker here

use super::settings_prefs::{pref_str, set_pref};
use super::sheet::{head, plain_head};
use super::{moth, volume, Shell};
use crate::audio::OutputChoice;
use crate::backend::Casting;
use crate::gfx::{Align, Rect};
use crate::theme::{bold, font, ACCENT, ACCENT_INK, LIFT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, paint, row, text, text_raw, El, Id, Painter, Ui};
use crate::widgets::{bounce, heading, hover, list_row};
use mochy_core::cast::{Kind, News, Session, Speaker};
use mochy_core::link::DeviceView;
use std::borrow::Cow;

// the speaker list is asked for again this often while the page stays open, so one plugged in shows up
const OUTPUTS_EVERY: f32 = 4.0;
const SPEAKERS_EVERY: f32 = 20.0;

// the speakers this computer has, as the backend last listed them
#[derive(Default)]
pub(crate) struct PlayOnUi {
    outputs: Vec<OutputChoice>,
    asked_at: Option<f32>,
    // speakers on the network, none until the first look comes back
    speakers: Option<Vec<Speaker>>,
    looked_at: Option<f32>,
    // the one that's starting or playing
    starting: Option<String>,
    casting: Option<Cast>,
}

struct Cast {
    session: Session,
    playing: bool,
    behind: f64,
}

impl PlayOnUi {
    pub fn found(&mut self, speakers: Vec<Speaker>) {
        self.speakers = Some(speakers);
    }

    // how many seconds later than here the network speaker plays, nothing without one
    pub fn behind(&self) -> f64 {
        self.casting.as_ref().filter(|c| c.playing).map_or(0.0, |c| c.behind)
    }
}

impl Shell {
    pub(crate) fn accept_cast(&mut self, result: Result<Casting, String>) {
        // given up on while it was starting, and dropping it hangs up
        if self.play_on.starting.is_none() {
            return;
        }
        match result {
            Ok(Casting { session, live }) => {
                self.player.send_to(Some(live));
                self.play_on.casting = Some(Cast { session, playing: false, behind: 1.5 });
            }
            Err(trouble) => {
                self.play_on.starting = None;
                self.toast(trouble);
            }
        }
    }

    pub(crate) fn stop_cast(&mut self) {
        self.play_on.starting = None;
        if self.play_on.casting.take().is_some() {
            self.player.send_to(None);
        }
    }

    pub(crate) fn tick_cast(&mut self) {
        let Some(cast) = &mut self.play_on.casting else { return };
        let mut ended = None;
        if let Ok(mut news) = cast.session.news.lock() {
            while let Ok(news) = news.try_recv() {
                match news {
                    News::Playing => {
                        cast.playing = true;
                        self.play_on.starting = None;
                    }
                    News::Behind(secs) => cast.behind = secs,
                    News::Ended(why) => ended = Some(why),
                }
            }
        }
        if let Some(why) = ended {
            // the song stays where it was, rather than suddenly coming out of the computer
            self.stop_cast();
            self.pause_playback();
            if let Some(why) = why {
                self.toast(why);
            }
        }
    }

    pub(crate) fn accept_outputs(&mut self, outputs: Vec<OutputChoice>) {
        self.play_on.outputs = outputs;
    }
}

// the speaker picked on this page, none while it follows the system's default
pub(super) fn picked_output(shell: &Shell) -> Option<String> {
    let id = pref_str(&shell.settings, &["playback", "outputDevice"], "");
    (!id.is_empty()).then(|| id.to_string())
}

// keeps the pick with the settings and moves the song onto that speaker straight away
fn pick_output(shell: &mut Shell, id: Option<String>) {
    set_pref(&mut shell.settings, &["playback", "outputDevice"], serde_json::json!(id.clone().unwrap_or_default()));
    shell.backend.update_settings(shell.settings.clone());
    shell.player.set_output(id);
}

// the paired devices this computer can play on, a tv only ever follows its own phone so it's left out
fn targets(shell: &Shell) -> Vec<DeviceView> {
    let Some(state) = shell.link_state.as_ref() else { return Vec::new() };
    state.devices.iter().filter(|d| d.kind != "tv" && d.remote_control).cloned().collect()
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("sheet-back")) {
        shell.sheet.step_back();
        return;
    }
    if let Some(speaker) = shell.play_on.speakers.iter().flatten().enumerate().find(|(i, _)| ui.clicked(id_at("po-cast", *i))).map(|(_, s)| s.clone()) {
        let same = shell.play_on.casting.as_ref().is_some_and(|c| c.session.speaker == speaker) || shell.play_on.starting.as_ref() == Some(&speaker.name);
        shell.stop_cast();
        if !same {
            shell.play_on.starting = Some(speaker.name.clone());
            shell.backend.cast(speaker);
        }
        return;
    }
    if ui.clicked(id("po-out-auto")) {
        pick_output(shell, None);
        return;
    }
    if let Some(choice) = shell.play_on.outputs.iter().enumerate().find(|(i, _)| ui.clicked(id_at("po-out", *i))).map(|(_, c)| c.id.clone()) {
        pick_output(shell, Some(choice));
        return;
    }
    let steering = shell.steered().map(|r| r.id.clone());
    if ui.clicked(id("po-here")) {
        shell.stop_cast();
        if let Some(id) = steering {
            shell.backend.link_take_over(id);
        }
        return;
    }
    let Some(device) = targets(shell).into_iter().enumerate().find(|(i, _)| ui.clicked(id_at("po-device", *i))).map(|(_, d)| d) else { return };
    if steering.as_deref() == Some(device.id.as_str()) {
        return;
    }
    if !device.live {
        shell.toast(format!("{} isn't around. Open Hummoth there and try again.", device.name));
        return;
    }
    hand_over(shell, &device);
}

// what plays here moves over from the same spot in the same song, and the player steers that device from then on
fn hand_over(shell: &mut Shell, device: &DeviceView) {
    let songs = if shell.current.is_some() { shell.queue.clone() } else { Vec::new() };
    shell.backend.link_hand_over(device.id.clone(), songs, shell.index, shell.position(), !shell.playing());
}

// where a thrown song would land: the first paired device that's around, or back here when it's playing there
fn landing(shell: &Shell) -> Option<DeviceView> {
    targets(shell).into_iter().find(|d| d.live)
}

// the cover was thrown off the top of the player
pub(super) fn throw(shell: &mut Shell) {
    if let Some(id) = shell.steered().map(|r| r.id.clone()) {
        shell.backend.link_take_over(id);
        return;
    }
    if shell.current.is_none() {
        return;
    }
    match landing(shell) {
        Some(device) => {
            hand_over(shell, &device);
            shell.toast(format!("Thrown to {}.", device.name));
        }
        None => shell.toast("Open Hummoth on your other device, and you can throw songs to it.".into()),
    }
}

// what letting go does, said while the cover's pulled up
pub(super) fn throw_words(shell: &Shell) -> String {
    if shell.steered().is_some() {
        return crate::i18n::tr_str("Let go to bring it back here").to_string();
    }
    match landing(shell) {
        Some(device) => crate::i18n::tr(format!("Let go to throw it to {}", device.name).into()).into_owned(),
        None => crate::i18n::tr_str("No other device is around to catch it").to_string(),
    }
}

// somewhere the song can play
struct Place {
    me: Id,
    glyph: &'static str,
    name: String,
    note: Cow<'static, str>,
    on: bool,
    around: bool,
}

// where the places stand round the record, this one at its foot, and any more than these go in the list under it
const SPOTS: [(f32, f32); 5] = [(0.5, 0.86), (0.17, 0.2), (0.83, 0.2), (0.84, 0.62), (0.16, 0.62)];
const MAP_H: f32 = 390.0;

pub(super) fn build<'a>(shell: &mut Shell, ui: &mut Ui, show_back: bool) -> (Vec<El<'a>>, f32) {
    let steered = shell.steered().map(|r| (r.id.clone(), r.volume.is_some()));
    let now = ui.time();
    if shell.play_on.asked_at.is_none_or(|at| now - at > OUTPUTS_EVERY) {
        shell.play_on.asked_at = Some(now);
        shell.backend.outputs();
    }
    if shell.play_on.looked_at.is_none_or(|at| now - at > SPEAKERS_EVERY) {
        shell.play_on.looked_at = Some(now);
        shell.backend.find_speakers();
    }

    let mut places = places(shell, steered.as_ref().map(|(id, _)| id.as_str()));
    let rest = places.split_off(places.len().min(SPOTS.len()));
    let mut body = vec![if show_back { head(ui, "Where should it play?") } else { plain_head("Where should it play?") }, map(shell, ui, places)];
    // a phone too old to say its volume can't be turned from here, so the slider only shows when it can do something
    if steered.as_ref().is_none_or(|(_, says)| *says) {
        body.push(volume::bar(shell, ui));
    }
    if steered.is_none() && shell.play_on.speakers.is_none() {
        body.push(text("Looking for speakers and TVs…", font(15.0, TEXT_SECONDARY)));
    }
    let mut list = col().w_full().no_shrink();
    for place in rest {
        let check = place.on.then(|| icon("check", 20.0, ACCENT));
        list = list.child(list_row(ui, place.me, Some(place.glyph), place.name, Some(place.note), check).opacity(if place.around { 1.0 } else { 0.5 }));
    }
    if ui.clicked(id("po-connect")) {
        shell.sheet.close();
        shell.open_settings(Some("devices"), None);
    }
    list = list.child(list_row(ui, id("po-connect"), Some("link"), "Connect another device", Some(crate::i18n::tr_str("Your phone and PC can share music and control each other.").into()), None));
    body.push(list);
    // which of this computer's speakers it plays on, only while it plays here itself
    if steered.is_none() && !shell.play_on.outputs.is_empty() {
        body.push(heading("Speakers here").margin(16.0, 0.0, 0.0, 0.0));
        body.push(speaker_list(shell, ui));
    }
    (body, 640.0)
}

// this device first, then the paired ones, then what's on the network
fn places(shell: &Shell, steering: Option<&str>) -> Vec<Place> {
    let say = |words: &'static str| Cow::Borrowed(crate::i18n::tr_str(words));
    let here = shell.link_state.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| crate::i18n::tr_str(if shell.phone { "This iPhone" } else { "This PC" }).into());
    let casting = shell.play_on.casting.is_some();
    let glyph = |kind: &str| if kind == "desktop" { "computer" } else { "phone" };
    let mut all = vec![Place { me: id("po-here"), glyph: if shell.phone { "phone" } else { "computer" }, name: here, note: say("Right here"), on: steering.is_none() && !casting, around: true }];
    for (i, device) in targets(shell).into_iter().enumerate() {
        let on = steering == Some(device.id.as_str());
        let note = if on { "Playing there" } else if device.live { "Tap to send" } else { "Not around" };
        all.push(Place { me: id_at("po-device", i), glyph: glyph(&device.kind), name: device.name, note: say(note), on, around: device.live });
    }
    for (i, speaker) in shell.play_on.speakers.iter().flatten().enumerate().filter(|_| steering.is_none()) {
        let on = shell.play_on.casting.as_ref().is_some_and(|c| c.session.speaker == *speaker);
        let (glyph, kind) = match speaker.kind {
            Kind::Chromecast(_) => ("tv", "Chromecast"),
            Kind::Dlna(_) => ("speaker", "Speaker"),
        };
        let starting = shell.play_on.starting.as_ref() == Some(&speaker.name);
        all.push(Place { me: id_at("po-cast", i), glyph, name: speaker.name.clone(), note: say(if starting { "Starting…" } else if on { "Tap to stop" } else { kind }), on: on || starting, around: true });
    }
    all
}

// the record in the middle with a string to every place, and the one it plays on hums
fn map<'a>(shell: &mut Shell, ui: &mut Ui, places: Vec<Place>) -> El<'a> {
    let me = id("po-map");
    let wide = ui.rect(me).map_or(if shell.phone { 345.0 } else { 412.0 }, |r| r.w);
    let cover = super::sound::cover(shell, 104.0);
    let moving = shell.playing() || shell.steered().is_some();
    if moving {
        ui.keep_moving();
    }
    let (time, turn) = (if moving { ui.time() } else { 0.0 }, moth::turned(shell));
    let spots: Vec<(f32, f32, bool)> = places.iter().zip(SPOTS).map(|(p, (x, y))| (x, y, p.on)).collect();
    let strings = paint(move |p: &mut Painter<'_>, r: Rect| {
        let look = moth::colours(p.scene);
        let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.44);
        for (x, y, on) in spots {
            let (dx, dy) = (r.x + x * r.w - cx, r.y + y * r.h - 14.0 - cy);
            let far = dx.hypot(dy).max(1.0);
            let (ux, uy) = (dx / far, dy / far);
            let points: Vec<(f32, f32)> = (0..=40)
                .map(|k| {
                    let u = k as f32 / 40.0;
                    let q = 58.0 + (far - 36.0 - 58.0) * u;
                    let sway = if on { (std::f32::consts::PI * u).sin() * (u * 14.0 - time * 8.0).sin() * 5.0 } else { 0.0 };
                    (cx + ux * q - uy * sway, cy + uy * q + ux * sway)
                })
                .collect();
            p.scene.path(&points, if on { 2.0 } else { 1.0 }, if on { look.figure } else { look.ink.with_alpha(0.17) });
        }
        moth::disc(p.scene, &[cover.map(|c| (c, 1.0))], (cx, cy), 52.0, turn);
    });
    let mut map = div().id(me).w_full().h(MAP_H).no_shrink().child(strings.absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    for (place, (x, y)) in places.into_iter().zip(SPOTS) {
        let lit = hover(ui, place.me);
        let press = bounce(ui, place.me, 1.05, 0.94);
        let on = ui.flag(crate::ui::sub(place.me, 3), place.on, 0.3);
        let round = row().size(54.0, 54.0).radius(27.0).center().no_shrink().bg(LIFT.with_alpha(LIFT.a + 0.08 * lit).lerp(ACCENT, on)).child(icon(place.glyph, 23.0, if on > 0.5 { ACCENT_INK } else { TEXT }));
        let words = |words: Cow<'static, str>, style: crate::gfx::TextStyle| text_raw(words, style.lines(1).align(Align::Center)).w_full();
        map = map.child(
            col().id(place.me).absolute(Some(y * MAP_H - 41.0), None, None, Some(x * wide - 58.0)).w(116.0).gap(3.0).align_center().scale(press).opacity(if place.around { 1.0 } else { 0.5 })
                .child(round)
                .child(words(place.name.into(), bold(14.5, TEXT)))
                .child(words(place.note, font(14.0, TEXT_SECONDARY))),
        );
    }
    map
}

// automatic first, then every speaker, with a check on the one picked
fn speaker_list<'a>(shell: &Shell, ui: &mut Ui) -> El<'a> {
    let picked = picked_output(shell);
    let in_use = shell.player.output_id();
    // a picked speaker that's unplugged isn't listed, and the default plays until it's back
    let unplugged = picked.as_ref().is_some_and(|p| !shell.play_on.outputs.iter().any(|c| c.id == *p));
    let auto = if unplugged { "Your speaker is unplugged, so this plays until it's back" } else { "Whatever this device uses" };
    let check = |on: bool| on.then(|| icon("check", 20.0, ACCENT));
    let mut list = col().w_full().no_shrink().child(list_row(ui, id("po-out-auto"), Some("sparkles"), "Automatic", Some(crate::i18n::tr_str(auto).into()), check(picked.is_none())));
    for (i, choice) in shell.play_on.outputs.iter().enumerate() {
        let note = (in_use.as_deref() == Some(choice.id.as_str())).then(|| crate::i18n::tr_str("Playing").into());
        list = list.child(list_row(ui, id_at("po-out", i), Some("speaker"), choice.name.clone(), note, check(picked.as_deref() == Some(choice.id.as_str()))));
    }
    list
}
