// audio lab's effect pages: reverb and 8d, the 3d room, the studio mixer and headphone profiles

use super::settings::{action_pill, card_group, page_title, section_title, slider_row, toggle_row};
use super::settings_prefs::{pref_bool, pref_str, pref_value, set_pref};
use super::{moth, Shell};
use crate::audio::fx::{EightD, FxSettings, Reverb, Room, PARTS, REVERBS, ROOMS};
use crate::audio::mixer::{self, Bus, Kind, Mixer, FOCUSES, MASTER, SCRIPT};
use crate::gfx::{Align, Color, ImageId, Rect};
use crate::theme::{bold, font, ACCENT, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, id_pair, paint, row, text, text_raw, El, Painter, Ui};
use crate::widgets::{icon_button, line, list_row, text_field, word_button, TextFieldOpts};
use mochy_core::autoeq::Headphone;
use mochy_core::library::AppSettings;
use serde_json::json;
use std::sync::Arc;

const FX: [&str; 2] = ["audioLab", "fx"];
const MIXER: [&str; 2] = ["audioLab", "mixer"];
const DANGER: Color = Color::hex(0xff8a80);

#[derive(Default)]
pub(crate) struct SoundUi {
    // the part of the song being moved around the room
    part: usize,
    held: bool,
    // how far round your head the 8d picture is
    around: f32,
    // the mixer's bus with its settings showing, its open effect, and the bus whose list of effects to add is showing
    bus: usize,
    slot: Option<u64>,
    adding: Option<usize>,
    pub headphones: Option<Result<Arc<Vec<Headphone>>, String>>,
    asked: bool,
    search: String,
}

pub(crate) fn fx_settings(settings: &AppSettings) -> FxSettings {
    pref_value(settings, &FX)
}

pub(crate) fn mixer_settings(settings: &AppSettings) -> Mixer {
    pref_value(settings, &MIXER)
}

fn words<'a>() -> El<'a> {
    row().w_full().wrap().gap(20.0).margin(4.0, 0.0, 6.0, 0.0)
}

fn note<'a>(words: &'static str) -> El<'a> {
    text(words, font(16.0, TEXT_SECONDARY))
}

// the playing song's cover, for the little record in these pictures
pub(super) fn cover(shell: &mut Shell, size: f32) -> Option<ImageId> {
    let url = shell.current.as_ref().map(|s| shell.backend.downloads.song_cover(s))?;
    shell.images.get(&shell.backend, &url, size, size, 2.0)
}

fn label(p: &mut Painter<'_>, words: &str, x: f32, y: f32, color: Color) {
    let style = bold(14.0, color);
    let wide = p.text.measure(words, &style).0;
    p.scene.text(p.text, words, x - wide * 0.5, y, &style);
}

fn dot(p: &mut Painter<'_>, x: f32, y: f32, r: f32, color: Color) {
    p.scene.fill(Rect::new(x - r, y - r, r * 2.0, r * 2.0), r, color);
}

// you seen from above, ears and nose, with your name under
fn head(p: &mut Painter<'_>, x: f32, y: f32) {
    let look = moth::colours(p.scene);
    dot(p, x, y - 16.0, 4.0, look.ink);
    dot(p, x - 18.0, y, 4.5, look.ink);
    dot(p, x + 18.0, y, 4.5, look.ink);
    dot(p, x, y, 17.0, look.ink);
    let you = crate::i18n::tr_str("You");
    label(p, &you, x, y + 26.0, TEXT_SECONDARY);
}

fn percent(v: f32) -> String {
    format!("{}%", (v * 100.0).round() as i32)
}

fn page<'a>(title: &'static str) -> El<'a> {
    col().w_full().child(page_title(title))
}

// reverb and 8d

pub(super) fn render_effects<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let before = fx_settings(&shell.settings);
    let mut fx = before.clone();

    let (switch, flip) = toggle_row(ui, id("fx-reverb"), None, "Reverb", fx.reverb.enabled);
    fx.reverb.enabled ^= flip;
    let mut presets = words();
    for (i, (key, name, _)) in REVERBS.iter().enumerate() {
        let me = id_at("fx-reverb-preset", i);
        if ui.clicked(me) {
            fx.reverb = Reverb { enabled: true, ..Reverb::preset(key) };
        }
        presets = presets.child(word_button(ui, me, *name, fx.reverb.preset == *key));
    }
    let mut knobs = card_group();
    let mut moved = false;
    {
        let r = &mut fx.reverb;
        let sliders: [(&'static str, &mut f32, f32, f32, f32, fn(f32) -> String); 6] = [
            ("Amount", &mut r.mix, 0.0, 1.0, 0.01, percent),
            ("Room size", &mut r.room_size, 0.0, 1.0, 0.01, percent),
            ("Softness", &mut r.damping, 0.0, 1.0, 0.01, percent),
            ("Width", &mut r.width, 0.0, 1.0, 0.01, percent),
            ("Delay before it starts", &mut r.pre_delay_ms, 0.0, 150.0, 1.0, |v| format!("{v:.0} ms")),
            ("Leave out bass below", &mut r.low_cut_hz, 20.0, 1000.0, 10.0, |v| format!("{v:.0} Hz")),
        ];
        for (i, (label, value, min, max, step, say)) in sliders.into_iter().enumerate() {
            let (el, changed) = slider_row(ui, id_at("fx-reverb-knob", i), label, say(*value), *value, min, max, step);
            if let Some(v) = changed {
                *value = v;
                moved = true;
            }
            knobs = knobs.child(el);
        }
    }
    if moved {
        fx.reverb.preset = "custom".into();
    }

    let EightD { enabled, speed, depth } = &mut fx.eight_d;
    let (eight, flip) = toggle_row(ui, id("fx-8d"), None, "Move it around me", *enabled);
    *enabled ^= flip;
    let (fast, faster) = slider_row(ui, id("fx-8d-speed"), "One circle takes", format!("{:.0} s", 1.0 / speed.max(0.05)), *speed, 0.05, 0.5, 0.01);
    let (deep, deeper) = slider_row(ui, id("fx-8d-depth"), "How far it goes", percent(*depth), *depth, 0.0, 1.0, 0.01);
    *speed = faster.unwrap_or(*speed);
    *depth = deeper.unwrap_or(*depth);

    let turning = fx.eight_d.enabled && shell.playing();
    if turning {
        ui.keep_moving();
        shell.sound.around = (shell.sound.around + ui.dt() * fx.eight_d.speed) % 1.0;
    }
    let picture = orbit(cover(shell, 44.0), shell.sound.around, ui.anim(id("fx-8d-far"), fx.eight_d.depth, 0.3, crate::ui::Curve::Ios), ui.flag(id("fx-8d-shown"), fx.eight_d.enabled, 0.4), ui.time());
    if fx != before {
        set_pref(&mut shell.settings, &FX, json!(fx));
        *dirty = true;
    }
    page("Reverb & 8D")
        .child(note("You're in the middle. The music walks around you."))
        .child(picture)
        .child(eight)
        .child(fast)
        .child(deep)
        .child(section_title("Reverb"))
        .child(switch)
        .child(presets)
        .child(line())
        .child(knobs)
}

// the song going round your head, with a tail behind it and rings coming off it
fn orbit<'a>(cover: Option<ImageId>, around: f32, far: f32, on: f32, time: f32) -> El<'a> {
    use std::f32::consts::TAU;
    paint(move |p: &mut Painter<'_>, r: Rect| {
        let look = moth::colours(p.scene);
        let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        for k in 1..5 {
            p.scene.stroke(Rect::new(cx - k as f32 * 32.0, cy - k as f32 * 32.0, k as f32 * 64.0, k as f32 * 64.0), k as f32 * 32.0, 1.0, look.ink.with_alpha(0.12));
        }
        let reach = 46.0 + far * 78.0;
        let angle = around * TAU - TAU * 0.25;
        let spot = |a: f32| (cx + a.cos() * reach, cy + a.sin() * reach);
        for k in 0..46 {
            let left = 1.0 - k as f32 / 46.0;
            let (x, y) = spot(angle - k as f32 * 0.035);
            dot(p, x, y, 5.0 * left, look.figure.with_alpha(0.5 * left * on));
        }
        let (x, y) = spot(angle);
        for k in 0..3 {
            let q = (time * 0.6 + k as f32 / 3.0).fract();
            let size = 20.0 + q * 46.0;
            p.scene.stroke(Rect::new(x - size, y - size, size * 2.0, size * 2.0), size, 1.4, look.figure.with_alpha(0.5 * (1.0 - q) * on));
        }
        moth::disc(p.scene, &[cover.map(|c| (c, 1.0))], (x, y), 21.0, 0.0);
        head(p, cx, cy);
    })
    .w_full()
    .h(290.0)
    .no_shrink()
}

// the 3d room

// where a spot in the room falls on the map, which looks down from above with ahead at the top
fn on_map(r: Rect, x: f32, z: f32) -> (f32, f32) {
    let pad = 34.0;
    (r.x + pad + (x + 1.0) / 2.0 * (r.w - pad * 2.0), r.y + pad + (1.0 - z) / 2.0 * (r.h - pad * 2.0))
}

fn in_room(r: Rect, at: (f32, f32)) -> (f32, f32) {
    let pad = 34.0;
    let across = |v: f32, from: f32, size: f32| ((v - from - pad) / (size - pad * 2.0).max(1.0)).clamp(0.0, 1.0) * 2.0 - 1.0;
    (across(at.0, r.x, r.w), -across(at.1, r.y, r.h))
}

pub(super) fn render_room<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let before = fx_settings(&shell.settings);
    let mut fx = before.clone();
    let room = &mut fx.room;
    room.parts.resize(PARTS.len(), Default::default());

    let (switch, flip) = toggle_row(ui, id("room-on"), None, "3D sound", room.enabled);
    room.enabled ^= flip;
    let mut presets = words();
    for (i, preset) in ROOMS.iter().enumerate() {
        let me = id_at("room-preset", i);
        if ui.clicked(me) {
            *room = Room { enabled: true, level_db: room.level_db, speakers: room.speakers, ..Room::preset(preset.id) };
        }
        presets = presets.child(word_button(ui, me, preset.name, room.preset == preset.id));
    }

    // you are the last dot on the map, after the six parts of the song
    let you = PARTS.len();
    let map = id("room-map");
    if let (Some(r), Some(at)) = (ui.rect(map), ui.input.pointer) {
        if ui.input.pressed && ui.hovered(map) {
            let spots = room.parts.iter().map(|p| (p.x, p.z)).chain([(room.listener[0], room.listener[2])]);
            let near = spots.enumerate().map(|(i, (x, z))| (i, on_map(r, x, z))).map(|(i, dot)| (i, (dot.0 - at.0).hypot(dot.1 - at.1))).min_by(|a, b| a.1.total_cmp(&b.1));
            shell.sound.held = near.is_some_and(|(_, far)| far < 34.0);
            if let (true, Some((i, _))) = (shell.sound.held, near) {
                shell.sound.part = i;
            }
        }
        if ui.dragging(map) && shell.sound.held {
            let (x, z) = in_room(r, at);
            if shell.sound.part == you {
                (room.listener[0], room.listener[2]) = (x, z);
            } else {
                (room.parts[shell.sound.part].x, room.parts[shell.sound.part].z) = (x, z);
            }
            room.preset = "custom".into();
        }
    }
    let picked = shell.sound.part.min(you);
    let dots: Vec<(f32, f32, bool, bool)> = room.parts.iter().enumerate().map(|(i, p)| (p.x, p.z, i == picked, p.muted)).collect();
    let me_at = (room.listener[0], room.listener[2]);
    let on = ui.flag(id("room-lit"), room.enabled, 0.3);
    let beat = moth::beat(shell, shell.clock_at, 0.0);
    let picture = div().id(map).w_full().h(330.0).no_shrink().margin(10.0, 0.0, 4.0, 0.0).child(
        paint(move |p: &mut Painter<'_>, r: Rect| {
            let look = moth::colours(p.scene);
            let dim = 0.5 + 0.5 * on;
            // rings spread from you, a wall round it all
            let you = on_map(r, me_at.0, me_at.1);
            p.scene.stroke(r, 26.0, 1.0, look.ink.with_alpha(0.16));
            p.scene.push_clip(r, 26.0);
            for k in 1..5 {
                let size = k as f32 * 52.0;
                p.scene.stroke(Rect::new(you.0 - size, you.1 - size, size * 2.0, size * 2.0), size, 1.0, look.ink.with_alpha(0.09));
            }
            // parts standing together share one name, the picked one's if it's there
            let named: Vec<(f32, f32)> = dots.iter().map(|(x, z, ..)| on_map(r, *x, *z)).collect();
            let crowded = |i: usize| (0..named.len()).any(|j| (dots[j].2 || (j < i && !dots[i].2)) && j != i && (named[i].0 - named[j].0).abs() < 54.0 && (named[i].1 - named[j].1).abs() < 40.0);
            let hidden: Vec<bool> = (0..named.len()).map(crowded).collect();
            for (i, (x, z, picked, muted)) in dots.into_iter().enumerate() {
                let at = on_map(r, x, z);
                let shown = if muted { 0.3 } else { 1.0 } * dim;
                p.scene.path(&[you, at], 1.0, look.figure.with_alpha(if picked { 0.5 } else { 0.14 } * shown));
                let size = if picked { 14.0 } else { 9.0 };
                dot(p, at.0, at.1, size + 10.0 + beat * 5.0, look.figure.with_alpha(0.16 * shown));
                dot(p, at.0, at.1, size, if i % 2 == 0 { look.figure } else { look.second }.with_alpha(shown));
                let name = crate::i18n::tr_str(PARTS[i]);
                if !hidden[i] {
                    label(p, &name, at.0, at.1 + size + 6.0, if picked { TEXT } else { TEXT_SECONDARY });
                }
            }
            head(p, you.0, you.1);
            p.scene.pop_clip();
        })
        .w_full()
        .h_full(),
    );

    let mut names = words();
    for (i, name) in PARTS.iter().copied().chain(["You"]).enumerate() {
        let me = id_at("room-part", i);
        if ui.clicked(me) {
            shell.sound.part = i;
        }
        names = names.child(word_button(ui, me, name, picked == i));
    }
    let mut chosen = card_group();
    let height = if picked == you { &mut room.listener[1] } else { &mut room.parts[picked].y };
    let (el, moved) = slider_row(ui, id("room-height"), "Height", percent(*height), *height, 0.0, 1.0, 0.01);
    if let Some(v) = moved {
        *height = v;
        room.preset = "custom".into();
    }
    chosen = chosen.child(el);
    if let Some(part) = room.parts.get_mut(picked) {
        let (el, moved) = slider_row(ui, id("room-level"), "Loudness", format!("{:+.0} dB", part.level_db), part.level_db, -24.0, 12.0, 1.0);
        part.level_db = moved.unwrap_or(part.level_db);
        let (mute, flip) = toggle_row(ui, id("room-mute"), None, "Leave this part out", part.muted);
        part.muted ^= flip;
        chosen = chosen.child(el).child(mute);
    }

    let mut walls = words();
    for (i, name) in ["Soft walls", "Wood", "Concrete"].into_iter().enumerate() {
        let me = id_at("room-walls", i);
        if ui.clicked(me) {
            room.walls = i;
        }
        walls = walls.child(word_button(ui, me, name, room.walls == i));
    }
    let (size, bigger) = slider_row(ui, id("room-size"), "Room size", percent(room.size), room.size, 0.0, 1.0, 0.01);
    let (echo, more) = slider_row(ui, id("room-echo"), "Echo", percent(room.amount), room.amount, 0.0, 1.0, 0.01);
    let (loud, louder) = slider_row(ui, id("room-loud"), "Overall loudness", format!("{:+.0} dB", room.level_db), room.level_db, -12.0, 12.0, 1.0);
    room.size = bigger.unwrap_or(room.size);
    room.amount = more.unwrap_or(room.amount);
    room.level_db = louder.unwrap_or(room.level_db);
    let (speakers, flip) = toggle_row(ui, id("room-speakers"), None, "I'm listening on speakers", room.speakers);
    room.speakers ^= flip;

    if fx != before {
        set_pref(&mut shell.settings, &FX, json!(fx));
        *dirty = true;
    }
    page("3D sound")
        .child(note("Drag a dot to move that part of the song. The top of the map is in front of you."))
        .child(picture)
        .child(switch)
        .child(presets)
        .child(line())
        .child(section_title("Part of the song"))
        .child(names)
        .child(chosen)
        .child(section_title("Room"))
        .child(walls)
        .child(card_group().child(size).child(echo).child(loud).child(speakers))
}

// the studio mixer

const QUIET: f32 = -40.0;
const LOUD: f32 = 12.0;

// one bus as a studio fader: pull it up for louder, and its light shows what's coming through
fn fader<'a>(ui: &mut Ui, bus: &mut Bus, name: String, peak: f32, picked: bool) -> (El<'a>, bool) {
    let me = id_at("mix-fader", bus.id);
    let held = ui.dragging(me);
    if let (true, Some(r), Some((_, y))) = (held, ui.rect(me), ui.input.pointer) {
        let up = ((r.bottom() - 14.0 - y) / (r.h - 28.0).max(1.0)).clamp(0.0, 1.0);
        bus.gain_db = ((QUIET + up * (LOUD - QUIET)) * 2.0).round() * 0.5;
    }
    let touched = ui.pressed(me) || held || ui.clicked(me);
    let up = (bus.gain_db - QUIET) / (LOUD - QUIET);
    // from -48 db at the foot to full at the top
    let light = ((20.0 * peak.max(1e-6).log10() + 48.0) / 48.0).clamp(0.0, 1.0);
    let grown = ui.flag(crate::ui::sub(me, 2), held, 0.18);
    let quiet = bus.mute;
    let picture = paint(move |p: &mut Painter<'_>, r: Rect| {
        let look = moth::colours(p.scene);
        let (x, from, to) = (r.x + r.w * 0.5, r.bottom() - 14.0, r.y + 14.0);
        let lit = if quiet { 0.3 } else { 1.0 };
        p.scene.fill(Rect::from_edges(x - 1.0, to, x + 1.0, from), 1.0, look.ink.with_alpha(0.2));
        let at = from + (to - from) * up;
        p.scene.fill(Rect::from_edges(x - 1.0, at, x + 1.0, from), 1.0, look.figure.with_alpha(lit));
        let high = from + (to - from) * light;
        if light > 0.01 {
            p.scene.soft(Rect::from_edges(x - 7.0, high, x + 7.0, from), 7.0, 9.0, look.figure.with_alpha(0.4 * lit));
        }
        let (w, h) = (17.0 + 2.0 * grown, 7.0 + grown);
        let knob = Rect::new(x - w, at - h, w * 2.0, h * 2.0);
        p.scene.soft(knob.translate(0.0, 4.0), h, 7.0, Color::BLACK.with_alpha(0.45));
        p.scene.fill(knob, h, if picked { look.figure } else { look.ink });
    });
    let words = if quiet { crate::i18n::tr_str("Muted").to_string() } else { format!("{:+.1}", bus.gain_db) };
    let el = col().w(0.0).grow(1.0).max_w(110.0).min_w(64.0).align_center().no_shrink()
        .child(text_raw(name, bold(15.0, if picked { ACCENT } else { TEXT }).lines(1)))
        .child(div().id(me).w_full().h(220.0).child(picture.w_full().h_full()))
        .child(text_raw(words, font(14.5, TEXT_SECONDARY)));
    (el, touched)
}

pub(super) fn render_mixer<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let before = mixer_settings(&shell.settings);
    let mut mix = before.clone();
    if let Some((name, source)) = shell.new_script.take() {
        add_script(shell, &mut mix, name, source);
    }

    let (switch, flip) = toggle_row(ui, id("mix-on"), None, "Studio mixer", mix.enabled);
    mix.enabled ^= flip;
    if mix.enabled && shell.playing() {
        ui.keep_moving();
    }
    let peaks = if mix.enabled { mixer::peaks() } else { [0.0; (MASTER + 1) * 2 + 1] };

    let named: Vec<(usize, String)> = mix.buses.iter().enumerate().map(|(i, b)| (b.id, format!("{} {}", crate::i18n::tr_str("Track"), i + 1))).chain([(MASTER, crate::i18n::tr_str("Master").to_string())]).collect();
    if !named.iter().any(|(bus, _)| *bus == shell.sound.bus) {
        shell.sound.bus = named[0].0;
    }
    let mut faders = row().scroll_x(id("mix-faders")).no_scrollbar().w_full().no_shrink().margin(18.0, 0.0, 0.0, 0.0);
    for (bus_id, name) in &named {
        let picked = shell.sound.bus == *bus_id;
        if let Some(bus) = mix.bus_mut(*bus_id) {
            let (el, touched) = fader(ui, bus, name.clone(), peaks[bus_id * 2].max(peaks[bus_id * 2 + 1]), picked);
            faders = faders.child(el);
            if touched {
                shell.sound.bus = *bus_id;
            }
        }
    }
    let mut remove = None;
    let open = shell.sound.bus;
    let title = named.iter().find(|(bus, _)| *bus == open).map(|(_, name)| name.clone()).unwrap_or_default();
    let strip = strip(shell, ui, &mut mix, open, &mut remove);
    if let Some(bus) = remove {
        mix.buses.retain(|b| b.id != bus);
    }
    if ui.clicked(id("mix-add-bus")) {
        if let Some(free) = mix.free_bus() {
            mix.buses.push(Bus { id: free, ..Bus::default() });
            shell.sound.bus = free;
        }
    }
    if ui.clicked(id("mix-reset")) {
        // uids carry on, since the engine keeps an effect's knobs by its uid
        mix = Mixer { enabled: mix.enabled, next_uid: mix.next_uid, ..Mixer::default() };
        shell.sound.slot = None;
    }

    if mix != before {
        set_pref(&mut shell.settings, &MIXER, json!(mix));
        *dirty = true;
    }
    page("Studio mixer")
        .child(note("Build your own chain of effects, like in a studio. The song plays through every track at once, and the master gathers them."))
        .child(faders)
        .child(switch)
        .child(text_raw(title, crate::theme::title(18.0, TEXT)).margin(30.0, 0.0, 4.0, 0.0))
        .child(strip)
        .child(row().wrap().gap(10.0).margin(24.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("mix-add-bus"), "Add a track", false, true)).child(action_pill(ui, id("mix-reset"), "Start over", true, false)))
}

// a custom effect read from a file or the clipboard, added to the bus it was asked for
fn add_script(shell: &mut Shell, mix: &mut Mixer, name: String, source: String) {
    let wrong = mixer::check_script(&source);
    if !source.contains("@sample") && !source.contains("@block") {
        shell.toast("That isn't an effect. Custom effects are EEL2 scripts with an @sample part.".into());
        return;
    }
    if !wrong.is_empty() {
        shell.toast(format!("This effect has a mistake in it: {wrong}"));
        return;
    }
    let values = mixer::script_knobs(&source).iter().map(|k| k.def).collect();
    let name = mixer::script_name(&source).unwrap_or(name);
    let bus = shell.sound.adding.take().unwrap_or(MASTER);
    shell.sound.slot = Some(mix.add_slot(bus, SCRIPT, values, Some((name, source))));
}

fn strip<'a>(shell: &mut Shell, ui: &mut Ui, mix: &mut Mixer, bus_id: usize, remove: &mut Option<usize>) -> El<'a> {
    let lone = mix.buses.len() == 1;
    let Some(bus) = mix.bus_mut(bus_id) else { return div() };
    let mut card = col().w_full();
    if bus_id != MASTER {
        let gone = id_at("mix-remove", bus_id);
        if ui.clicked(gone) && !lone {
            *remove = Some(bus_id);
        }
        let mut parts = words();
        for (i, (name, focus)) in FOCUSES.iter().enumerate() {
            let me = id_pair("mix-focus", bus_id, i);
            if ui.clicked(me) {
                bus.focus = *focus;
            }
            parts = parts.child(word_button(ui, me, *name, bus.focus == *focus));
        }
        let (mute, flip) = toggle_row(ui, id_at("mix-mute", bus_id), None, "Mute", bus.mute);
        bus.mute ^= flip;
        let (solo, flip) = toggle_row(ui, id_at("mix-solo", bus_id), None, "Only this one", bus.solo);
        bus.solo ^= flip;
        card = card.child(parts).child(line()).child(mute).child(solo).child_if(!lone, || list_row(ui, gone, None, "Remove this track", None, None));
    }
    let say = if bus.pan.abs() < 0.01 { "0".to_string() } else { format!("{} {:.0}", if bus.pan < 0.0 { "L" } else { "R" }, bus.pan.abs() * 100.0) };
    let (pan, moved) = slider_row(ui, id_at("mix-pan", bus_id), "Balance", say, bus.pan, -1.0, 1.0, 0.02);
    bus.pan = moved.unwrap_or(bus.pan);
    card = card.child(pan);

    let slots = bus.slots.clone();
    for (i, slot) in slots.iter().enumerate() {
        let uid = slot.uid as usize;
        let (open, power, up, gone) = (id_at("mix-slot", uid), id_at("mix-power", uid), id_at("mix-up", uid), id_at("mix-gone", uid));
        if ui.clicked(open) {
            shell.sound.slot = (shell.sound.slot != Some(slot.uid)).then_some(slot.uid);
        }
        if ui.clicked(power) {
            bus.slots[i].bypass = !slot.bypass;
        } else if ui.clicked(up) && i > 0 {
            bus.slots.swap(i, i - 1);
        } else if ui.clicked(gone) {
            bus.slots.retain(|s| s.uid != slot.uid);
        }
        let kind = mixer::kinds().iter().find(|k| k.key == slot.kind);
        let name = slot.name.clone().or_else(|| kind.map(|k| crate::i18n::tr_str(&k.name).to_string())).unwrap_or_else(|| slot.kind.clone());
        let problem = if mix_is_on(shell) { mixer::problem(slot.uid) } else { String::new() };
        let opened = shell.sound.slot == Some(slot.uid);
        let lamp = div().size(11.0, 11.0).radius(5.5).stroke(1.5, ACCENT.with_alpha(if slot.bypass { 0.5 } else { 1.0 })).bg(ACCENT.with_alpha(if slot.bypass { 0.0 } else { 1.0 }));
        let mut block = col().w_full().no_shrink().child(
            row()
                .w_full()
                .h(60.0)
                .child(row().id(power).size(44.0, 60.0).margin(0.0, 0.0, 0.0, -14.0).center().no_shrink().child(lamp))
                .child(row().id(open).grow(1.0).min_w(0.0).h_full().child(text_raw(name, bold(16.0, if slot.bypass { TEXT_TERTIARY } else { TEXT }).lines(1))))
                .child_if(i > 0, || icon_button(ui, up, "up", (19.0, 19.0), 44.0, 0.7))
                .child(icon_button(ui, gone, "close", (17.0, 17.0), 44.0, 0.7)),
        );
        if !problem.is_empty() {
            block = block.child(text_raw(problem, font(14.5, DANGER).lines(3)).pad(0.0, 0.0, 10.0, 0.0));
        }
        if opened {
            if let Some(held) = bus.slots.iter_mut().find(|s| s.uid == slot.uid) {
                block = block.child(knobs(ui, held, kind));
            }
        }
        card = card.child(block.child(line()));
    }

    let add = id_at("mix-add", bus_id);
    if ui.clicked(add) {
        shell.sound.adding = (shell.sound.adding != Some(bus_id)).then_some(bus_id);
    }
    let adding = shell.sound.adding == Some(bus_id);
    card = card.child(row().margin(16.0, 0.0, 0.0, 0.0).child(action_pill(ui, add, if adding { "Close" } else { "Add effect" }, false, false)));
    if adding {
        let mut list = words().margin(12.0, 0.0, 10.0, 0.0);
        for (i, kind) in mixer::kinds().iter().enumerate() {
            let me = id_pair("mix-kind", bus_id, i);
            if ui.clicked(me) {
                shell.sound.slot = Some(mix.add_slot(bus_id, &kind.key, kind.knobs.iter().map(|k| k.def).collect(), None));
                shell.sound.adding = None;
            }
            list = list.child(word_button(ui, me, kind.name.as_str(), false));
        }
        let (file, paste) = (id_at("mix-script-file", bus_id), id_at("mix-script-paste", bus_id));
        if ui.clicked(file) {
            shell.backend.pick_script();
        }
        if ui.clicked(paste) {
            match crate::system::paste_text() {
                Some(source) => shell.new_script = Some((crate::i18n::tr_str("Custom effect").to_string(), source)),
                None => shell.toast("Copy an effect's code first, then paste it here.".into()),
            }
        }
        card = card
            .child(list)
            .child(text("Custom effects are Liveprog (EEL2) scripts, the kind JamesDSP uses.", font(14.5, TEXT_SECONDARY)).margin(0.0, 0.0, 12.0, 0.0))
            .child(row().wrap().gap(8.0).child(action_pill(ui, file, "Open an effect file", false, false)).child(action_pill(ui, paste, "Paste an effect", false, false)));
    }
    card
}

fn mix_is_on(shell: &Shell) -> bool {
    pref_bool(&shell.settings, &["audioLab", "mixer", "enabled"], false)
}

fn knobs<'a>(ui: &mut Ui, slot: &mut mixer::Slot, kind: Option<&'static Kind>) -> El<'a> {
    let uid = slot.uid as usize;
    let own;
    let list = match (&slot.script, kind) {
        (Some(source), _) => {
            own = mixer::script_knobs(source);
            &own
        }
        (None, Some(kind)) => &kind.knobs,
        (None, None) => return div(),
    };
    let mut block = col().w_full();
    if let Some(kind) = kind.filter(|k| !k.presets.is_empty()) {
        let mut presets = words();
        for (i, preset) in kind.presets.iter().enumerate() {
            let me = id_pair("mix-preset", uid, i);
            if ui.clicked(me) {
                slot.values = preset.values.clone();
            }
            presets = presets.child(word_button(ui, me, preset.name.as_str(), slot.values == preset.values));
        }
        block = block.child(presets);
    }
    slot.values.resize(list.len(), 0.0);
    for (i, knob) in list.iter().enumerate() {
        let value = slot.values[i];
        // the slider moves along the knob's travel, so a frequency is spread evenly by octave
        let (el, moved) = slider_row(ui, id_pair("mix-knob", uid, i), knob.name.clone(), knob.label(value), knob.to_travel(value), 0.0, 1.0, 0.0);
        if let Some(t) = moved {
            slot.values[i] = knob.at_travel(t);
            if slot.values[i] != value && slot.script.as_deref().is_some_and(|s| !mixer::script_is_live(s)) {
                slot.revision += 1;
            }
        }
        block = block.child(el);
    }
    block
}

// headphone profiles

pub(super) fn render_headphones<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if !shell.sound.asked {
        shell.sound.asked = true;
        shell.backend.headphones();
    }
    let path = ["audioLab", "headphone"];
    let name = pref_str(&shell.settings, &["audioLab", "headphone", "name"], "").to_string();
    let on = pref_bool(&shell.settings, &["audioLab", "headphone", "enabled"], true);
    let mut out = page("Headphones").child(note("Find your pair and Hummoth corrects its sound. The measurements come from the AutoEq project."));
    if !name.is_empty() {
        if ui.clicked(id("hp-remove")) {
            set_pref(&mut shell.settings, &path, json!({}));
            *dirty = true;
        }
        let (_, bands) = crate::audio::eq::parse_text(pref_str(&shell.settings, &["audioLab", "headphone", "text"], ""));
        let fixed = ui.flag(id("hp-fixed"), on, 0.6);
        let (switch, flip) = toggle_row(ui, id("hp-on"), None, "Correct them", on);
        if flip {
            set_pref(&mut shell.settings, &["audioLab", "headphone", "enabled"], json!(!on));
            *dirty = true;
        }
        let remove = action_pill(ui, id("hp-remove"), "Remove", true, false);
        out = out
            .child(correction(bands, fixed))
            .child(text("Dim: how they sound. Bright: after the fix.", font(15.0, TEXT_SECONDARY).align(Align::Center)).w_full().margin(0.0, 0.0, 10.0, 0.0))
            .child(list_row(ui, id("hp-now"), Some("headphones"), name.clone(), None, Some(remove)))
            .child(switch);
    }
    let (field, _, _) = text_field(ui, id("hp-search"), &mut shell.sound.search, TextFieldOpts { placeholder: "Search your headphones", icon: Some("search"), clearable: true, ..TextFieldOpts::default() });
    out = out.child(div().w_full().margin(20.0, 0.0, 8.0, 0.0).child(field));
    match &shell.sound.headphones {
        None => out.child(note("Getting the list of headphones…").margin(12.0, 0.0, 0.0, 0.0)),
        Some(Err(message)) => {
            let message = message.clone();
            if ui.clicked(id("hp-retry")) {
                shell.sound.headphones = None;
                shell.sound.asked = false;
            }
            out.child(text(message, font(16.0, TEXT_SECONDARY)).margin(12.0, 0.0, 14.0, 0.0)).child(row().child(action_pill(ui, id("hp-retry"), "Try again", false, false)))
        }
        Some(Ok(all)) => {
            let all = all.clone();
            let found = mochy_core::autoeq::search(&all, &shell.sound.search);
            for (i, found) in found.iter().take(40).enumerate() {
                let me = id_at("hp-pick", i);
                if ui.clicked(me) {
                    shell.backend.headphone((*found).clone());
                }
                let check = (found.name == name).then(|| icon("check", 20.0, ACCENT));
                out = out.child(list_row(ui, me, Some("headphones"), found.name.clone(), Some(found.by.clone().into()), check));
            }
            out.child_if(found.is_empty(), || note("No headphones by that name.").margin(12.0, 0.0, 0.0, 0.0))
        }
    }
}

// how far off the pair is from bass to sparkle, and the same line once it's been put right
fn correction<'a>(bands: Vec<crate::audio::eq::Band>, fixed: f32) -> El<'a> {
    paint(move |p: &mut Painter<'_>, r: Rect| {
        let look = moth::colours(p.scene);
        let eq = crate::audio::eq::EqSettings { enabled: true, preamp_db: 0.0, bands };
        let off: Vec<f32> = (0..=100).map(|i| crate::audio::eq::curve_db(&eq, 20.0 * 1000f32.powf(i as f32 / 100.0), 48_000.0)).collect();
        let most = off.iter().fold(6.0f32, |a, b| a.max(b.abs()));
        let line = |left: f32| -> Vec<(f32, f32)> { off.iter().enumerate().map(|(i, db)| (r.x + r.w * i as f32 / 100.0, r.y + r.h * 0.5 + db / most * left * (r.h * 0.5 - 12.0))).collect() };
        p.scene.path(&line(1.0), 1.4, look.ink.with_alpha(0.34));
        p.scene.path(&line(1.0 - fixed), 2.4, look.figure);
    })
    .w_full()
    .h(140.0)
    .no_shrink()
}
