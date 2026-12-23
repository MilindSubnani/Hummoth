// audio lab's effect pages: reverb and 8d, the 3d room, the studio mixer and headphone profiles

use super::settings::{action_pill, card_group, page_title, row_divider, section_title, slider_row, toggle_row};
use super::settings_prefs::{pref_bool, pref_value, set_pref};
use super::Shell;
use crate::audio::fx::{EightD, FxSettings, Reverb, Room, PARTS, REVERBS, ROOMS};
use crate::audio::mixer::{self, Bus, Kind, Mixer, FOCUSES, MASTER, SCRIPT};
use crate::gfx::{Align, Color, Rect};
use crate::theme::{bold, font, BORDER_SUBTLE, SURFACE, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, id_pair, paint, row, text, text_raw, El, Id, Painter, Ui};
use crate::widgets::{hover, text_field, TextFieldOpts};
use mochy_core::autoeq::Headphone;
use mochy_core::library::AppSettings;
use serde_json::json;
use std::sync::Arc;

const FX: [&str; 2] = ["audioLab", "fx"];
const MIXER: [&str; 2] = ["audioLab", "mixer"];
const PART_COLORS: [Color; 6] = [Color::hex(0xff9f5a), Color::hex(0xffe0a3), Color::hex(0x7cc4ff), Color::hex(0xa48bff), Color::hex(0x7fe0b5), Color::hex(0xff7c9c)];

#[derive(Default)]
pub(crate) struct SoundUi {
    // the part of the song being moved around the room
    part: usize,
    held: bool,
    // the mixer's open effect, and the bus whose list of effects to add is showing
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

fn chip<'a>(ui: &mut Ui, me: Id, label: impl crate::ui::IntoText<'a>, active: bool) -> El<'a> {
    let h = hover(ui, me);
    row().id(me).px(13.0).py(7.0).radius(999.0).no_shrink().bg(if active { Color::WHITE } else { Color::WHITE.with_alpha(0.09 + 0.07 * h) }).child(text(label, bold(12.5, if active { Color::BLACK } else { TEXT }).lines(1)))
}

fn chips<'a>() -> El<'a> {
    row().w_full().wrap().gap(7.0).margin(10.0, 0.0, 12.0, 0.0)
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

    let (switch, flip) = toggle_row(ui, id("fx-reverb"), Some("radio"), "Reverb", fx.reverb.enabled);
    fx.reverb.enabled ^= flip;
    let mut presets = chips();
    for (i, (key, name, _)) in REVERBS.iter().enumerate() {
        let me = id_at("fx-reverb-preset", i);
        if ui.clicked(me) {
            fx.reverb = Reverb { enabled: true, ..Reverb::preset(key) };
        }
        presets = presets.child(chip(ui, me, *name, fx.reverb.preset == *key));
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
            knobs = knobs.child_if(i > 0, row_divider).child(el);
        }
    }
    if moved {
        fx.reverb.preset = "custom".into();
    }

    let EightD { enabled, speed, depth } = &mut fx.eight_d;
    let (eight, flip) = toggle_row(ui, id("fx-8d"), Some("repeat"), "8D: the song circles your head", *enabled);
    *enabled ^= flip;
    let (fast, faster) = slider_row(ui, id("fx-8d-speed"), "One circle takes", format!("{:.0} s", 1.0 / speed.max(0.05)), *speed, 0.05, 0.5, 0.01);
    let (deep, deeper) = slider_row(ui, id("fx-8d-depth"), "How far it goes", percent(*depth), *depth, 0.0, 1.0, 0.01);
    *speed = faster.unwrap_or(*speed);
    *depth = deeper.unwrap_or(*depth);

    if fx != before {
        set_pref(&mut shell.settings, &FX, json!(fx));
        *dirty = true;
    }
    page("Reverb & 8D")
        .child(card_group().child(switch))
        .child(presets)
        .child(knobs)
        .child(section_title("8D"))
        .child(card_group().child(eight).child(row_divider()).child(fast).child(row_divider()).child(deep))
        .child(text("8D works with headphones.", font(12.0, TEXT_TERTIARY)).margin(8.0, 0.0, 0.0, 14.0))
}

// the 3d room

// where a spot in the room falls on the map, which looks down from above with ahead at the top
fn on_map(r: Rect, x: f32, z: f32) -> (f32, f32) {
    let pad = 22.0;
    (r.x + pad + (x + 1.0) / 2.0 * (r.w - pad * 2.0), r.y + pad + (1.0 - z) / 2.0 * (r.h - pad * 2.0))
}

fn in_room(r: Rect, at: (f32, f32)) -> (f32, f32) {
    let pad = 22.0;
    let across = |v: f32, from: f32, size: f32| ((v - from - pad) / (size - pad * 2.0).max(1.0)).clamp(0.0, 1.0) * 2.0 - 1.0;
    (across(at.0, r.x, r.w), -across(at.1, r.y, r.h))
}

pub(super) fn render_room<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let before = fx_settings(&shell.settings);
    let mut fx = before.clone();
    let room = &mut fx.room;
    room.parts.resize(PARTS.len(), Default::default());

    let (switch, flip) = toggle_row(ui, id("room-on"), Some("volume"), "3D sound", room.enabled);
    room.enabled ^= flip;
    let mut presets = chips();
    for (i, preset) in ROOMS.iter().enumerate() {
        let me = id_at("room-preset", i);
        if ui.clicked(me) {
            *room = Room { enabled: true, level_db: room.level_db, speakers: room.speakers, ..Room::preset(preset.id) };
        }
        presets = presets.child(chip(ui, me, preset.name, room.preset == preset.id));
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
        if shell.sound.held && ui.dragging(map) {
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
    let dots: Vec<(f32, f32, Color, bool, bool)> = room.parts.iter().enumerate().map(|(i, p)| (p.x, p.z, PART_COLORS[i], i == picked, p.muted)).collect();
    let (me_at, on) = ((room.listener[0], room.listener[2]), room.enabled);
    let picture = div().id(map).w_full().h(270.0).radius(22.0).bg(Color::hex(0x111113)).stroke(1.0, BORDER_SUBTLE).clip().child(
        paint(move |p: &mut Painter<'_>, r: Rect| {
            let dim = if on { 1.0 } else { 0.45 };
            for i in 1..4 {
                let f = i as f32 / 4.0;
                p.scene.fill(Rect::new(r.x + r.w * f, r.y, 1.0, r.h), 0.0, Color::WHITE.with_alpha(0.04));
                p.scene.fill(Rect::new(r.x, r.y + r.h * f, r.w, 1.0), 0.0, Color::WHITE.with_alpha(0.04));
            }
            let mut dot = |x: f32, z: f32, size: f32, color: Color| {
                let at = on_map(r, x, z);
                p.scene.fill(Rect::new(at.0 - size, at.1 - size, size * 2.0, size * 2.0), size, color);
            };
            for (x, z, color, picked, muted) in dots {
                let shown = if muted { 0.3 } else { 1.0 } * dim;
                dot(x, z, if picked { 19.0 } else { 14.0 }, color.with_alpha(0.22 * shown));
                dot(x, z, 8.0, color.with_alpha(shown));
            }
            dot(me_at.0, me_at.1, if picked == you { 19.0 } else { 14.0 }, Color::WHITE.with_alpha(0.18 * dim));
            dot(me_at.0, me_at.1, 7.0, Color::WHITE.with_alpha(dim));
        })
        .w_full()
        .h_full(),
    );

    let mut names = chips();
    for (i, name) in PARTS.iter().copied().chain(["You"]).enumerate() {
        let me = id_at("room-part", i);
        if ui.clicked(me) {
            shell.sound.part = i;
        }
        let color = PART_COLORS.get(i).copied().unwrap_or(Color::WHITE);
        names = names.child(row().gap(6.0).align_center().no_shrink().child(div().size(8.0, 8.0).radius(4.0).bg(color)).child(chip(ui, me, name, picked == i)));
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
        chosen = chosen.child(row_divider()).child(el).child(row_divider()).child(mute);
    }

    let mut walls = chips();
    for (i, name) in ["Soft walls", "Wood", "Concrete"].into_iter().enumerate() {
        let me = id_at("room-walls", i);
        if ui.clicked(me) {
            room.walls = i;
        }
        walls = walls.child(chip(ui, me, name, room.walls == i));
    }
    let (size, bigger) = slider_row(ui, id("room-size"), "Room size", percent(room.size), room.size, 0.0, 1.0, 0.01);
    let (echo, more) = slider_row(ui, id("room-echo"), "Echo", percent(room.amount), room.amount, 0.0, 1.0, 0.01);
    let (loud, louder) = slider_row(ui, id("room-loud"), "Overall loudness", format!("{:+.0} dB", room.level_db), room.level_db, -12.0, 12.0, 1.0);
    room.size = bigger.unwrap_or(room.size);
    room.amount = more.unwrap_or(room.amount);
    room.level_db = louder.unwrap_or(room.level_db);
    let (speakers, flip) = toggle_row(ui, id("room-speakers"), Some("volume"), "I'm listening on speakers", room.speakers);
    room.speakers ^= flip;

    if fx != before {
        set_pref(&mut shell.settings, &FX, json!(fx));
        *dirty = true;
    }
    page("3D sound")
        .child(card_group().child(switch))
        .child(presets)
        .child(picture)
        .child(text("Drag a dot to move that part of the song. The top of the map is in front of you.", font(12.0, TEXT_TERTIARY)).margin(8.0, 0.0, 0.0, 14.0))
        .child(names)
        .child(chosen)
        .child(section_title("Room"))
        .child(walls)
        .child(card_group().child(size).child(row_divider()).child(echo).child(row_divider()).child(loud).child(row_divider()).child(speakers))
}

// the studio mixer

fn meter<'a>(level: f32) -> El<'a> {
    // from -48 db at the left to full at the right
    let along = ((20.0 * level.max(1e-6).log10() + 48.0) / 48.0).clamp(0.0, 1.0);
    let color = if level > 0.98 { Color::hex(0xff8a80) } else { Color::hex(0x4ade80) };
    div().w_full().h(3.0).radius(1.5).bg(Color::WHITE.with_alpha(0.08)).clip().child(div().absolute(Some(0.0), None, Some(0.0), Some(0.0)).w_pct(along).bg(color))
}

fn small_button<'a>(ui: &mut Ui, me: Id, label: &'static str, on: bool) -> El<'a> {
    let h = hover(ui, me);
    row().id(me).size(30.0, 26.0).center().radius(8.0).no_shrink().bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.08 * h) }).child(text(label, bold(12.0, if on { Color::BLACK } else { TEXT })))
}

pub(super) fn render_mixer<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let before = mixer_settings(&shell.settings);
    let mut mix = before.clone();
    if let Some((name, source)) = shell.new_script.take() {
        add_script(shell, &mut mix, name, source);
    }

    let (switch, flip) = toggle_row(ui, id("mix-on"), Some("graphicEq"), "Studio mixer", mix.enabled);
    mix.enabled ^= flip;
    if mix.enabled && shell.playing() {
        ui.keep_moving();
    }
    let peaks = if mix.enabled { mixer::peaks() } else { [0.0; (MASTER + 1) * 2 + 1] };

    let mut strips = col().w_full().gap(12.0).margin(12.0, 0.0, 0.0, 0.0);
    let ids: Vec<usize> = mix.all().map(|b| b.id).collect();
    let mut remove = None;
    for bus in ids {
        strips = strips.child(strip(shell, ui, &mut mix, bus, peaks[bus * 2].max(peaks[bus * 2 + 1]), &mut remove));
    }
    if let Some(bus) = remove {
        mix.buses.retain(|b| b.id != bus);
    }
    if ui.clicked(id("mix-add-bus")) {
        if let Some(free) = mix.free_bus() {
            mix.buses.push(Bus { id: free, ..Bus::default() });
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
        .child(card_group().child(switch))
        .child(text("The song plays through every bus at once, and the master gathers them. Effects run from top to bottom.", font(12.5, TEXT_SECONDARY)).margin(10.0, 0.0, 0.0, 4.0))
        .child(strips)
        .child(row().wrap().gap(10.0).margin(14.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("mix-add-bus"), "Add a bus", false, true)).child(action_pill(ui, id("mix-reset"), "Start over", true, false)))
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

fn strip<'a>(shell: &mut Shell, ui: &mut Ui, mix: &mut Mixer, bus_id: usize, peak: f32, remove: &mut Option<usize>) -> El<'a> {
    let master = bus_id == MASTER;
    let place = mix.buses.iter().position(|b| b.id == bus_id).unwrap_or(0);
    let lone = mix.buses.len() == 1;
    let Some(bus) = mix.bus_mut(bus_id) else { return div() };
    let title = if master { crate::i18n::tr_str("Master").to_string() } else { format!("{} {}", crate::i18n::tr_str("Bus"), place + 1) };

    let mut head = row().w_full().gap(8.0).align_center().child(text_raw(title, bold(15.0, TEXT)).grow(1.0));
    if !master {
        let (mute, solo, gone) = (id_at("mix-mute", bus_id), id_at("mix-solo", bus_id), id_at("mix-remove", bus_id));
        bus.mute ^= ui.clicked(mute);
        bus.solo ^= ui.clicked(solo);
        if ui.clicked(gone) && !lone {
            *remove = Some(bus_id);
        }
        let h = hover(ui, gone);
        head = head
            .child(small_button(ui, mute, "M", bus.mute))
            .child(small_button(ui, solo, "S", bus.solo))
            .child_if(!lone, || row().id(gone).size(30.0, 26.0).center().radius(8.0).bg(Color::WHITE.with_alpha(0.08 * h)).child(icon("close", 11.0, TEXT_SECONDARY)));
    }
    let mut card = col().w_full().p(14.0).gap(10.0).radius(22.0).bg(SURFACE).stroke(1.0, BORDER_SUBTLE).child(head).child(meter(peak));

    if !master {
        let mut parts = row().w_full().wrap().gap(6.0);
        for (i, (name, focus)) in FOCUSES.iter().enumerate() {
            let me = id_pair("mix-focus", bus_id, i);
            if ui.clicked(me) {
                bus.focus = *focus;
            }
            parts = parts.child(chip(ui, me, *name, bus.focus == *focus));
        }
        card = card.child(parts);
    }
    let (gain, louder) = slider_row(ui, id_at("mix-gain", bus_id), "Loudness", format!("{:+.1} dB", bus.gain_db), bus.gain_db, -40.0, 12.0, 0.5);
    let say = if bus.pan.abs() < 0.01 { "0".to_string() } else { format!("{} {:.0}", if bus.pan < 0.0 { "L" } else { "R" }, bus.pan.abs() * 100.0) };
    let (pan, moved) = slider_row(ui, id_at("mix-pan", bus_id), "Balance", say, bus.pan, -1.0, 1.0, 0.02);
    bus.gain_db = louder.unwrap_or(bus.gain_db);
    bus.pan = moved.unwrap_or(bus.pan);
    card = card.child(col().w_full().margin(0.0, -14.0, 0.0, -14.0).child(gain).child(pan));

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
        let h = hover(ui, open);
        let mut block = col().w_full().radius(14.0).bg(Color::WHITE.with_alpha(0.05 + 0.03 * h)).child(
            row()
                .w_full()
                .px(10.0)
                .h(42.0)
                .gap(8.0)
                .align_center()
                .child(row().id(power).size(24.0, 24.0).center().radius(12.0).no_shrink().child(div().size(9.0, 9.0).radius(4.5).bg(if slot.bypass { Color::WHITE.with_alpha(0.2) } else { Color::hex(0x4ade80) })))
                .child(row().id(open).grow(1.0).min_w(0.0).h_full().align_center().child(text_raw(name, bold(13.5, if slot.bypass { TEXT_TERTIARY } else { TEXT }).lines(1))))
                .child_if(i > 0, || row().id(up).size(26.0, 26.0).center().no_shrink().child(text_raw("↑", bold(14.0, TEXT_SECONDARY))))
                .child(row().id(gone).size(26.0, 26.0).center().no_shrink().child(icon("close", 10.0, TEXT_SECONDARY))),
        );
        if !problem.is_empty() {
            block = block.child(text_raw(problem, font(12.0, Color::hex(0xff8a80)).lines(3)).pad(0.0, 12.0, 8.0, 12.0));
        }
        if opened {
            if let Some(held) = bus.slots.iter_mut().find(|s| s.uid == slot.uid) {
                block = block.child(knobs(ui, held, kind));
            }
        }
        card = card.child(block);
    }

    let add = id_at("mix-add", bus_id);
    if ui.clicked(add) {
        shell.sound.adding = (shell.sound.adding != Some(bus_id)).then_some(bus_id);
    }
    let adding = shell.sound.adding == Some(bus_id);
    card = card.child(row().child(action_pill(ui, add, if adding { "Close" } else { "Add effect" }, false, false)));
    if adding {
        let mut list = row().w_full().wrap().gap(7.0);
        for (i, kind) in mixer::kinds().iter().enumerate() {
            let me = id_pair("mix-kind", bus_id, i);
            if ui.clicked(me) {
                shell.sound.slot = Some(mix.add_slot(bus_id, &kind.key, kind.knobs.iter().map(|k| k.def).collect(), None));
                shell.sound.adding = None;
            }
            list = list.child(chip(ui, me, kind.name.as_str(), false));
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
            .child(text("Custom effects are Liveprog (EEL2) scripts, the kind JamesDSP uses.", font(12.0, TEXT_TERTIARY)))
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
    let mut block = col().w_full().pad(0.0, 0.0, 6.0, 0.0);
    if let Some(kind) = kind.filter(|k| !k.presets.is_empty()) {
        let mut presets = row().w_full().wrap().gap(6.0).px(12.0).py(4.0);
        for (i, preset) in kind.presets.iter().enumerate() {
            let me = id_pair("mix-preset", uid, i);
            if ui.clicked(me) {
                slot.values = preset.values.clone();
            }
            presets = presets.child(chip(ui, me, preset.name.as_str(), slot.values == preset.values));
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
    let name = super::settings_prefs::pref_str(&shell.settings, &["audioLab", "headphone", "name"], "").to_string();
    let on = pref_bool(&shell.settings, &["audioLab", "headphone", "enabled"], true);
    let mut out = page("Headphones");
    if name.is_empty() {
        out = out.child(text("Pick your headphones and Hummoth evens out their sound. The measurements come from the AutoEq project.", font(13.0, TEXT_SECONDARY)));
    } else {
        let (switch, flip) = toggle_row(ui, id("hp-on"), Some("volume"), name.clone(), on);
        if flip {
            set_pref(&mut shell.settings, &["audioLab", "headphone", "enabled"], json!(!on));
            *dirty = true;
        }
        if ui.clicked(id("hp-remove")) {
            set_pref(&mut shell.settings, &path, json!({}));
            *dirty = true;
        }
        out = out.child(card_group().child(switch)).child(row().margin(10.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("hp-remove"), "Remove", true, false)));
    }
    let (field, _, _) = text_field(ui, id("hp-search"), &mut shell.sound.search, TextFieldOpts { placeholder: "Search your headphones", icon: Some("search"), clearable: true, ..TextFieldOpts::default() });
    out = out.child(div().w_full().margin(14.0, 0.0, 10.0, 0.0).child(field));
    match &shell.sound.headphones {
        None => out.child(text("Getting the list of headphones…", font(13.0, TEXT_SECONDARY)).p(14.0)),
        Some(Err(message)) => {
            let message = message.clone();
            if ui.clicked(id("hp-retry")) {
                shell.sound.headphones = None;
                shell.sound.asked = false;
            }
            out.child(text(message, font(13.0, TEXT_SECONDARY)).p(14.0)).child(row().child(action_pill(ui, id("hp-retry"), "Try again", false, false)))
        }
        Some(Ok(all)) => {
            let all = all.clone();
            let found = mochy_core::autoeq::search(&all, &shell.sound.search);
            let mut list = card_group();
            for (i, found) in found.iter().take(40).enumerate() {
                let me = id_at("hp-pick", i);
                if ui.clicked(me) {
                    shell.backend.headphone((*found).clone());
                }
                let h = hover(ui, me);
                list = list.child_if(i > 0, row_divider).child(
                    row()
                        .id(me)
                        .w_full()
                        .px(14.0)
                        .py(10.0)
                        .gap(10.0)
                        .align_center()
                        .bg(Color::WHITE.with_alpha(0.05 * h))
                        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text_raw(found.name.clone(), bold(13.5, TEXT).lines(1))).child(text_raw(found.by.clone(), font(12.0, TEXT_SECONDARY).lines(1))))
                        .child_if(found.name == name, || icon("check", 14.0, TEXT)),
                );
            }
            if found.is_empty() {
                list = list.child(text("No headphones by that name.", font(13.0, TEXT_SECONDARY).align(Align::Left)).p(14.0));
            }
            out.child(list)
        }
    }
}
