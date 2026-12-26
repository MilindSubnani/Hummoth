// naming the song playing nearby: rings going out from the middle while it listens, then the song's name or another try

use super::settings_prefs::animations_enabled;
use super::{moth, Shell, Tab};
use crate::gfx::{Align, Color, Fill, Rect, Scene, TextSystem};
use crate::theme::{font, title, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, row, text_raw, Ui};
use crate::widgets::{go, icon_button};
use std::f32::consts::PI;

#[derive(Clone, Default, PartialEq)]
pub(crate) enum Ear {
    #[default]
    Shut,
    Listening,
    Heard { title: String, artist: String },
    Missed(String),
}

impl Shell {
    pub(super) fn start_hearing(&mut self) {
        // the song playing here would be the one it hears
        self.paused_to_hear = self.playing() && self.steer.is_none();
        if self.paused_to_hear {
            self.pause_playback();
        }
        self.ear = Ear::Listening;
        self.backend.hear();
    }

    // an answer after the page was shut only puts the music back on
    pub(super) fn heard(&mut self, answer: Ear) {
        if std::mem::take(&mut self.paused_to_hear) {
            self.resume_or_retry();
        }
        if self.ear == Ear::Listening {
            self.ear = answer;
        }
    }
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let anim = animations_enabled(&shell.settings);
    let open = ui.flag(id("ear"), shell.ear != Ear::Shut, if anim { 0.35 } else { 0.0 });
    if open < 0.001 {
        return;
    }
    if ui.clicked(id("ear-close")) {
        shell.ear = Ear::Shut;
    }
    if ui.clicked(id("ear-again")) {
        shell.start_hearing();
    }
    if let (true, Ear::Heard { title, artist }) = (ui.clicked(id("ear-find")), shell.ear.clone()) {
        shell.ear = Ear::Shut;
        shell.full_open = false;
        shell.tab = Tab::Search;
        shell.close_route();
        shell.close_artist();
        shell.snapshot_search(format!("{title} {artist}").trim());
    }
    let full = Rect::new(0.0, 0.0, w, h);
    let look = moth::colours(scene);
    scene.push_opacity(open);
    moth::room(scene, full, &look, (w * 0.5, h * 0.38), (560.0, 560.0));
    // it covers the page, so nothing under it is pressed
    ui.render(scene, text_system, div().id(id("ear-back")).w_full().h_full(), full);

    let live = shell.ear == Ear::Listening;
    let time = if anim { ui.time() } else { 0.0 };
    if live && anim {
        ui.keep_moving();
    }
    let center = (w * 0.5, h * 0.4);
    let reach = (w * 0.42).min(h * 0.24).min(190.0);
    for k in 0..9 {
        let q = (time * if live { 0.5 } else { 0.0 } + k as f32 / 9.0).fract();
        let ink = if k % 3 == 0 { look.second } else { look.figure }.with_alpha((if live { 0.8 } else { 0.4 }) * (1.0 - q));
        let half = 1.15 - q * 0.5;
        scene.arc(center, 74.0 + q * reach, 0.0, half, 1.5, ink);
        scene.arc(center, 74.0 + q * reach, PI, half, 1.5, ink);
    }
    let r = 62.0 + if live { (time * 7.0).sin() * 3.0 } else { 0.0 };
    let ball = Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0);
    scene.soft(ball.translate(0.0, 12.0), r, 22.0, Color::BLACK.with_alpha(0.4));
    scene.fill(ball, r, Fill::Radial { center: (center.0 - r * 0.26, center.1 - r * 0.36), radius: (r * 1.2, r * 1.2), inner: look.second, outer: look.figure, eased: true });
    for k in -3i32..4 {
        let l = if live { 8.0 + 14.0 * (time * 6.0 + k as f32 * 1.3).sin().abs() } else { [6.0, 11.0, 17.0, 21.0, 17.0, 11.0, 6.0][(k + 3) as usize] };
        scene.fill(Rect::new(center.0 + k as f32 * 10.0 - 1.5, center.1 - l, 3.0, l * 2.0), 1.5, look.on);
    }

    let mid = |words: String, size: f32| text_raw(words, title(size, TEXT).align(Align::Center).lines(3)).w_full();
    let soft = |words: String| text_raw(words, font(16.5, TEXT_SECONDARY).align(Align::Center)).w_full().margin(10.0, 0.0, 22.0, 0.0);
    let say = |words: &'static str| crate::i18n::tr_str(words).to_string();
    let body = match &shell.ear {
        Ear::Heard { title, artist } => col().child(mid(title.clone(), 28.0)).child(soft(artist.clone()))
            .child(row().w_full().gap(10.0).justify_center().child(go(ui, id("ear-find"), "Find it", true)).child(go(ui, id("ear-again"), "Listen again", false))),
        Ear::Missed(why) => col().child(mid(say("No luck"), 28.0)).child(soft(crate::i18n::tr(why.clone().into()).into_owned()))
            .child(row().w_full().justify_center().child(go(ui, id("ear-again"), "Listen again", true))),
        _ => col().child(mid(say("Listening…"), 26.0)).child(soft(say("Keep it near the music. Only a fingerprint of the song is sent, never the recording."))),
    };
    let wide = (w - 56.0).min(420.0);
    ui.render(scene, text_system, body.w_full(), Rect::new((w - wide) * 0.5, center.1 + 74.0 + reach.min(110.0) + 20.0, wide, 220.0));
    let close = icon_button(ui, id("ear-close"), "close", (22.0, 22.0), 44.0, 1.0);
    ui.render(scene, text_system, row().child(close), Rect::new(16.0, shell.insets.top + 10.0, 60.0, 44.0));
    scene.pop_opacity();
}
