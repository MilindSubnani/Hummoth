// settings, a page of its own like any other: every group in one list with a search over it, and a tap opens one

use super::devices;
use super::settings_integrations::{self, IntegrationsUi};
use super::settings_prefs::{
    animated_covers_enabled, animations_enabled, autoplay_enabled, background_restriction_enabled, blur_enabled, blur_quality, build_eq_settings,
    canvas_background_enabled, canvas_high_quality, element_blur_enabled, eq_gains, high_bloom_enabled, pref_bool, pref_value, pref_f32, pref_str,
    romanize_enabled, search_matches, set_eq_gains, set_pref, yt_video_enabled, Category, EQ_FREQS, EQ_LABELS, EQ_PRESETS,
};
use super::player_styles::{self, Style};
use super::transition_picture;
use super::Shell;
use crate::audio::eq::curve_db;
use crate::backend::format_bytes;
use crate::gfx::{BlurQuality, Color, Fill, Rect, Scene, TextSystem};
use crate::i18n::tr;
use crate::theme::{bold, font, title, ACCENT, ACCENT_INK, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, paint, row, text, text_raw, Curve, El, Id, Painter, Ui};
pub(super) use crate::widgets::back_button;
use crate::widgets::{bounce, heading, hover, icon_button, line, list_row, page_top, slider, text_field, toggle_switch, word_button, TextFieldOpts};
use mochy_core::library::AppSettings;
use serde_json::json;
use std::borrow::Cow;

const DANGER: Color = Color::hex(0xff8a80);

type Group = (&'static str, &'static [(Category, &'static str)]);
const GROUPS: [Group; 4] = [
    ("Listening", &[(Category::AudioLab, "Sound strings, equaliser, headphones"), (Category::Playback, "Autoplay, crossfade, skipping"), (Category::Local, "Folders to watch")]),
    ("How it looks", &[(Category::NowPlaying, "Player style, lyrics, videos"), (Category::Appearance, "Colours, motion, font, language"), (Category::Easier, "Text size, motion, keyboard, reading aloud"), (Category::Behavior, "Suggestions, language")]),
    ("You and your devices", &[(Category::Profiles, "Who's listening, passcodes"), (Category::Devices, "Your phone and PC together"), (Category::Integrations, "Discord, Last.fm, AI control"), (Category::Modules, "Add-ons from other people"), (Category::Data, "Internet used, saver, kept songs"), (Category::Storage, "Space, backups, moving house")]),
    ("The rest", &[(Category::Advanced, "Sources, updates, starting over"), (Category::Report, "Save a file that says what happened"), (Category::Experimental, "Unfinished things")]),
];

pub(crate) struct SettingsUi {
    pub open: bool,
    pub category: Category,
    pub search: String,
    // the text size being slid to, before it's let go
    pub text_size: Option<f32>,
    pub audio_lab_sub: Option<&'static str>,
    pub devices: devices::DevicesUi,
    pub integrations: IntegrationsUi,
    // typing saves a moment after the last key, so each letter isn't a write to disk
    save_at: Option<f32>,
    // on a phone the list of categories shows first and a tap opens one, and once settings cover the screen the page under them rests
    pub phone_page: bool,
    pub phone_covers: bool,
}

impl Default for SettingsUi {
    fn default() -> Self {
        Self {
            open: false,
            category: Category::AudioLab,
            search: String::new(), text_size: None,
            audio_lab_sub: None,
            devices: devices::DevicesUi::default(),
            integrations: IntegrationsUi::default(),
            save_at: None,
            phone_page: false,
            phone_covers: false,
        }
    }
}

impl SettingsUi {
    // whether the open group is showing a page further in, which has a way back of its own
    fn goes_deeper(&self, theme: bool) -> bool {
        match self.category {
            Category::AudioLab => self.audio_lab_sub.is_some(),
            Category::Integrations => self.integrations.sub.is_some(),
            Category::Devices => self.devices.is_deeper(),
            Category::Modules => theme,
            _ => false,
        }
    }

    pub(crate) fn open_at(&mut self, cat: Category, backend: &crate::backend::Backend) {
        self.open = true;
        self.category = cat;
        self.phone_page = true;
        self.audio_lab_sub = None;
        self.devices.reset_sub();
        self.integrations.reset();
        backend.storage_stats();
        backend.link_state();
    }

    pub(crate) fn close(&mut self, backend: &crate::backend::Backend) {
        if self.devices.is_pairing() {
            backend.link_close_pairing();
        }
        self.open = false;
        self.devices.reset_sub();
        self.integrations.reset();
    }
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, main: Rect) {
    if ui.clicked(id("sp-back")) {
        if shell.settings_ui.phone_page {
            shell.settings_ui.phone_page = false;
        } else {
            shell.settings_ui.close(&shell.backend);
        }
        ui.blur();
    }
    save_if_due(shell, ui);
    // the mixer only measures its buses while someone's looking at them
    crate::audio::mixer::metering(shell.settings_ui.open && shell.settings_ui.audio_lab_sub == Some("mixer"));

    let dur = if !animations_enabled(&shell.settings) { 0.0 } else if shell.settings_ui.open { 0.4 } else { 0.28 };
    let open = ui.flag(id("settings-page"), shell.settings_ui.open, dur);
    if open <= 0.001 {
        shell.settings_ui.phone_covers = false;
        return;
    }
    nav_clicks(shell, ui);
    let (mut dirty, mut reset) = (false, false);
    let side = if shell.phone { 24.0 } else { crate::theme::PAGE_PAD_X };
    let pad = (if shell.phone { shell.insets.top + 4.0 } else { 26.0 }, side, 40.0, side);
    // a page of a page brings its own way back
    let inner = shell.settings_ui.phone_page && shell.settings_ui.goes_deeper(shell.modules.theme_page.is_some());
    let head = (!inner).then(|| back_button(ui, id("sp-back")));
    let page = usize::from(shell.settings_ui.phone_page);
    let turn = ui.anim(id("settings-turn"), page as f32, dur, Curve::Ios);
    let body = if shell.settings_ui.phone_page { group_page(shell, ui, &mut dirty, &mut reset, pad, head) } else { list(shell, ui, pad, head) };
    apply_changes(shell, ui, dirty, reset);
    // the page underneath is the same room, so this one brings the room along as it fades in
    scene.push_opacity(open);
    let look = super::moth::colours(scene);
    super::moth::room(scene, main, &look, (main.x + main.w * 0.8, main.y), (600.0, 600.0));
    let body = col().id(id("sp-card")).w_full().h_full().offset(34.0 * (1.0 - open) + 34.0 * (page as f32 - turn), 0.0).opacity(1.0 - (page as f32 - turn).abs()).child(body);
    ui.render(scene, text_system, body, main);
    scene.pop_opacity();
    shell.settings_ui.phone_covers = open >= 0.999;
}

// a change still waiting to be saved goes to disk once its moment has passed or the settings close, before anything can return early
fn save_if_due(shell: &mut Shell, ui: &mut Ui) {
    let now = ui.time();
    if shell.settings_ui.save_at.is_some_and(|at| now >= at || !shell.settings_ui.open) {
        shell.settings_ui.save_at = None;
        shell.backend.update_settings(shell.settings.clone());
    } else if shell.settings_ui.save_at.is_some() {
        ui.keep_moving();
    }
}

// a category or a search result picked in the sidebar, which on a phone also opens its page
fn nav_clicks(shell: &mut Shell, ui: &mut Ui) {
    if !shell.settings_ui.open {
        return;
    }
    let prev_cat = shell.settings_ui.category;
    for cat in Category::ALL {
        if ui.clicked(id_at("sp-cat", cat as usize)) {
            if prev_cat == Category::Devices && cat != Category::Devices && shell.settings_ui.devices.is_pairing() {
                shell.backend.link_close_pairing();
            }
            shell.settings_ui.category = cat;
            shell.settings_ui.phone_page = true;
            shell.settings_ui.audio_lab_sub = None;
            shell.settings_ui.devices.reset_sub();
            shell.settings_ui.integrations.reset();
            if matches!(cat, Category::Storage | Category::Data) {
                shell.backend.storage_stats();
            } else if cat == Category::Devices {
                shell.backend.link_state();
            }
        }
    }
    // search result clicks jump straight into the matching category/subpage
    let hits = search_matches(&shell.settings_ui.search);
    for (idx, hit) in hits.iter().enumerate() {
        if ui.clicked(id_at("sp-hit", idx)) {
            shell.settings_ui.category = hit.cat;
            shell.settings_ui.phone_page = true;
            shell.settings_ui.audio_lab_sub = hit.sub.filter(|_| hit.cat == Category::AudioLab);
            shell.settings_ui.integrations.reset();
            shell.settings_ui.integrations.sub = hit.sub.filter(|_| hit.cat == Category::Integrations);
            shell.settings_ui.search.clear();
            ui.blur();
        }
    }
}

// changes apply at once and reach the disk a moment after the last one, and a reset puts every setting back first
fn apply_changes(shell: &mut Shell, ui: &Ui, mut dirty: bool, reset: bool) {
    if reset {
        #[cfg(target_os = "linux")]
        let was_top_bar = crate::shell::settings_prefs::top_bar_controls_enabled(&shell.settings);
        shell.settings = AppSettings::default();
        #[cfg(target_os = "linux")]
        if was_top_bar {
            shell.set_top_bar_controls(false);
        }
        dirty = true;
        shell.toast("All settings reset to default.".into());
    }
    if dirty {
        shell.apply_settings();
        shell.settings_ui.save_at = Some(ui.time() + 0.6);
    }
}

// every group of settings, or what matches the words typed over them
fn list<'a>(shell: &mut Shell, ui: &mut Ui, pad: (f32, f32, f32, f32), head: Option<El<'a>>) -> El<'a> {
    let look = TextFieldOpts { placeholder: "Search settings", max_len: 48, icon: Some("search"), clearable: true, ..TextFieldOpts::default() };
    let (search, _, _) = text_field(ui, id("sp-search"), &mut shell.settings_ui.search, look);
    let mut list = col().scroll_y(id("sp-list-scroll")).no_scrollbar().w_full().h_full().pad(pad.0, pad.1, pad.2, pad.3).child_opt(head).child(page_title("Settings")).child(search);
    let query = shell.settings_ui.search.trim();
    if !query.is_empty() {
        let hits = search_matches(query);
        if hits.is_empty() {
            return list.child(text("No settings match that.", font(15.5, TEXT_SECONDARY)).margin(20.0, 0.0, 0.0, 0.0));
        }
        for (i, hit) in hits.into_iter().enumerate() {
            list = list.child(list_row(ui, id_at("sp-hit", i), Some(hit.cat.icon()), hit.title, Some(crate::i18n::tr_str(hit.cat.label()).into()), None));
        }
        return list;
    }
    for (label, cats) in GROUPS {
        list = list.child(section_title(label));
        list = list.child(rows(shell.phone, cats.iter().map(|&(cat, about)| list_row(ui, id_at("sp-cat", cat as usize), Some(cat.icon()), cat.label(), Some(crate::i18n::tr_str(about).into()), None)).collect()));
    }
    list
}

// rows one under another on a phone and two across on a computer
pub(super) fn rows<'a>(phone: bool, all: Vec<El<'a>>) -> El<'a> {
    if phone {
        return col().w_full().children(all);
    }
    let mut out = col().w_full();
    let mut all = all.into_iter();
    while let Some(first) = all.next() {
        let second = all.next().unwrap_or_else(div);
        out = out.child(row().w_full().gap(28.0).align_start().child(first.grow(1.0).w(0.0)).child(second.grow(1.0).w(0.0)));
    }
    out
}

fn group_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool, reset_defaults: &mut bool, pad: (f32, f32, f32, f32), head: Option<El<'a>>) -> El<'a> {
    let scroll_id = id_at("sp-pane", shell.settings_ui.category as usize);
    let body = match shell.settings_ui.category {
        Category::AudioLab => render_audio_lab(shell, ui, dirty),
        Category::Playback => render_playback(shell, ui, dirty),
        Category::NowPlaying => render_now_playing(shell, ui, dirty),
        Category::Behavior => render_behavior(shell, ui, dirty),
        Category::Appearance => render_appearance(shell, ui, dirty),
        Category::Storage => render_storage(shell, ui),
        Category::Devices => devices::render(shell, ui, dirty),
        Category::Integrations => settings_integrations::render(shell, ui, dirty),
        Category::Modules => super::settings_modules::render(shell, ui),
        Category::Profiles => super::profiles::settings_page(shell, ui),
        Category::Local => render_local(shell, ui, dirty),
        Category::Advanced => render_advanced(shell, ui, dirty, reset_defaults),
        Category::Experimental => render_experimental(shell, ui),
        Category::Easier => super::ease::easier(shell, ui, dirty),
        Category::Data => super::ease::data(shell, ui, dirty),
        Category::Report => super::ease::report(shell, ui),
    };
    // while a phone is steered, these same settings win on it too, so a line up top says so
    let body = match shell.steering_remote_name().filter(|_| shell.steer.is_some()) {
        Some(phone) => col()
            .w_full()
            .child(text(crate::i18n::tr(format!("While you control {phone}, the settings you change here change there too.").into()), font(13.0, TEXT_SECONDARY).line_height(1.4)).margin(0.0, 0.0, 14.0, 6.0))
            .child(body),
        None => body,
    };
    let scroll_id = if shell.settings_ui.category == Category::Modules {
        shell.modules.theme_page.as_ref().map_or(scroll_id, |(module, page)| crate::ui::sub(id(module), id(page)))
    } else {
        scroll_id
    };
    col().scroll_y(scroll_id).no_scrollbar().w_full().h_full().pad(pad.0, pad.1, pad.2, pad.3).child_opt(head).child(body)
}

// shared helpers for section titles, card groups and rows
pub(super) fn section_title<'a>(label: &'static str) -> El<'a> {
    heading(label).margin(30.0, 0.0, 4.0, 0.0)
}

pub(super) fn page_title<'a>(label: &'static str) -> El<'a> {
    text(label, title(32.0, TEXT)).margin(2.0, 0.0, 14.0, 0.0)
}

pub(super) fn card_group<'a>() -> El<'a> {
    col().w_full()
}

pub(super) fn toggle_row<'a>(
    ui: &mut Ui,
    me: Id,
    icon_name: Option<&'static str>,
    title: impl Into<Cow<'static, str>>,
    on: bool,
) -> (El<'a>, bool) {
    toggle_row_inner(ui, me, icon_name, title, None, on)
}

#[cfg(target_os = "linux")]
pub(super) fn toggle_row_note<'a>(
    ui: &mut Ui,
    me: Id,
    icon_name: Option<&'static str>,
    title: &'static str,
    note: (&'static str, Color),
    on: bool,
) -> (El<'a>, bool) {
    toggle_row_inner(ui, me, icon_name, title, Some(note), on)
}

fn toggle_row_inner<'a>(
    ui: &mut Ui,
    me: Id,
    icon_name: Option<&'static str>,
    title: impl Into<Cow<'static, str>>,
    note: Option<(&'static str, Color)>,
    on: bool,
) -> (El<'a>, bool) {
    let flipped = ui.clicked(me);
    let switch = toggle_switch(ui, me, on);
    let mut line = list_row(ui, me, icon_name, tr(title.into()).into_owned(), None, Some(switch));
    if let Some((msg, color)) = note {
        line = line.child(text(msg, font(14.0, color)).margin(-6.0, 70.0, 10.0, 0.0));
    }
    (line, flipped)
}

// a switch with a line under its name saying what it does the way it's set now
fn switch_row<'a>(ui: &mut Ui, me: Id, glyph: &'static str, name: &'static str, note: &'static str, on: bool) -> (El<'a>, bool) {
    let switch = toggle_switch(ui, me, on);
    (list_row(ui, me, Some(glyph), name, Some(crate::i18n::tr_str(note).into()), Some(switch)), ui.clicked(me))
}

// a few words to pick one from under a name, and which one was just pressed
pub(super) fn choice_row<'a>(ui: &mut Ui, me: &str, name: &'static str, note: Option<&'static str>, options: &[&'static str], now: Option<usize>) -> (El<'a>, Option<usize>) {
    let mut picked = None;
    let mut words = row().wrap().gap(20.0).margin(2.0, 0.0, 0.0, 0.0);
    for (i, label) in options.iter().enumerate() {
        let option = id_at(me, i);
        if ui.clicked(option) && now != Some(i) {
            picked = Some(i);
        }
        words = words.child(word_button(ui, option, *label, now == Some(i)));
    }
    let body = col().w_full().no_shrink().pad(13.0, 0.0, 6.0, 0.0).child(text(name, bold(16.0, TEXT))).child_opt(note.map(|n| text(n, font(14.0, TEXT_SECONDARY)))).child(words);
    (col().w_full().no_shrink().child(body).child(line()), picked)
}

pub(super) fn action_pill<'a>(ui: &mut Ui, me: Id, label: impl crate::ui::IntoText<'a>, danger: bool, solid: bool) -> El<'a> {
    let h = hover(ui, me);
    let s = bounce(ui, me, 1.02, 0.96);
    let (bg, fg) = if solid {
        (ACCENT, ACCENT_INK)
    } else if danger {
        (Color::rgba(1.0, 0.35, 0.35, 0.14 + 0.08 * h), DANGER)
    } else {
        (LIFT.with_alpha(LIFT.a + 0.07 * h), TEXT)
    };
    row().id(me).h(44.0).px(20.0).radius(22.0).center().no_shrink().bg(bg).scale(s).child(text(label, bold(15.0, fg)))
}

pub(super) fn slider_row<'a>(
    ui: &mut Ui,
    me: Id,
    title: impl crate::ui::IntoText<'a>,
    val_label: String,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
) -> (El<'a>, Option<f32>) {
    let (sl, changed) = slider(ui, me, value, min, max, step);
    let title = title.into_text();
    let sl = sl.says(format!("{title}, {val_label}"));
    let head = row().w_full().justify_between().child(text(title, bold(16.0, TEXT))).child(text(val_label, font(15.0, TEXT_SECONDARY)));
    (col().w_full().no_shrink().pad(14.0, 0.0, 0.0, 0.0).child(head).child(sl).child(line()), changed)
}

fn render_audio_lab<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if ui.clicked(id("alab-back")) {
        shell.settings_ui.audio_lab_sub = None;
    }
    for (open, sub) in [("alab-open-strings", "strings"), ("alab-open-eq", "eq"), ("alab-open-fx", "fx"), ("alab-open-room", "room"), ("alab-open-mixer", "mixer"), ("alab-open-headphones", "headphones")] {
        if ui.clicked(id(open)) {
            shell.settings_ui.audio_lab_sub = Some(sub);
        }
    }
    if ui.clicked(id("alab-open-quality")) {
        shell.settings_ui.audio_lab_sub = Some("quality");
    }
    if ui.clicked(id("alab-open-transition")) {
        shell.settings_ui.audio_lab_sub = Some("transition");
    }

    match shell.settings_ui.audio_lab_sub {
        Some("strings") => super::strings::page(shell, ui, id("alab-back")),
        Some("eq") => render_equalizer(shell, ui, dirty),
        Some("quality") => render_audio_quality(shell, ui, dirty),
        Some("transition") => render_transition_page(shell, ui, dirty),
        Some(sub @ ("fx" | "room" | "mixer" | "headphones")) => {
            let body = match sub {
                "fx" => super::sound::render_effects(shell, ui, dirty),
                "room" => super::sound::render_room(shell, ui, dirty),
                "mixer" => super::sound::render_mixer(shell, ui, dirty),
                _ => super::sound::render_headphones(shell, ui, dirty),
            };
            col().w_full().child(back_button(ui, id("alab-back"))).child(body)
        }
        _ => {
            let on_off = |on: bool| if on { "On" } else { "Off" };
            let fx = super::sound::fx_settings(&shell.settings);
            let headphone = pref_str(&shell.settings, &["audioLab", "headphone", "name"], "").to_string();
            let crossfade = (pref_str(&shell.settings, &["playback", "transition"], "gapless") == "crossfade").then(|| pref_f32(&shell.settings, &["playback", "crossfadeSecs"], 6.0));
            let quality = match shell.settings.audio_quality.as_str() {
                "high" => "Highest",
                "low" => "Data saver",
                _ => "Automatic",
            };
            let ways: [(&str, &'static str, &'static str, String); 7] = [
                ("alab-open-eq", "equaliser", "Equalizer", on_off(pref_bool(&shell.settings, &["audioLab", "eq", "enabled"], false)).into()),
                ("alab-open-fx", "radio", "Reverb & 8D", on_off(fx.reverb.enabled || fx.eight_d.enabled).into()),
                ("alab-open-room", "room", "3D sound", on_off(fx.room.enabled).into()),
                ("alab-open-mixer", "graphicEq", "Studio mixer", on_off(pref_bool(&shell.settings, &["audioLab", "mixer", "enabled"], false)).into()),
                ("alab-open-headphones", "headphones", "Headphones", if headphone.is_empty() { "Pick yours".into() } else { headphone }),
                ("alab-open-transition", "fade", "Between songs", crossfade.map_or("Gapless".into(), |secs| format!("Crossfade · {}s", secs.clamp(1.0, 12.0).round() as i32))),
                ("alab-open-quality", "gem", "Audio Quality", quality.into()),
            ];
            let mut list = Vec::new();
            for (me, glyph, name, state) in ways {
                list.push(list_row(ui, id(me), Some(glyph), name, Some(tr(state.into())), None));
            }
            let even = id("alab-norm-toggle");
            if ui.clicked(even) {
                shell.settings.normalize_volume = !shell.settings.normalize_volume;
                *dirty = true;
            }
            let switch = toggle_switch(ui, even, shell.settings.normalize_volume);
            list.push(list_row(ui, even, Some("volume"), "Even out songs", Some(crate::i18n::tr_str("Quiet and loud songs play at the same level.").into()), Some(switch)));
            // the simple way first, and everything finer under it
            let strings = list_row(ui, id("alab-open-strings"), Some("music"), "Sound strings", Some(crate::i18n::tr_str("Bass, voice, drums, pitch and more, one string each").into()), None);
            col().w_full().child(page_title("Sound")).child(strings).child(heading("Advanced").margin(26.0, 0.0, 6.0, 0.0)).child(rows(shell.phone, list))
        }
    }
}

fn render_transition_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let body = transition_section(shell, ui, dirty);
    col().w_full().child(back_button(ui, id("alab-back"))).child(page_title("Between songs")).child(body)
}

fn render_equalizer<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let enabled = pref_bool(&shell.settings, &["audioLab", "eq", "enabled"], false);
    let auto_preamp = pref_bool(&shell.settings, &["audioLab", "eq", "autoPreamp"], true);
    let preamp = pref_f32(&shell.settings, &["audioLab", "eq", "preamp"], 0.0);
    let preset_id = pref_str(&shell.settings, &["audioLab", "eq", "presetId"], "flat").to_string();
    let mut gains = eq_gains(&shell.settings);

    let (master_row, flip_master) = toggle_row(ui, id("eq-master"), None, "Equalizer on", enabled);
    if flip_master {
        set_pref(&mut shell.settings, &["audioLab", "eq", "enabled"], json!(!enabled));
        *dirty = true;
    }

    let mut presets = row().scroll_x(id("eq-presets")).w_full().gap(20.0).no_shrink();
    for (idx, preset) in EQ_PRESETS.iter().enumerate() {
        let me = id_at("eq-preset", idx);
        if ui.clicked(me) {
            gains = preset.gains;
            set_eq_gains(&mut shell.settings, gains, preset.id);
            set_pref(&mut shell.settings, &["audioLab", "eq", "enabled"], json!(true));
            *dirty = true;
        }
        presets = presets.child(word_button(ui, me, preset.name, preset_id == preset.id));
    }

    // the curve is a string to pull, and whichever point the pull started nearest goes with it
    let string = id("eq-string");
    let mut held = None;
    if let (true, Some(r), Some((from, _)), Some((_, y))) = (ui.dragging(string), ui.rect(string), ui.gesture_origin(string), ui.input.pointer) {
        let at = |i: usize| (r.x + EQ_SIDE + (r.w - EQ_SIDE * 2.0) * eq_band_u(i) - from).abs();
        let band = (0..EQ_FREQS.len()).min_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap_or(0);
        held = Some(band);
        let gain = ((r.y + eq_mid(r.h) - y) / (eq_mid(r.h) - 20.0) * 12.0).clamp(-12.0, 12.0);
        let gain = (gain * 2.0).round() * 0.5;
        if gain != gains[band] {
            gains[band] = gain;
            set_eq_gains(&mut shell.settings, gains, "custom");
            set_pref(&mut shell.settings, &["audioLab", "eq", "enabled"], json!(true));
            *dirty = true;
        }
    }
    let curve = build_eq_settings(&shell.settings);
    let graph = div().id(string).w_full().h(290.0).no_shrink().margin(10.0, 0.0, 6.0, 0.0)
        .child(paint(move |p: &mut Painter<'_>, r: Rect| draw_eq_string(p, r, &curve, &gains, held)).absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));

    let (auto_row, flip_auto) = toggle_row(ui, id("eq-auto-pre"), None, "Auto-preamp", auto_preamp);
    if flip_auto {
        set_pref(&mut shell.settings, &["audioLab", "eq", "autoPreamp"], json!(!auto_preamp));
        *dirty = true;
    }
    let (pre_row, pre_changed) = slider_row(
        ui,
        id("eq-preamp"),
        "Preamp",
        format!("{:+.1} dB", preamp),
        preamp,
        -12.0,
        12.0,
        0.5,
    );
    if let Some(v) = pre_changed {
        set_pref(&mut shell.settings, &["audioLab", "eq", "preamp"], json!(v));
        *dirty = true;
    }
    if ui.clicked(id("eq-reset")) {
        set_eq_gains(&mut shell.settings, [0.0; 6], "flat");
        set_pref(&mut shell.settings, &["audioLab", "eq", "preamp"], json!(0.0));
        *dirty = true;
    }

    let reset = action_pill(ui, id("eq-reset"), "Reset", false, false);
    col()
        .w_full()
        .child(page_top(ui, id("alab-back"), vec![reset]))
        .child(page_title("Equalizer"))
        .child(text("Pull the string. Left is bass, right is sparkle.", font(16.0, TEXT_SECONDARY)))
        .child(graph)
        .child(presets)
        .child(line())
        .child(master_row)
        .child(auto_row)
        .child(pre_row)
}

// how much room the string leaves at either side, and where nothing's turned up or down
const EQ_SIDE: f32 = 26.0;

fn eq_mid(h: f32) -> f32 {
    h * 0.5 - 10.0
}

// the bands stand evenly apart however far their notes are from each other, so a finger can tell them apart
fn eq_freq_at(u: f32) -> f32 {
    let at = u.clamp(0.0, 1.0) * (EQ_FREQS.len() - 1) as f32;
    let i = (at as usize).min(EQ_FREQS.len() - 2);
    EQ_FREQS[i] * (EQ_FREQS[i + 1] / EQ_FREQS[i]).powf(at - i as f32)
}

fn eq_band_u(i: usize) -> f32 {
    i as f32 / (EQ_FREQS.len() - 1) as f32
}

fn draw_eq_string(p: &mut Painter<'_>, r: Rect, eq: &crate::audio::eq::EqSettings, gains: &[f32; 6], held: Option<usize>) {
    let mid = r.y + eq_mid(r.h);
    let reach = eq_mid(r.h) - 20.0;
    let x_at = |u: f32| r.x + EQ_SIDE + (r.w - EQ_SIDE * 2.0) * u;
    // only the points pulled here, a headphone's own correction has its page
    let flat = crate::audio::eq::EqSettings { preamp_db: 0.0, enabled: true, bands: eq.bands.iter().take(EQ_FREQS.len()).map(|b| crate::audio::eq::Band { enabled: true, ..b.clone() }).collect() };
    let y_at = |u: f32| mid - (curve_db(&flat, eq_freq_at(u), 48_000.0) / 12.0).clamp(-1.1, 1.1) * reach;
    for i in 0..EQ_FREQS.len() {
        let x = x_at(eq_band_u(i));
        p.scene.fill(Rect::new(x, r.y + 10.0, 1.0, r.h - 46.0), 0.0, LINE);
        let words = if held == Some(i) { format!("{:+.1} dB", gains[i]) } else { EQ_LABELS[i].to_string() };
        let style = font(14.0, if held == Some(i) { ACCENT } else { TEXT_SECONDARY });
        let wide = p.text.measure(&words, &style).0;
        p.scene.text(p.text, &words, x - wide * 0.5, r.bottom() - 24.0, &style);
    }
    let look = super::moth::colours(p.scene);
    let ink = if eq.enabled { look.figure } else { look.ink.with_alpha(0.4) };
    let points: Vec<(f32, f32)> = (0..=96).map(|i| i as f32 / 96.0).map(|u| (x_at(u), y_at(u))).collect();
    // the light between the string and its rest
    for pair in points.windows(2) {
        let y = (pair[0].1 + pair[1].1) * 0.5;
        let slice = Rect::from_edges(pair[0].0, y.min(mid), pair[1].0, y.max(mid));
        if slice.h > 0.5 {
            p.scene.fill(slice, 0.0, Fill::Linear { from: (0.0, y), to: (0.0, mid), start: ink.with_alpha(0.34), end: ink.with_alpha(0.03) });
        }
    }
    p.scene.path(&points, 2.4, ink);
    for i in 0..EQ_FREQS.len() {
        let u = eq_band_u(i);
        let k = if held == Some(i) { 11.0 } else { 7.0 };
        p.scene.fill(Rect::new(x_at(u) - k, y_at(u) - k, k * 2.0, k * 2.0), k, look.ink);
    }
}

fn render_audio_quality<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    const KINDS: [&str; 3] = ["auto", "high", "low"];
    let now = KINDS.iter().position(|k| *k == shell.settings.audio_quality);
    let (choice, picked) = choice_row(ui, "aq-opt", "Playing", Some("Highest uses about twice the internet."), &["Automatic", "Highest", "Data saver"], now);
    if let Some(i) = picked {
        shell.settings.audio_quality = KINDS[i].to_string();
        shell.settings.high_quality_audio = KINDS[i] != "low";
        *dirty = true;
    }
    col().w_full().child(back_button(ui, id("alab-back"))).child(page_title("Audio Quality")).child(choice)
}

// playback

fn render_playback<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let pause_mute = pref_bool(&shell.settings, &["playback", "pauseOnMute"], false);
    let remember = pref_bool(&shell.settings, &["playback", "rememberState"], true);
    let keep_shuffle = pref_bool(&shell.settings, &["playback", "persistentShuffle"], false);
    let skip_silence = pref_bool(&shell.settings, &["playback", "skipSilence"], false);
    let no_auto_skip = pref_bool(&shell.settings, &["playback", "disableAutoSkip"], false);
    let timeout = pref_f32(&shell.settings, &["playback", "skipTimeoutSecs"], 12.0);

    let (r_norm, f_norm) = toggle_row(ui, id("pb-norm"), Some("volume"), "Even out songs", shell.settings.normalize_volume);
    let (r_mute, f_mute) = toggle_row(ui, id("pb-mute"), Some("mute"), "Pause when muted", pause_mute);
    let (r_rem, f_rem) = toggle_row(ui, id("pb-rem"), Some("clock"), "Save last state", remember);
    let (r_shuf, f_shuf) = toggle_row(ui, id("pb-shuf"), Some("shuffle"), "Keep shuffle on", keep_shuffle);
    let (r_sil, f_sil) = toggle_row(ui, id("pb-sil"), Some("next"), "Skip silence", skip_silence);
    let (r_fail, f_fail) = toggle_row(ui, id("pb-fail"), Some("pause"), "Don't skip on failure", no_auto_skip);
    let (r_to, to_changed) = slider_row(ui, id("pb-timeout"), "Skip timeout", format!("{}s", timeout as i32), timeout, 5.0, 30.0, 1.0);
    let autoplay = autoplay_enabled(&shell.settings);
    let (r_auto, f_auto) = toggle_row(ui, id("pb-autoplay"), Some("radio"), "Autoplay", autoplay);
    if f_auto {
        set_pref(&mut shell.settings, &["playback", "autoplay"], json!(!autoplay));
        *dirty = true;
    }
    let transition = transition_section(shell, ui, dirty);

    if f_norm {
        shell.settings.normalize_volume = !shell.settings.normalize_volume;
        *dirty = true;
    }
    if f_mute {
        set_pref(&mut shell.settings, &["playback", "pauseOnMute"], json!(!pause_mute));
        *dirty = true;
    }
    if f_rem {
        set_pref(&mut shell.settings, &["playback", "rememberState"], json!(!remember));
        *dirty = true;
    }
    if f_shuf {
        set_pref(&mut shell.settings, &["playback", "persistentShuffle"], json!(!keep_shuffle));
        *dirty = true;
    }
    if f_sil {
        set_pref(&mut shell.settings, &["playback", "skipSilence"], json!(!skip_silence));
        *dirty = true;
    }
    if f_fail {
        set_pref(&mut shell.settings, &["playback", "disableAutoSkip"], json!(!no_auto_skip));
        *dirty = true;
    }
    if let Some(v) = to_changed {
        set_pref(&mut shell.settings, &["playback", "skipTimeoutSecs"], json!(v));
        *dirty = true;
    }

    col()
        .w_full()
        .child(page_title("Playback"))
        .child(card_group().child(r_auto).child(r_norm).child(r_mute).child(r_rem).child(r_shuf))
        .child(section_title("Transition"))
        .child(transition)
        .child(section_title("Skipping & Recovery"))
        .child(card_group().child(r_sil).child(r_fail).child(r_to))
}

// gapless or crossfade, each a card with the phone's picture of how the songs meet, and the fade's length under it
fn transition_section<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let mode = pref_str(&shell.settings, &["playback", "transition"], "gapless").to_string();
    let secs = pref_f32(&shell.settings, &["playback", "crossfadeSecs"], 6.0).clamp(1.0, 12.0);
    let crossfade = mode == "crossfade";
    let overlap = ui.flag(id("pb-meet"), crossfade, 0.4) * (0.18 + 0.62 * (secs - 1.0) / 11.0) + 0.04;
    let (choice, picked) = choice_row(ui, "pb-transition", "One song into the next", None, &["No gap", "Crossfade"], Some(usize::from(crossfade)));
    if let Some(i) = picked {
        set_pref(&mut shell.settings, &["playback", "transition"], json!(["gapless", "crossfade"][i]));
        *dirty = true;
    }
    let mut block = col().w_full().child(transition_picture::picture(ui, id("pb-picture"), overlap, crossfade).w_full().h(120.0).margin(8.0, 0.0, 6.0, 0.0)).child(choice);
    if crossfade {
        let (r_len, len_changed) = slider_row(ui, id("pb-xfade"), "Length", format!("{}s", secs.round() as i32), secs, 1.0, 12.0, 1.0);
        if let Some(v) = len_changed {
            set_pref(&mut shell.settings, &["playback", "crossfadeSecs"], json!(v));
            *dirty = true;
        }
        block = block.child(r_len);
    }
    block
}

// now playing

fn render_now_playing<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let size = (shell.settings.lyrics_size as f32).clamp(0.8, 1.35);
    let high_bloom = high_bloom_enabled(&shell.settings);
    let romanize = romanize_enabled(&shell.settings);
    // the switch shows what was picked, and data saver can still keep covers still without flipping it
    let anim_covers = pref_bool(&shell.settings, &["nowPlaying", "animatedCovers"], true);

    let (r_size, size_changed) = slider_row(
        ui,
        id("np-ly-size"),
        "Lyrics text size",
        format!("{}%", (size * 100.0).round() as i32),
        size,
        0.8,
        1.35,
        0.05,
    );
    let offset_s = (shell.settings.lyrics_offset_ms as f32 / 1000.0).clamp(-5.0, 5.0);
    let offset_label = if shell.settings.lyrics_offset_ms == 0 {
        "0.00s".to_string()
    } else {
        format!("{:+.2}s", offset_s)
    };
    let (r_offset, offset_changed) = slider_row(ui, id("np-ly-offset"), "Lyrics timing offset", offset_label, offset_s, -5.0, 5.0, 0.05);
    let (r_rom, f_rom) = switch_row(ui, id("np-ly-rom"), "lyrics", "Romanise lyrics", if romanize { "Shown in letters you can read" } else { "Shown as they were written" }, romanize);
    let hangul = super::settings_prefs::hangul_readings(&shell.settings);
    let (r_hangul, f_hangul) = toggle_row(ui, id("np-ly-hangul"), Some("lyrics"), "Readings in Hangul (Japanese, Chinese)", hangul);
    let (r_blur, f_blur) = switch_row(ui, id("np-ly-blur"), "expand", "Distance blur", if shell.settings.lyrics_blur { "Lines far away go soft" } else { "Every line stays sharp" }, shell.settings.lyrics_blur);
    let (r_bloom, f_bloom) = switch_row(ui, id("np-ly-bloom"), "sparkles", "High quality bloom", if high_bloom { "The line being sung glows" } else { "No glow" }, high_bloom);
    let (r_cov, f_cov) = switch_row(ui, id("np-anim-cov"), "album", "Animated covers", if anim_covers { "Covers move when the song has one" } else { "Covers stay still" }, anim_covers);
    let hq_cov = pref_bool(&shell.settings, &["nowPlaying", "canvasBestQuality"], true);
    let (r_hq, f_hq) = toggle_row(ui, id("np-anim-hq"), Some("expand"), "High quality animated covers", hq_cov);
    let yt_vid = pref_bool(&shell.settings, &["nowPlaying", "ytVideoBackground"], false);
    let (r_yt, f_yt) = toggle_row(ui, id("np-yt-vid"), Some("play"), "YouTube video background", yt_vid);
    let canvas_bg = canvas_background_enabled(&shell.settings);
    let (r_cbg, f_cbg) = toggle_row(ui, id("np-canvas-bg"), Some("sparkles"), "Show it behind the player too", canvas_bg);
    let style = player_style_section(shell, ui, dirty);
    if f_cbg {
        set_pref(&mut shell.settings, &["nowPlaying", "canvasBackground"], json!(!canvas_bg));
        *dirty = true;
    }
    if let Some(v) = size_changed {
        shell.settings.lyrics_size = v as f64;
        *dirty = true;
    }
    if let Some(v) = offset_changed {
        shell.settings.lyrics_offset_ms = (v * 1000.0).round() as i32;
        *dirty = true;
    }
    if f_rom {
        set_pref(&mut shell.settings, &["nowPlaying", "romanizeLyrics"], json!(!romanize));
        *dirty = true;
    }
    // the readings are worked out as lyrics load, so the song playing now loads its lyrics again to show the change at once
    if f_hangul {
        set_pref(&mut shell.settings, &["nowPlaying", "hangulReadings"], json!(!hangul));
        super::romanize::HANGUL.store(!hangul, std::sync::atomic::Ordering::Relaxed);
        if let (Some(song), super::LyricsState::Found(_)) = (shell.current.clone(), &shell.lyrics) {
            let pick = shell.lyrics_source.map_or(crate::backend::LyricsPick::Usual, crate::backend::LyricsPick::Provider);
            shell.backend.lyrics(song, pick);
        }
        *dirty = true;
    }
    if f_blur {
        shell.settings.lyrics_blur = !shell.settings.lyrics_blur;
        *dirty = true;
    }
    if f_bloom {
        set_pref(&mut shell.settings, &["nowPlaying", "lyricsHighBloom"], json!(!high_bloom));
        shell.settings.lyrics_glow = !high_bloom;
        *dirty = true;
    }
    if f_cov {
        set_pref(&mut shell.settings, &["nowPlaying", "animatedCovers"], json!(!anim_covers));
        *dirty = true;
    }
    if f_hq {
        set_pref(&mut shell.settings, &["nowPlaying", "canvasBestQuality"], json!(!hq_cov));
        *dirty = true;
    }
    if f_yt {
        set_pref(&mut shell.settings, &["nowPlaying", "ytVideoBackground"], json!(!yt_vid));
        *dirty = true;
    }
    if (f_cov || f_hq) && animated_covers_enabled(&shell.settings) {
        let hq = canvas_high_quality(&shell.settings);
        if let Some(song) = shell.current.clone() {
            shell.backend.canvas(song, hq);
        }
        if let Some((aid, url)) = shell.artist.as_ref().and_then(|a| Some((a.id.clone(), a.video()?.to_string()))) {
            shell.backend.artist_clip(&aid, &url, hq);
        }
        if let Some(page) = shell.route.as_ref() {
            if let Some(Ok(col_data)) = &page.loaded {
                let key = format!("{:?}", page.opened.id);
                let is_album = matches!(page.opened.id, crate::backend::CollectionId::Album(_));
                shell.backend.collection_canvas(key, col_data.title.clone(), col_data.subtitle.clone(), is_album, col_data.songs.first().cloned(), hq);
            }
        }
    }
    if (f_yt || f_hq) && yt_video_enabled(&shell.settings) {
        if let Some(song) = shell.current.clone() {
            shell.backend.video_stream(song, canvas_high_quality(&shell.settings));
        }
    }

    col()
        .w_full()
        .child(page_title("Now playing"))
        .child(section_title("Player style"))
        .child(style)
        .child(section_title("Words and covers"))
        .child(
            rows(shell.phone, vec![r_blur, r_bloom, r_rom, r_cov]),
        )
        .child(section_title("Fine-tuning"))
        .child(
            card_group()
                .child(r_size)
                .child(r_offset)
                .child_if(romanize, || r_hangul)
                .child_if(anim_covers, || r_hq)
                .child(r_yt)
                .child_if(anim_covers || yt_vid, || r_cbg),
        )
}

// every look the full player has, each a tiny one drawn with the playing song's cover
fn player_style_section<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let now = player_styles::picked(&shell.settings);
    let url = shell.current.as_ref().map(|s| s.thumbnail.clone()).unwrap_or_default();
    let cover = shell.images.get(&shell.backend, &url, 128.0, 128.0, 2.0);
    let phone = shell.phone;
    let mut cards = Vec::new();
    for (i, (style, _, label)) in player_styles::STYLES.into_iter().enumerate() {
        let me = id_at("np-style", i);
        if ui.clicked(me) && style != now {
            player_styles::pick(shell, style);
            *dirty = true;
        }
        let picked = ui.flag(crate::ui::sub(me, 3), style == now, 0.3);
        let lit = hover(ui, me);
        let picture = paint(move |p: &mut Painter<'_>, r: Rect| {
            p.scene.push_clip(r, 14.0);
            player_styles::preview(p, r, style, cover, phone);
            p.scene.pop_clip();
            p.scene.stroke(r, 14.0, 1.0 + picked, LINE.lerp(ACCENT, picked));
        });
        cards.push(col().id(me).w(0.0).grow(1.0).gap(9.0).align_center().scale(bounce(ui, me, 1.02, 0.97)).child(picture.w_full().h(if phone { 220.0 } else { 134.0 })).child(text(label, bold(15.0, TEXT_SECONDARY.lerp(TEXT, picked.max(lit)))).align_center()));
    }
    let mut grid = col().w_full().gap(20.0).margin(14.0, 0.0, 0.0, 0.0);
    let mut cards = cards.into_iter();
    loop {
        let line: Vec<El<'a>> = cards.by_ref().take(3).collect();
        if line.is_empty() {
            break;
        }
        let short = 3 - line.len();
        grid = grid.child(row().w_full().gap(14.0).align_start().children(line).children((0..short).map(|_| div().w(0.0).grow(1.0))));
    }
    let twelve = pref_bool(&shell.settings, &["nowPlaying", "bedside12h"], true);
    let (r_12, f_12) = toggle_row(ui, id("np-12h"), Some("clock"), "12 hour clock at the bedside", twelve);
    if f_12 {
        set_pref(&mut shell.settings, &["nowPlaying", "bedside12h"], json!(!twelve));
        *dirty = true;
    }
    col().w_full().child(grid).child_if(now.is_dark(), || r_12)
}

// app behaviour

fn render_behavior<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let bg_restrict = background_restriction_enabled(&shell.settings);

    let (r_bg, f_bg) = toggle_row(ui, id("bh-bg-restrict"), Some("clock"), "Background restriction", bg_restrict);
    let (r_exp, f_exp) = toggle_row(ui, id("bh-exp"), Some("close"), "Hide explicit songs on Home", shell.settings.hide_explicit);

    let no_ai = pref_bool(&shell.settings, &["behavior", "hideAiMusic"], true);
    let (r_ai, f_ai) = toggle_row(ui, id("bh-ai"), Some("sparkles"), "Leave AI-made music out of suggestions", no_ai);
    if f_ai {
        set_pref(&mut shell.settings, &["behavior", "hideAiMusic"], json!(!no_ai));
        *dirty = true;
    }

    if f_bg {
        set_pref(&mut shell.settings, &["behavior", "backgroundRestriction"], json!(!bg_restrict));
        *dirty = true;
    }
    if f_exp {
        shell.settings.hide_explicit = !shell.settings.hide_explicit;
        *dirty = true;
    }

    let spacer = div().h(8.0);
    let group = card_group()
        .child(r_bg)
        .child(r_exp)
        .child(r_ai)
        .child(spacer)
        .child(language_row(shell, ui, dirty));
    #[cfg(any(target_os = "linux", windows))]
    let group = tray_rows(shell, ui, dirty, group);

    col()
        .w_full()
        .child(page_title("Behaviour"))
        .child(group)
        .child(section_title("Not suggested to you"))
        .child(hidden_list(shell, ui))
}

// the artists and songs someone asked not to be shown, each with a way back
fn hidden_list<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let hidden = shell.marks.hidden();
    let mut group = card_group();
    if hidden.is_empty() {
        return group.child(text("Block an artist or a song from its menu, and it shows up here.", font(15.5, TEXT_SECONDARY)).margin(8.0, 0.0, 0.0, 0.0));
    }
    let undo = (0..hidden.len()).find(|i| ui.clicked(id_at("bh-unhide", *i)));
    for (i, (place, _, name)) in hidden.iter().enumerate() {
        let kind = if *place == "blockedArtists" { "Artist" } else { "Song" };
        let undo = action_pill(ui, id_at("bh-unhide", i), "Allow again", false, false);
        group = group.child(list_row(ui, id_at("bh-hidden", i), Some("block"), name.clone(), Some(crate::i18n::tr_str(kind).into()), Some(undo)));
    }
    if let Some((place, key, _)) = undo.map(|i| hidden[i].clone()) {
        shell.unhide(place, &key);
    }
    group
}

// keep playing in the tray, and the gnome top bar buttons when gnome is the desktop
#[cfg(any(target_os = "linux", windows))]
fn tray_rows<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool, group: El<'a>) -> El<'a> {
    let close_to_tray = crate::shell::settings_prefs::close_to_tray_enabled(&shell.settings);
    let (r_tray, f_tray) = toggle_row(ui, id("bh-tray"), Some("winMin"), "Keep playing in tray when closed", close_to_tray);
    if f_tray {
        set_pref(&mut shell.settings, &["behavior", "closeToTray"], json!(!close_to_tray));
        *dirty = true;
    }
    let group = group.child(r_tray);
    #[cfg(windows)]
    {
        return group;
    }
    #[cfg(target_os = "linux")]
    {
    if !crate::gnome_panel::is_gnome_session() {
        return group;
    }
    let top_bar = crate::shell::settings_prefs::top_bar_controls_enabled(&shell.settings);
    let note = if top_bar && shell.top_bar_extension_active() {
        ("Active in your GNOME top bar", ACCENT)
    } else if top_bar {
        ("Installed. Log out and back in once so GNOME can load it.", Color::hex(0xfbbf24))
    } else {
        ("Shows Hummoth, Previous, Play/Pause and Next in the top bar", TEXT_SECONDARY)
    };
    let (r_bar, f_bar) = toggle_row_note(ui, id("bh-topbar"), Some("play"), "Show playback buttons in top bar (GNOME)", note, top_bar);
    if f_bar {
        let next = !top_bar;
        set_pref(&mut shell.settings, &["behavior", "topBarControls"], json!(next));
        shell.set_top_bar_controls(next);
        *dirty = true;
    }
    group.child(r_bar)
    }
}

// customisation

fn render_appearance<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let cover_r = pref_f32(&shell.settings, &["appearance", "coverRadius"], 14.0).clamp(0.0, 24.0);
    let blur = blur_enabled(&shell.settings);
    let el_blur = element_blur_enabled(&shell.settings);
    let anim = animations_enabled(&shell.settings);
    let sq = player_styles::picked(&shell.settings) == Style::Square;
    let song_colours = pref_bool(&shell.settings, &["appearance", "songColours"], true);
    let amb = shell.settings.animated_backgrounds;

    let (c_sq, f_sq) = switch_row(ui, id("ap-square"), "album", "Square player", if sq { "The cover as a card" } else { "The cover fills its side" }, sq);
    let (c_blur, f_blur) = switch_row(ui, id("ap-blur"), "expand", "Blur", if blur { "Frosted glass" } else { "Plain colour" }, blur);
    let (c_anim, f_anim) = switch_row(ui, id("ap-anim"), "play", "Animations", if anim { "Everything moves" } else { "As little as possible" }, anim);
    let (c_amb, f_amb) = switch_row(ui, id("ap-amb"), "sparkles", "Ambient backdrop", if amb { "The light drifts" } else { "The light stays put" }, amb);

    let (r_sc, f_sc) = toggle_row(ui, id("ap-sc"), Some("album"), "Colours from the playing song", song_colours);
    let (r_rad, rad_changed) = slider_row(ui, id("ap-rad"), "Cover rounding", format!("{} px", cover_r.round() as i32), cover_r, 0.0, 24.0, 2.0);
    let r_bq = blur_quality_row(shell, ui, dirty);
    let (r_eb, f_eb) = toggle_row(ui, id("ap-eb"), Some("lyrics"), "Soft blur on lyrics & sections", el_blur);
    let (r_hero, f_hero) = toggle_row(ui, id("ap-hero"), Some("home"), "Auto-advance Home hero", shell.settings.hero_auto_turn);

    if f_sq {
        let next = !sq;
        set_pref(&mut shell.settings, &["nowPlaying", "squarePlayer"], json!(next));
        set_pref(&mut shell.settings, &["nowPlaying", "playerStyle"], json!(if next { "square" } else { "edge" }));
        *dirty = true;
    }
    if let Some(v) = rad_changed {
        set_pref(&mut shell.settings, &["appearance", "coverRadius"], json!(v));
        *dirty = true;
    }
    if f_sc {
        set_pref(&mut shell.settings, &["appearance", "songColours"], json!(!song_colours));
        *dirty = true;
    }
    if f_hero {
        shell.settings.hero_auto_turn = !shell.settings.hero_auto_turn;
        *dirty = true;
    }
    if f_amb {
        shell.settings.animated_backgrounds = !shell.settings.animated_backgrounds;
        *dirty = true;
    }
    if f_blur {
        set_pref(&mut shell.settings, &["appearance", "blur"], json!(!blur));
        *dirty = true;
    }
    if f_eb {
        set_pref(&mut shell.settings, &["appearance", "elementBlur"], json!(!el_blur));
        *dirty = true;
    }
    if f_anim {
        set_pref(&mut shell.settings, &["appearance", "animations"], json!(!anim));
        *dirty = true;
    }

    col()
        .w_full()
        .child(page_title("Look"))
        .child(
            rows(shell.phone, vec![c_sq, c_blur, c_anim, c_amb]),
        )
        .child(section_title("Fine-tuning"))
        .child(card_group().child(r_sc).child(r_rad).child(r_bq).child(r_eb).child(r_hero))
        .child(section_title("Home page"))
        .child(home_card(shell, ui, dirty))
        .child(section_title("Font"))
        .child(font_card(shell, ui, dirty))
}

// home with or without its big banner, and its rows to hide or move
fn home_card<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let compact = pref_bool(&shell.settings, &["home", "compact"], false);
    let (top, flipped) = toggle_row(ui, id("hm-compact"), Some("home"), "Big banner on top", !compact);
    if flipped {
        set_pref(&mut shell.settings, &["home", "compact"], json!(!compact));
        *dirty = true;
    }
    let mut layout = crate::pages::sections::Layout { order: pref_value(&shell.settings, &["home", "order"]), hidden: pref_value(&shell.settings, &["home", "hidden"]) };
    let slots = layout.slots();
    let mut card = card_group().child(top);
    let mut moved = None;
    for (i, (key, name)) in slots.iter().enumerate() {
        let (up, down, show) = (id_at("hm-up", i), id_at("hm-down", i), id_at("hm-show", i));
        let shown = !layout.hidden.iter().any(|k| k == key);
        if ui.clicked(up) && i > 0 {
            moved = Some((i, i - 1));
        }
        if ui.clicked(down) && i + 1 < slots.len() {
            moved = Some((i, i + 1));
        }
        if ui.clicked(show) {
            if shown {
                layout.hidden.push(key.to_string());
            } else {
                layout.hidden.retain(|k| k != key);
            }
            set_pref(&mut shell.settings, &["home", "hidden"], json!(layout.hidden));
            *dirty = true;
        }
        let steps = row().gap(2.0).no_shrink()
            .child(step_button(ui, up, "up", i > 0))
            .child(step_button(ui, down, "down", i + 1 < slots.len()))
            .child(toggle_switch(ui, show, shown).id(show).margin(0.0, 0.0, 0.0, 8.0));
        let line = row().w_full().h(58.0).no_shrink().child(text(*name, bold(16.0, if shown { TEXT } else { TEXT_SECONDARY })).grow(1.0).min_w(0.0)).child(steps)
            .child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE));
        card = card.child(line);
    }
    if let Some((from, to)) = moved {
        let mut order: Vec<&str> = slots.iter().map(|(key, _)| *key).collect();
        order.swap(from, to);
        set_pref(&mut shell.settings, &["home", "order"], json!(order));
        *dirty = true;
    }
    card
}

// moves a row up or down, faint when there's nowhere left to go
fn step_button<'a>(ui: &mut Ui, me: Id, glyph: &'static str, on: bool) -> El<'a> {
    icon_button(ui, me, glyph, (18.0, 18.0), 40.0, 0.76).opacity(if on { 1.0 } else { 0.25 })
}

// the app's own letters, or a font file of someone's own
fn font_card<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if ui.clicked(id("ap-font")) {
        shell.backend.pick_font();
    }
    if ui.clicked(id("ap-font-back")) {
        set_pref(&mut shell.settings, &["appearance", "font"], json!(null));
        *dirty = true;
    }
    let name = pref_str(&shell.settings, &["appearance", "font", "name"], "").to_string();
    let mut buttons = row().gap(8.0).margin(12.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("ap-font"), "Choose a font", false, false));
    if !name.is_empty() {
        buttons = buttons.child(action_pill(ui, id("ap-font-back"), "Use Hummoth's", false, false));
    }
    let shown = if name.is_empty() { text("Figtree and Unbounded", bold(16.0, TEXT)) } else { text_raw(name, bold(16.0, TEXT).lines(1)) };
    col().w_full().margin(8.0, 0.0, 0.0, 0.0).child(shown).child(text("Any .ttf or .otf file works.", font(14.5, TEXT_SECONDARY))).child(buttons)
}

// the app's language: the computer's own, or english, korean, spanish, french, portuguese whatever the computer uses
fn language_row<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let opts = [
        ("system", "System"),
        ("en", "English"),
        ("ko", "한국어"),
        ("es", "Español"),
        ("fr", "Français"),
        ("pt-BR", "Português (BR)"),
    ];
    let current = super::settings_prefs::language(&shell.settings).to_string();

    let now = opts.iter().position(|(value, _)| *value == current);
    let (line, picked) = choice_row(ui, "bh-lang", "Language", None, &opts.map(|(_, label)| label), now);
    if let Some(i) = picked {
        set_pref(&mut shell.settings, &["behavior", "language"], json!(opts[i].0));
        crate::i18n::set_choice(opts[i].0);
        // korean lyrics drop their romanised line in korean, so the song playing now loads its lyrics again
        if let (Some(song), super::LyricsState::Found(_)) = (shell.current.clone(), &shell.lyrics) {
            let pick = shell.lyrics_source.map_or(crate::backend::LyricsPick::Usual, crate::backend::LyricsPick::Provider);
            shell.backend.lyrics(song, pick);
        }
        *dirty = true;
    }
    line
}

// how sharp blurs are, with a line saying what the picked one costs
fn blur_quality_row<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    const KINDS: [(BlurQuality, &str); 3] = [(BlurQuality::UltraLow, "ultraLow"), (BlurQuality::Low, "low"), (BlurQuality::High, "high")];
    let current = blur_quality(&shell.settings);
    let note = match current {
        BlurQuality::UltraLow => "Lightest, for older computers",
        BlurQuality::Low => "Balanced look and speed",
        BlurQuality::High => "Smoothest, uses more of the GPU",
    };
    let (line, picked) = choice_row(ui, "ap-bq", "Blur quality", Some(note), &["Ultra low", "Low", "High"], KINDS.iter().position(|(q, _)| *q == current));
    if let Some(i) = picked {
        set_pref(&mut shell.settings, &["appearance", "blurQuality"], json!(KINDS[i].1));
        *dirty = true;
    }
    line
}

// storage

fn render_storage<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    if ui.clicked(id("st-clear")) {
        shell.backend.clear_cache();
    }
    if ui.clicked(id("st-export")) {
        shell.backend.export_user_data();
    }
    if ui.clicked(id("st-import")) {
        shell.backend.import_user_data();
    }
    let st = shell.storage;
    let kept: [(&'static str, &'static str, u64); 3] = [("library", "Library", st.library_bytes), ("music", "Songs from this device", st.local_bytes), ("album", "Playlist covers", st.covers_bytes)];
    let mut list = card_group();
    for (i, (glyph, name, bytes)) in kept.into_iter().enumerate() {
        list = list.child(list_row(ui, id_at("st-kept", i), Some(glyph), name, None, Some(text(format_bytes(bytes), font(15.5, TEXT_SECONDARY)))));
    }
    let does = card_group()
        .child(list_row(ui, id("st-clear"), Some("trash"), "Clear the cache", Some(crate::i18n::tr_str("Covers and pages load again when you open them.").into()), None))
        .child(list_row(ui, id("st-export"), Some("share"), "Save a copy of everything", Some(crate::i18n::tr_str("Your library, playlists and settings in one file.").into()), None))
        .child(list_row(ui, id("st-import"), Some("download"), "Bring a copy back", None, None));
    col().w_full().child(page_title("Storage and backups")).child(list).child(section_title("Looking after it")).child(does).child(super::backups::section(shell, ui))
}

// local music

fn render_local<'a>(shell: &mut Shell, ui: &mut Ui, _dirty: &mut bool) -> El<'a> {
    if ui.clicked(id("loc-add")) {
        shell.backend.pick_music_folder();
    }
    if ui.clicked(id("loc-files")) {
        shell.backend.pick_local_files();
    }
    if ui.clicked(id("loc-scan-os")) {
        shell.backend.scan_os_local();
    }
    if ui.clicked(id("loc-rescan")) {
        shell.backend.rescan_local();
    }
    let mut remove_folder = None;
    for (idx, folder) in shell.settings.shared_folders.iter().enumerate() {
        if ui.clicked(id_at("loc-rm", idx)) {
            remove_folder = Some(folder.clone());
        }
    }
    if let Some(folder) = remove_folder {
        shell.backend.remove_local_folder(folder);
    }
    let mut remove_file = None;
    for (idx, file) in shell.settings.local_files.iter().enumerate() {
        if ui.clicked(id_at("loc-file-rm", idx)) {
            remove_file = Some(file.clone());
        }
    }
    if let Some(file) = remove_file {
        shell.backend.remove_local_file(file);
    }

    let mut list = card_group();
    if shell.settings.shared_folders.is_empty() {
        list = list.child(text("No folders yet. Songs play straight from the disk, nothing is copied.", font(15.5, TEXT_SECONDARY)).margin(8.0, 0.0, 0.0, 0.0));
    } else {
        for (idx, folder) in shell.settings.shared_folders.iter().enumerate() {
            let remove = action_pill(ui, id_at("loc-rm", idx), "Remove", true, false);
            list = list.child(list_row(ui, id_at("loc-folder", idx), Some("folder"), folder.clone(), None, Some(remove)));
        }
    }

    let mut out = col()
        .w_full()
        .child(page_title("Music folders"))
        .child(
            row()
                .w_full()
                .wrap()
                .gap(10.0)
                .margin(0.0, 0.0, 14.0, 0.0)
                .child_if(!crate::system::MOBILE, || action_pill(ui, id("loc-add"), "Add folder", false, true))
                .child(action_pill(ui, id("loc-files"), "Import songs", false, crate::system::MOBILE))
                .child_if(!crate::system::MOBILE, || action_pill(ui, id("loc-scan-os"), "Look everywhere", false, false))
                .child(action_pill(ui, id("loc-rescan"), "Rescan now", false, false)),
        )
        .child_if(!crate::system::MOBILE, || section_title("Watched folders"))
        .child_if(!crate::system::MOBILE, || list);

    if !shell.settings.local_files.is_empty() {
        let mut files = card_group();
        for (idx, file) in shell.settings.local_files.iter().enumerate() {
            let name = std::path::Path::new(file)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(file.as_str())
                .to_string();
            let remove = action_pill(ui, id_at("loc-file-rm", idx), "Remove", true, false);
            files = files.child(list_row(ui, id_at("loc-file", idx), Some("music"), name, None, Some(remove)));
        }
        out = out.child(section_title("Imported files")).child(files);
    }
    out
}

// advanced

fn render_advanced<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool, reset_defaults: &mut bool) -> El<'a> {
    let providers = shell.settings.provider_metas();

    // handle provider reorder / enable clicks
    for (idx, p) in providers.iter().enumerate() {
        if ui.clicked(id_at("prov-up", idx)) && idx > 0 {
            let mut order: Vec<String> = providers.iter().map(|m| m.id.clone()).collect();
            order.swap(idx, idx - 1);
            shell.settings.lyrics_provider_order = order;
            *dirty = true;
        }
        if ui.clicked(id_at("prov-dn", idx)) && idx + 1 < providers.len() {
            let mut order: Vec<String> = providers.iter().map(|m| m.id.clone()).collect();
            order.swap(idx, idx + 1);
            shell.settings.lyrics_provider_order = order;
            *dirty = true;
        }
        if ui.clicked(id_at("prov-tog", idx)) {
            if p.enabled {
                if !shell.settings.lyrics_providers_disabled.contains(&p.id) {
                    shell.settings.lyrics_providers_disabled.push(p.id.clone());
                }
            } else {
                shell.settings.lyrics_providers_disabled.retain(|x| x != &p.id);
            }
            *dirty = true;
        }
    }

    let providers = shell.settings.provider_metas();
    let mut prov_group = card_group();
    for (idx, p) in providers.iter().enumerate() {
        let tog = id_at("prov-tog", idx);
        let steps = row().gap(2.0).no_shrink()
            .child(step_button(ui, id_at("prov-up", idx), "up", idx > 0))
            .child(step_button(ui, id_at("prov-dn", idx), "down", idx + 1 < providers.len()))
            .child(toggle_switch(ui, tog, p.enabled).id(tog).margin(0.0, 0.0, 0.0, 8.0));
        prov_group = prov_group.child(row().w_full().h(58.0).no_shrink().child(text(format!("{}. {}", idx + 1, p.display_name), bold(16.0, TEXT)).grow(1.0).min_w(0.0)).child(steps).child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE)));
    }

    // the phone's override lyrics sorting, off lets the source with the most features win and on lets this order decide
    let order_first = pref_bool(&shell.settings, &["nowPlaying", "lyricsOrderOverride"], false);
    let (r_order, f_order) = toggle_row(ui, id("adv-lyrics-order"), Some("list"), "Use my source order", order_first);
    if f_order {
        set_pref(&mut shell.settings, &["nowPlaying", "lyricsOrderOverride"], json!(!order_first));
        *dirty = true;
    }
    let show_toast = pref_bool(&shell.settings, &["advanced", "showStreamSourceToast"], false);
    let (r_toast, f_toast) = toggle_row(ui, id("adv-toast"), None, "Show where songs play from", show_toast);
    if f_toast {
        set_pref(&mut shell.settings, &["advanced", "showStreamSourceToast"], json!(!show_toast));
        *dirty = true;
    }
    if ui.clicked(id("adv-reset")) {
        *reset_defaults = true;
    }
    let updates = super::update::section(shell, ui, dirty);

    col()
        .w_full()
        .child(page_title("Advanced"))
        .child(section_title("Lyrics sources"))
        .child(card_group().child(r_order))
        .child_if(order_first, || prov_group.margin(10.0, 0.0, 0.0, 0.0))
        .child(section_title("Diagnostics"))
        .child(
            card_group()
                .child(r_toast)
                .child(row().margin(16.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("adv-reset"), "Put every setting back", true, false))),
        )
        .child(updates)
        .child(section_title("About"))
        .child(about_card(ui))
}

const MOCHY_URL: &str = "https://github.com/realidkroo/Mochy-Music";
const MOCHY_DESKTOP_URL: &str = "https://github.com/ryukeicii/Mochy-Desktop";

// hummoth is a changed copy of mochy, and the gpl and the people who made it both ask that this stays easy to find
fn about_card<'a>(ui: &mut Ui) -> El<'a> {
    let links = [("about-mochy", "Mochy Music", MOCHY_URL), ("about-mochy-desktop", "Mochy Desktop", MOCHY_DESKTOP_URL), ("about-source", "Hummoth's code", super::integrations::GITHUB_URL)];
    let mut list = col().w_full()
        .child(text("Hummoth is built on Mochy", bold(16.0, TEXT)).margin(10.0, 0.0, 4.0, 0.0))
        .child(text("It's a changed version of Mochy Desktop, which comes from Mochy Music by realidkroo. Both are free software under the GPL-3.0 license, and so is Hummoth. Thank you to everyone who made them.", font(15.0, TEXT_SECONDARY)))
        .child(div().h(10.0));
    for (key, label, url) in links {
        if ui.clicked(id(key)) {
            let _ = mochy_core::integrations::open_in_browser(url);
        }
        list = list.child(list_row(ui, id(key), Some("link"), label, None, None));
    }
    list
}

// experimental

fn render_experimental<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    if ui.clicked(id("exp-onboarding")) {
        shell.settings_ui.close(&shell.backend);
        shell.launch_onboarding();
    }

    let welcome = list_row(ui, id("exp-onboarding"), Some("hummoth"), "See the welcome again", Some(crate::i18n::tr_str("The first steps, from the start. Nothing is lost.").into()), None);
    col().w_full().child(page_title("Experimental")).child(welcome)
}
