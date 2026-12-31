// joining in with the playing song: hands on the record while its parts come and go on the beat, or the singer taken out with the words on screen

use super::moth::{self, Perch};
use super::now;
use super::settings_prefs::animations_enabled;
use super::{LyricsState, Shell};
use crate::gfx::{Align, Color, Rect, Scene, TextSystem};
use crate::look::Look;
use crate::theme::{bold, font, title, ACCENT, LINE, TEXT, TEXT_SECONDARY};
use crate::transport::play_glyph;
use crate::ui::{col, div, icon, id, id_at, paint, row, text, El, Ui};
use crate::widgets::{bounce, hover, icon_button, slider, word_button};

const TOP_H: f32 = 44.0;
const SIDE: f32 = 26.0;
const PLAY_H: f32 = 256.0;
// how long a tap on scratch keeps the record in hand, in seconds
const TAP_SPIN: f32 = 1.6;
const SLIDER_H: f32 = 74.0;
// seconds of the song that go by for one radian of the record
const A_TURN: f32 = 0.3;

const PARTS: [(&str, &str); 4] = [("mic", "Voice"), ("drums", "Drums"), ("bass", "Bass"), ("music", "Music")];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Mode {
    Play,
    Sing,
}

#[derive(Clone, Copy)]
struct Hand {
    at: (f32, f32),
    spins: bool,
}

pub(crate) struct Along {
    pub mode: Option<Mode>,
    // the one it's still fading away from
    last: Mode,
    parts: [bool; 4],
    singer: f32,
    hand: Option<Hand>,
    key_echo: bool,
    key_spin: f32,
    // until when a tap spins it
    tapped: Option<f32>,
    speed: f32,
    echo: f32,
    // what the wings show of a hand, a moment behind it
    lag: f32,
    glow: f32,
    // the parts are ready where the song is now
    ready: bool,
    told: bool,
    // the screen is being kept on
    lit: bool,
}

impl Default for Along {
    fn default() -> Self {
        Self { mode: None, last: Mode::Play, parts: [true; 4], singer: 1.0, hand: None, key_echo: false, key_spin: 0.0, tapped: None, speed: 0.0, echo: 0.0, lag: 0.0, glow: 0.0, ready: false, told: false, lit: false }
    }
}

impl Along {
    fn let_go(&mut self) {
        (self.hand, self.key_echo, self.key_spin, self.tapped, self.echo) = (None, false, 0.0, None, 0.0);
    }

    // a hand has the record, so it doesn't turn by itself
    pub fn holds(&self) -> bool {
        self.key_spin != 0.0 || self.hand.is_some_and(|h| h.spins)
    }
}

// how the wings follow the song's parts and the hands on them
pub(super) struct Played {
    // how far each part's lines have taken on its own colour
    pub own: f32,
    pub levels: [f32; 4],
    pub colours: [Color; 4],
    pub lag: f32,
    pub glow: f32,
    pub beat: f32,
}

pub(crate) fn open(shell: &mut Shell, mode: Mode) {
    if shell.current.is_none() {
        return;
    }
    if shell.steer.is_some() {
        shell.say("Open this on the device that's playing.");
        return;
    }
    shell.along = Along { mode: Some(mode), last: mode, singer: if mode == Mode::Sing { 0.0 } else { 1.0 }, ready: shell.along.ready, lit: shell.along.lit, ..Along::default() };
    (shell.full_open, shell.queue_open, shell.lyrics_open) = (true, false, false);
    if !shell.playing() {
        shell.resume_or_retry();
    }
}

pub(super) fn close(shell: &mut Shell) {
    shell.along.mode = None;
    shell.along.let_go();
}

// runs while nothing's drawn too, so a singer stays out with the screen off
pub(super) fn tick(shell: &mut Shell) {
    if shell.along.mode.is_some() && (!shell.full_open || shell.steer.is_some() || shell.current.is_none()) {
        close(shell);
    }
    // nor while a playlist is got ready with the charger in, since an iphone stops an app that's behind a dark screen
    let lit = shell.along.mode.is_some() && shell.playing() || shell.ready.at_work() && crate::device::said().charging;
    if lit != shell.along.lit {
        shell.along.lit = lit;
        crate::system::keep_lit(lit);
    }
    let Some(mode) = shell.along.mode else {
        // the sound strings turn the same parts up and down for as long as they aren't where they were
        shell.player.keep_apart(shell.strings_want_parts(), None);
        shell.player.touch().rest();
        return;
    };
    let song = shell.current.as_ref().map(|s| s.id.clone());
    shell.player.keep_apart(true, song.as_deref().filter(|_| mode == Mode::Play));
    let ready = shell.player.taken_apart();
    let a = &mut shell.along;
    a.ready = ready;
    let touch = shell.player.touch();
    touch.want(a.parts);
    // quiet singing sounds louder than it measures
    touch.sing(a.singer.powf(1.5));
    if mode == Mode::Sing && ready && !a.told && a.singer < 0.03 {
        a.told = true;
        shell.say("The singer is out. Your turn.");
    }
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("along-play")) || ui.clicked(id("dj-along")) {
        open(shell, Mode::Play);
    }
    if ui.clicked(id("along-sing")) {
        open(shell, Mode::Sing);
    }
    if ui.clicked(id("along-close")) {
        close(shell);
    }
    if shell.along.mode == Some(Mode::Play) {
        if let Some(part) = (0..4).find(|p| ui.clicked(id_at("along-part", *p))) {
            flip(shell, part);
        }
        // a tap does what a hand on the moth does, for whoever can't hold or spin
        if ui.clicked(id("along-scratch")) {
            shell.along.key_spin = 1.0;
            shell.along.tapped = Some(ui.time() + TAP_SPIN);
        }
        if ui.clicked(id("along-echo")) {
            shell.along.key_echo = !shell.along.key_echo;
        }
    }
}

fn flip(shell: &mut Shell, part: usize) {
    if !shell.along.ready {
        shell.say("Still taking this song apart.");
        return;
    }
    shell.along.parts[part] = !shell.along.parts[part];
}

// a computer's keys while playing along, true when one was for this
pub(crate) fn key(shell: &mut Shell, key: &str, down: bool) -> bool {
    if shell.along.mode != Some(Mode::Play) {
        return false;
    }
    match (key, down) {
        ("1" | "2" | "3" | "4", true) => flip(shell, key.as_bytes()[0] as usize - b'1' as usize),
        ("e", _) => shell.along.key_echo = down,
        ("left", _) => shell.along.key_spin = if down { -1.0 } else { 0.0 },
        ("right", _) => shell.along.key_spin = if down { 1.0 } else { 0.0 },
        _ => return false,
    }
    true
}

// how far these screens have come in over the player
pub(super) fn shown(shell: &mut Shell, ui: &mut Ui) -> f32 {
    if let Some(mode) = shell.along.mode {
        shell.along.last = mode;
    }
    let k = ui.flag(id("along"), shell.along.mode.is_some(), if animations_enabled(&shell.settings) { 0.42 } else { 0.0 });
    // pictures don't move the clock
    if shell.full_progress.is_some() { if shell.along.mode.is_some() { 1.0 } else { 0.0 } } else { k }
}

// where the controls are and what's left above or beside them for the moth
struct Spots {
    top: f32,
    pane: Rect,
    perch: Perch,
}

fn spots(shell: &Shell, w: f32, h: f32) -> Spots {
    let sing = shell.along.last == Mode::Sing;
    if !shell.phone {
        let high = if sing { (h * 0.6 + SLIDER_H).min(h - 120.0) } else { PLAY_H + 60.0 };
        let wide = (w * 0.4).clamp(310.0, 520.0);
        let across = (h * if sing { 0.34 } else { 0.39 }).min(w * 0.24);
        return Spots { top: 10.0, pane: Rect::new((w * 0.56).min(w - wide - 40.0), (h - high) * 0.5, wide, high), perch: Perch { center: (w * 0.28, h * 0.52), across, wings: 1.0, reach: w * 0.265, loose: 0.0 } };
    }
    let (top, foot) = (shell.insets.top.max(14.0), shell.insets.bottom.max(16.0) + 8.0);
    let high = if sing { (h * 0.46).min(380.0) + SLIDER_H } else { PLAY_H };
    let pane = Rect::new(SIDE, h - foot - high, w - SIDE * 2.0, high);
    let free = pane.y - top - TOP_H;
    // the feelers reach further up than the wings do down
    let r = (w * if sing { 0.19 } else { 0.245 }).min(free / if sing { 3.8 } else { 3.25 });
    Spots { top, pane, perch: Perch { center: (w * 0.5, top + TOP_H + free * 0.54), across: r * 2.0, wings: 1.0, reach: w * 0.5, loose: 0.0 } }
}

// the cover's place on its way between the player and here
pub(super) fn perch(shell: &Shell, from: Perch, k: f32, w: f32, h: f32) -> Perch {
    let to = spots(shell, w, h).perch;
    let mix = |a: f32, b: f32| a + (b - a) * k;
    Perch { center: (mix(from.center.0, to.center.0), mix(from.center.1, to.center.1)), across: mix(from.across, to.across), wings: mix(from.wings, to.wings), reach: mix(from.reach, to.reach), loose: from.loose * (1.0 - k) }
}

pub(super) fn played(shell: &Shell, look: &Look) -> Option<Played> {
    let a = &shell.along;
    a.mode?;
    let touch = shell.player.touch();
    let posed = shell.full_progress.is_some();
    let levels = if posed { [if a.last == Mode::Sing { a.singer } else { f32::from(u8::from(a.parts[0])) }, f32::from(u8::from(a.parts[1])), f32::from(u8::from(a.parts[2])), f32::from(u8::from(a.parts[3]))] } else { touch.heard() };
    Some(Played { own: if a.last == Mode::Play { 1.0 } else { 0.0 }, levels, colours: colours(look), lag: a.lag, glow: a.glow, beat: touch.beat().unwrap_or(0.0) })
}

// the voice, drums, bass and music each in a colour of the song's
fn colours(look: &Look) -> [Color; 4] {
    [look.second, look.ink, look.third(), look.figure]
}

// a finger, the mouse or a key on the moth, turned into what the speaker should do
fn hands(shell: &mut Shell, ui: &mut Ui, held: bool, perch: &Perch) {
    let (dt, now) = (ui.dt().max(0.001), ui.time());
    let r = perch.across * 0.5;
    let at = ui.input.pointer.filter(|_| held).map(|p| (p.0 - perch.center.0, p.1 - perch.center.1));
    let a = &mut shell.along;
    let mut spun = 0.0f32;
    match (at, &mut a.hand) {
        (Some(p), None) => a.hand = Some(Hand { at: p, spins: p.0.hypot(p.1) < r * 1.12 }),
        (Some(p), Some(hand)) => {
            if hand.spins {
                // near the middle a small move would be a wild turn
                let far = p.0.hypot(p.1).max(r * 0.4);
                spun = ((hand.at.0 * p.1 - hand.at.1 * p.0) / (far * far)).clamp(-1.0, 1.0);
            }
            hand.at = p;
        }
        (None, _) => a.hand = None,
    }
    let beat = shell.player.touch().beat();
    if a.tapped.is_some_and(|until| now > until) {
        (a.tapped, a.key_spin) = (None, 0.0);
    }
    if a.key_spin != 0.0 {
        // to and fro once a beat, as a hand would
        spun = a.key_spin * (beat.unwrap_or(now * 2.0) * std::f32::consts::TAU).sin() * dt * 9.0;
    }
    a.echo = match a.hand {
        Some(hand) if !hand.spins => ((hand.at.0.hypot(hand.at.1) - r) / (r * 1.4)).clamp(0.4, 1.0),
        _ if a.key_echo => 0.8,
        _ => 0.0,
    };
    let spinning = a.holds();
    a.speed = if spinning { a.speed + (spun / dt - a.speed) * 0.5 } else { a.speed * (-dt * 10.0).exp() };
    let near = |now: f32, to: f32, k: f32| now + (to - now) * (1.0 - (-dt * k).exp());
    a.lag = near(a.lag, (a.speed * 0.05).clamp(-0.5, 0.5), 14.0);
    a.glow = near(a.glow, a.echo, if a.echo > 0.0 { 12.0 } else { 2.0 });
    let touch = shell.player.touch();
    touch.hand(spinning.then_some(a.speed * A_TURN));
    touch.ring(a.echo);
    if spinning || a.echo > 0.0 || a.lag.abs() > 0.001 || a.glow > 0.01 {
        ui.keep_moving();
    }
    if spun != 0.0 {
        moth::turn_by(shell, spun);
    }
}

// everything here but the moth itself, k being how far it has come in
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, k: f32) {
    let s = spots(shell, w, h);
    let sing = shell.along.last == Mode::Sing;
    if !sing && shell.along.mode.is_some() {
        // the whole of the moth's side, wings and all
        let me = id("along-moth");
        let y = s.top + TOP_H + 4.0;
        let area = if shell.phone { Rect::new(0.0, y, w, (s.pane.y - 6.0 - y).max(40.0)) } else { Rect::new(0.0, y, s.pane.x - 24.0, h - y - 12.0) };
        ui.render(scene, text_system, div().id(me).w_full().h_full(), area);
        let held = ui.holding(me);
        hands(shell, ui, held, &s.perch);
    }
    scene.push_opacity(k);
    let rise = 22.0 * (1.0 - k);

    let close = icon_button(ui, id("along-close"), "down", (24.0, 24.0), TOP_H, 1.0);
    let play = id("fp-play");
    let glyph = play_glyph(ui, play, shell.playing(), 22.0, TEXT);
    let pause = row().id(play).size(TOP_H, TOP_H).center().no_shrink().child(glyph);
    let name = row().gap(22.0).child(word_button(ui, id("along-sing"), "Sing", sing)).child(word_button(ui, id("along-play"), "Play along", !sing));
    if shell.phone {
        let bar = row().w_full().h_full().child(close).child(row().grow(1.0).justify_center().child(name)).child(pause);
        ui.render(scene, text_system, bar, Rect::new(16.0, s.top, w - 32.0, TOP_H));
    } else {
        let x = if shell.mac { 84.0 } else { 16.0 };
        ui.render(scene, text_system, row().h_full().gap(10.0).child(close).child(name).child(pause), Rect::new(x, s.top, 340.0, TOP_H));
        let volume = row().w_full().h_full().justify_end().child(super::volume::mini(shell, ui));
        ui.render(scene, text_system, volume, Rect::new(w - 330.0, s.top, 180.0, TOP_H));
    }

    let pane = s.pane.translate(0.0, rise);
    if sing {
        singing(shell, ui, scene, text_system, pane, k);
    } else {
        playing(shell, ui, scene, text_system, pane);
    }
    scene.pop_opacity();
}

fn playing(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, pane: Rect) {
    let now = ui.time();
    let desk = !shell.phone;
    let a = &shell.along;
    let doing = if a.holds() { Some("Scratching") } else if a.echo > 0.0 { Some("Echo") } else { None };
    let middle = if desk { Align::Left } else { Align::Center };
    let tip = match doing {
        Some(word) => text(word, title(if desk { 28.0 } else { 22.0 }, ACCENT).lines(1)),
        None if !a.ready => text("Taking the song apart. You can scratch already.", font(16.0, TEXT_SECONDARY).lines(2).align(middle)),
        None if desk => text("Spin the record to scratch. Hold a wing for echo, or the E key.", font(18.0, TEXT_SECONDARY).lines(2)),
        None => text("Spin the record to scratch. Hold a wing for echo.", font(16.0, TEXT_SECONDARY).lines(2).align(middle)),
    };
    let place = row().w_full().h(if desk { 62.0 } else { 46.0 }).no_shrink();
    let tip = if desk { place.child(tip) } else { place.justify_center().child(tip) };

    let beat = shell.player.touch().beat().filter(|_| shell.playing()).map(|b| b as usize % 4);
    let mut beats = row().w_full().gap(8.0).no_shrink().margin(if desk { 20.0 } else { 12.0 }, 0.0, if desk { 28.0 } else { 18.0 }, 0.0);
    for i in 0..4 {
        beats = beats.child(div().grow(1.0).w(0.0).h(3.0).radius(1.5).bg(if beat == Some(i) { TEXT } else { LINE }));
    }

    let heard = shell.player.touch().heard();
    let across = if desk { 88.0 } else { 72.0f32.min((pane.w - 30.0) / 4.0) };
    let mut parts = row().w_full().no_shrink().align_start();
    for (i, (glyph, name)) in PARTS.into_iter().enumerate() {
        let me = id_at("along-part", i);
        let on = shell.along.parts[i];
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.0, 0.92);
        let t = ui.flag(me, on, 0.12);
        // it blinks until the beat it changes on
        let waits = shell.along.ready && shell.playing() && shell.full_progress.is_none() && (heard[i] - if on { 1.0 } else { 0.0 }).abs() > 0.15;
        if waits {
            ui.keep_moving();
        }
        let alpha = if !shell.along.ready { 0.45 } else if waits { 0.72 + 0.28 * (now * 21.0).sin() } else { 1.0 };
        let disc = row().size(across, across).center().no_shrink().scale(press).opacity(alpha).child(
            paint(move |p, r| {
                let look = moth::colours(p.scene);
                let c = colours(&look)[i];
                let half = r.w * 0.5;
                if t > 0.01 {
                    p.scene.fill(r, half, c.with_alpha(t));
                }
                p.scene.stroke(r, half, 1.5, c.with_alpha(0.8 + 0.2 * lit));
                let s = r.w * 0.4;
                p.icons.draw(p.scene, p.text, glyph, Rect::new(r.x + (r.w - s) * 0.5, r.y + (r.h - s) * 0.5, s, s), c.lerp(look.deep, t));
            })
            .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
        );
        let words = row().gap(5.0).child(text(name, bold(15.0, if on { TEXT } else { TEXT_SECONDARY }).lines(1))).child_if(desk, || crate::ui::text_raw((i + 1).to_string(), font(15.0, TEXT_SECONDARY)));
        parts = parts.child(row().grow(1.0).w(0.0).justify_center().child(col().id(me).align_center().gap(9.0).child(disc).child(words)));
    }
    let echo = shell.along.key_echo;
    let taps = row().w_full().gap(10.0).no_shrink().margin(18.0, 0.0, 0.0, 0.0)
        .child(crate::widgets::go(ui, id("along-scratch"), "Scratch", false).h(46.0).grow(1.0).w(0.0))
        .child(crate::widgets::go(ui, id("along-echo"), if echo { "Stop the echo" } else { "Echo" }, echo).h(46.0).grow(1.0).w(0.0));
    ui.render(scene, text_system, col().w_full().h_full().child(tip).child(beats).child(parts).child(taps), pane);
}

fn singing(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, pane: Rect, k: f32) {
    let stage = Rect::new(pane.x - SIDE, pane.y, pane.w + SIDE * 2.0, pane.h - SLIDER_H);
    now::words(shell, ui, scene, text_system, stage, if shell.phone { 1.16 } else { 1.4 }, k);

    let (bar, moved) = slider(ui, id("along-singer"), shell.along.singer, 0.0, 1.0, 0.01);
    if let Some(much) = moved {
        shell.along.singer = much;
        shell.along.told = true;
    }
    let much = shell.along.singer;
    let says = match much {
        _ if !shell.along.ready && much < 0.97 => "Taking the singer out",
        m if m < 0.03 => "Gone",
        m if m < 0.45 => "A little",
        m if m < 0.97 => "Softer",
        _ => "Full",
    };
    let named = row().w_full().justify_between().child(text("Singer", bold(16.0, TEXT))).child(text(says, font(16.0, TEXT_SECONDARY)));
    ui.render(scene, text_system, named, Rect::new(pane.x, pane.bottom() - SLIDER_H + 4.0, pane.w, 24.0));
    // the slider's own line starts a little inside it
    ui.render(scene, text_system, row().w_full().h_full().child(bar), Rect::new(pane.x - 10.0, pane.bottom() - 40.0, pane.w + 20.0, 36.0));
}

// the two ways in, under the player's buttons
pub(super) fn ways_in<'a>(shell: &Shell, ui: &mut Ui) -> El<'a> {
    if shell.dj.on() {
        // the way back to the dj while it plays, saying what's next
        let me = id("now-dj");
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.0, 0.97);
        return row().w_full().h_full().child(row().id(me).grow(1.0).w(0.0).h(44.0).px(18.0).radius(22.0).gap(11.0).align_center().scale(press).stroke(1.0, ACCENT.with_alpha(0.55 + 0.35 * lit))
            .child(icon("dj", 21.0, ACCENT)).child(crate::ui::text_raw(shell.dj_says(), bold(15.0, TEXT).lines(1)).grow(1.0).min_w(0.0)).child(icon("chevron", 17.0, TEXT_SECONDARY)));
    }
    let pill = |ui: &mut Ui, me: &'static str, glyph: &'static str, name: &'static str| {
        let me = id(me);
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.0, 0.96);
        row().id(me).grow(1.0).w(0.0).h(44.0).radius(22.0).gap(9.0).center().scale(press).stroke(1.0, ACCENT.with_alpha(0.55 + 0.35 * lit)).child(icon(glyph, 20.0, ACCENT)).child(text(name, bold(15.0, TEXT).lines(1)))
    };
    row().w_full().h_full().gap(12.0).child(pill(ui, "along-play", "vinyl", "Play along")).child(pill(ui, "along-sing", "mic", "Sing"))
}

// for snapshots
pub(crate) fn pose(shell: &mut Shell, mode: &str) {
    open(shell, if mode == "sing" { Mode::Sing } else { Mode::Play });
    shell.along.ready = mode != "wait";
    match mode {
        "scratch" => {
            shell.along.hand = Some(Hand { at: (40.0, 0.0), spins: true });
            shell.along.lag = 0.3;
        }
        "echo" => (shell.along.key_echo, shell.along.echo, shell.along.glow) = (true, 1.0, 1.0),
        "off" => shell.along.parts = [false, true, false, true],
        _ => {}
    }
}

// whether there are words that move with the song, for the wake-up clock
pub(super) fn moves(shell: &Shell) -> bool {
    shell.along.mode == Some(Mode::Play) || matches!(shell.shown_lyrics(), LyricsState::Found(l) if l.is_synced)
}
