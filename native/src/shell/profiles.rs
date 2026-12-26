// profiles, the who's listening screen when the app opens with more than one person or a passcode, the passcode pad, and the profiles page in settings

use super::settings::{action_pill, card_group, page_title, section_title};
use super::settings_prefs::{ensure_profile_card_meta, profile_avatar_path, profile_joined_label, set_pref};
use super::Shell;
use crate::backend::{ProfileEdit, ProfileNews};
use crate::gfx::{Color, Gpu, ImageId, Rect, Renderer, Scene, TextSystem};
use crate::theme::{bold, font, title, ACCENT, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, row, sub, text, text_raw, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover, icon_button, list_row, named, text_field, TextFieldOpts};
use mochy_core::profiles::{Check, Profile, Registry, PASSCODE_LENGTH};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

// what a right passcode leads to, into the app as this profile or a restart into another one
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Then {
    Enter,
    Switch,
}

// the passcode being typed while setting one up, first the new code and then the same again
#[derive(Clone, Debug, PartialEq, Eq)]
enum Setup {
    First,
    Again(String),
}

#[derive(Default)]
pub(crate) struct ProfilesUi {
    pub registry: Registry,
    // the who's listening screen covers the app until someone's picked
    pub gate: bool,
    // the profile whose passcode is being typed, and what happens once it's right
    asking: Option<(String, Then)>,
    pin: String,
    note: Option<String>,
    checking: bool,
    shake_at: f32,
    // the settings page's state, a new profile's name, the open one's new name, a passcode being set up, and a delete waiting for its second press
    new_name: String,
    rename: Option<String>,
    setup: Option<Setup>,
    setup_pin: String,
    delete_armed: Option<String>,
    // the picture picked here or synced from a phone
    avatar_path: Option<String>,
    pub(crate) avatar_tex: Option<ImageId>,
    avatar_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    picked_avatar: Option<String>,
}

impl ProfilesUi {
    // reads the list at start, and more than one person or a passcode on the open profile puts the gate up
    pub fn load(&mut self) {
        self.registry = mochy_core::profiles::load();
        let active_locked = self.active().is_some_and(Profile::locked);
        self.gate = self.registry.profiles.len() > 1 || active_locked;
    }

    pub fn active(&self) -> Option<&Profile> {
        self.registry.profiles.iter().find(|p| p.id == self.registry.active)
    }

    pub(crate) fn sync_resources(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        settings: &mochy_core::library::AppSettings,
    ) {
        if let Some(rx) = &self.avatar_rx {
            if let Ok(picked) = rx.try_recv() {
                self.avatar_rx = None;
                if let Some(path) = picked {
                    let path_str = path.to_string_lossy().to_string();
                    if let Some(old) = self.avatar_tex.take() {
                        renderer.remove_image(old);
                    }
                    self.avatar_tex = load_avatar_file(gpu, renderer, &path);
                    self.avatar_path = Some(path_str.clone());
                    self.picked_avatar = Some(path_str);
                }
            }
        }

        let desired_path = profile_avatar_path(settings);
        if desired_path != self.avatar_path && self.picked_avatar.is_none() {
            if let Some(old) = self.avatar_tex.take() {
                renderer.remove_image(old);
            }
            self.avatar_tex = desired_path.as_deref().and_then(|p| load_avatar_file(gpu, renderer, Path::new(p)));
            self.avatar_path = desired_path;
        }
    }
}

pub(crate) fn load_avatar_file(gpu: &Gpu, renderer: &mut Renderer, path: &Path) -> Option<ImageId> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let side = w.min(h);
    let cropped = image::imageops::crop_imm(&img, (w - side) / 2, (h - side) / 2, side, side).to_image();
    let resized = image::imageops::resize(&cropped, 256, 256, image::imageops::FilterType::CatmullRom);
    let mut rgba = resized.into_raw();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a < 255 {
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }
    Some(renderer.upload_image_premul(gpu, 256, 256, &rgba))
}

impl Shell {
    // the home greets with the active profile's name, the one the profile page shows and renaming changes, and with onboarding's name or the computer's when it has none
    pub(crate) fn refresh_greeting(&mut self) {
        let name = self.profiles.active().map(|p| p.name.trim().to_string()).filter(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| super::settings_prefs::profile_name(&self.settings));
        self.home.set_greeting_name(&name);
    }
}

impl Shell {
    pub(crate) fn accept_profiles(&mut self, news: ProfileNews) {
        let ui = &mut self.profiles;
        match news {
            ProfileNews::Changed(reg) => {
                ui.registry = reg;
                ui.setup = None;
                ui.setup_pin.clear();
                ui.new_name.clear();
                ui.delete_armed = None;
                self.refresh_greeting();
            }
            ProfileNews::Failed(message) => self.toast(message),
            ProfileNews::Checked { id, result } => {
                ui.checking = false;
                let Some((asked, then)) = ui.asking.clone().filter(|(a, _)| *a == id) else { return };
                match result {
                    Check::Right => {
                        ui.asking = None;
                        ui.pin.clear();
                        ui.note = None;
                        match then {
                            Then::Enter => ui.gate = false,
                            Then::Switch => self.restart_as(&asked),
                        }
                    }
                    Check::Wrong { tries_left } => {
                        ui.pin.clear();
                        ui.shake_at = self.clock_at;
                        ui.note = Some(match tries_left {
                            0 => "That's not it.".into(),
                            1 => "That's not it. One more try before a short wait.".into(),
                            n => format!("That's not it. {n} tries left."),
                        });
                    }
                    Check::Waiting { until_ms } => {
                        ui.pin.clear();
                        let secs = ((until_ms - chrono_now()) / 1000).max(1);
                        ui.note = Some(if secs >= 90 { format!("Too many tries. Wait {} minutes.", (secs + 59) / 60) } else { format!("Too many tries. Wait {secs} seconds.") });
                    }
                }
            }
        }
    }

    // picking the open profile just goes in, another one restarts the app as it, and a passcode is asked for first either way
    fn choose_profile(&mut self, id: String) {
        let Some(p) = self.profiles.registry.profiles.iter().find(|p| p.id == id).cloned() else { return };
        let then = if p.id == self.profiles.registry.active { Then::Enter } else { Then::Switch };
        if p.locked() {
            self.profiles.asking = Some((p.id, then));
            self.profiles.pin.clear();
            self.profiles.note = None;
            return;
        }
        match then {
            Then::Enter => self.profiles.gate = false,
            Then::Switch => self.restart_as(&p.id),
        }
    }

    // the next start opens this profile, so the app closes and opens itself again into it
    fn restart_as(&mut self, id: &str) {
        if let Err(message) = mochy_core::profiles::set_active(id) {
            self.toast(message);
            return;
        }
        match std::env::current_exe().map(|exe| std::process::Command::new(exe).arg("--wait-instance").spawn()) {
            Ok(Ok(_)) => self.window_request = Some(super::WindowRequest::Quit),
            _ => self.toast("Close and open Hummoth again to switch profiles.".into()),
        }
    }

    // a digit from the pad or the keyboard, and six of them check the passcode
    fn pin_digit(&mut self, d: char) {
        let ui = &mut self.profiles;
        if ui.checking || ui.pin.len() >= PASSCODE_LENGTH {
            return;
        }
        ui.pin.push(d);
        if ui.pin.len() == PASSCODE_LENGTH {
            if let Some((id, _)) = ui.asking.clone() {
                ui.checking = true;
                self.backend.profile(ProfileEdit::Check { id, code: ui.pin.clone() });
            }
        }
    }
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

// whoever's listening now, as a small round picture
pub(super) fn face<'a>(shell: &Shell, size: f32) -> El<'a> {
    if let Some(tex) = shell.profiles.avatar_tex {
        return image(tex).size(size, size).radius(size * 0.5).no_shrink();
    }
    match shell.profiles.active() {
        Some(p) => avatar(p, size),
        None => row().size(size, size).center().child(icon("profile", size * 0.7, TEXT)),
    }
}

// a round badge with the first letter, tinted the profile's colour
fn avatar<'a>(p: &Profile, size: f32) -> El<'a> {
    let tint = if p.tint == 0 { Color::hex(0x8e8e93) } else { Color::hex(p.tint) };
    let letter: String = p.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    row()
        .size(size, size)
        .radius(size * 0.5)
        .center()
        .no_shrink()
        .bg_vertical(tint, Color::rgba(tint.r * 0.55, tint.g * 0.55, tint.b * 0.55, 1.0))
        .child(text_raw(letter, title(size * 0.4, Color::WHITE)))
}

// the who's listening screen, over everything until someone's picked
pub(super) fn draw_gate(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32) {
    let open = ui.flag(id("profile-gate"), shell.profiles.gate, if shell.profiles.gate { 0.01 } else { 0.5 });
    if open < 0.001 {
        return;
    }
    let profiles: Vec<Profile> = shell.profiles.registry.profiles.clone();
    if shell.profiles.asking.is_none() {
        for (i, p) in profiles.iter().enumerate() {
            if ui.clicked(id_at("gate-profile", i)) {
                shell.choose_profile(p.id.clone());
            }
        }
    }
    let full = Rect::new(0.0, 0.0, w, h);
    let look = super::moth::colours(scene);
    scene.push_opacity(open);
    super::moth::room(scene, full, &look, (w * 0.5, h * 0.3), (w.max(620.0), h * 0.8));
    scene.pop_opacity();
    let content = match shell.profiles.asking.clone() {
        Some((asked, _)) => passcode_pad(shell, ui, &profiles, &asked),
        None => {
            let size = if shell.phone { 132.0 } else { 150.0 };
            let mut people = row().w_full().wrap().gap(30.0).justify_center();
            for (i, p) in profiles.iter().enumerate() {
                let me = id_at("gate-profile", i);
                let press = bounce(ui, me, 1.04, 0.95);
                let picture = if p.id == shell.profiles.registry.active { face(shell, size) } else { avatar(p, size) };
                let name = row().gap(7.0).child(text_raw(p.name.clone(), bold(18.0, TEXT).lines(1))).child_if(p.locked(), || icon("lock", 16.0, TEXT_SECONDARY));
                people = people.child(col().id(me).w(size + 14.0).gap(14.0).align_center().scale(press).child(picture.shadow(16.0, 36.0, Color::BLACK.with_alpha(0.4))).child(name));
            }
            col().w_full().max_w(640.0).px(24.0).gap(38.0).align_center()
                .child(text("Who's listening?", title(if shell.phone { 33.0 } else { 40.0 }, TEXT)))
                .child(people)
                .child(text("Everyone gets their own library, settings and connected devices.", font(15.5, TEXT_SECONDARY).align(crate::gfx::Align::Center)))
        }
    };
    let layer = col().id(id("gate-cover")).w_full().h_full().center().opacity(open).scale(1.0 + 0.04 * (1.0 - open)).child(content);
    ui.render(scene, text_system, layer, full);
}

// the passcode pad with the profile, six dots, a number pad and what the last try said
fn passcode_pad<'a>(shell: &mut Shell, ui: &mut Ui, profiles: &[Profile], asked: &str) -> El<'a> {
    // the keyboard types into the pad while it shows, digits, backspace and escape
    // a phone has the pad itself, and its own keyboard would only cover that
    if !shell.phone {
        ui.focus(id("pin-input"));
    }
    let typed = std::mem::take(&mut ui.input.typed);
    for c in typed.chars().filter(char::is_ascii_digit) {
        shell.pin_digit(c);
    }
    if (ui.input.backspace || ui.clicked(id("pin-del"))) && !shell.profiles.checking {
        shell.profiles.pin.pop();
    }
    for d in 0..10 {
        if ui.clicked(id_at("pin-key", d)) {
            shell.pin_digit(char::from(b'0' + d as u8));
        }
    }
    if ui.clicked(id("pin-cancel")) || ui.input.escape {
        shell.profiles.asking = None;
        shell.profiles.pin.clear();
        shell.profiles.note = None;
    }
    let Some(p) = profiles.iter().find(|p| p.id == asked) else { return col() };
    let filled = shell.profiles.pin.len();
    // a wrong code shakes the dots, settling on a spring over half a second
    let since = shell.clock_at - shell.profiles.shake_at;
    let shake = if since < 0.5 { (since * 40.0).sin() * 12.0 * (1.0 - since / 0.5) } else { 0.0 };
    if since < 0.5 {
        ui.keep_moving();
    }
    let mut dots = row().gap(14.0).offset(shake, 0.0);
    for i in 0..PASSCODE_LENGTH {
        let on = ui.anim(sub(id("pin-dot"), i as u64), if i < filled { 1.0 } else { 0.0 }, 0.18, Curve::Ios);
        dots = dots.child(div().size(13.0, 13.0).radius(6.5).stroke(1.5, TEXT.with_alpha(0.7)).child(div().size(13.0, 13.0).radius(6.5).bg(ACCENT).scale(on).opacity(on)));
    }
    let key = |ui: &mut Ui, me: Id, label: &'static str| {
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.04, 0.9);
        row().id(me).size(76.0, 76.0).radius(38.0).center().bg(LIFT.with_alpha(LIFT.a + 0.08 * lit)).scale(press).child(text(label, title(25.0, TEXT)))
    };
    const LABELS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let mut pad = col().gap(12.0);
    for line in [[1, 2, 3], [4, 5, 6], [7, 8, 9]] {
        let mut r = row().gap(22.0);
        for d in line {
            r = r.child(key(ui, id_at("pin-key", d), LABELS[d]));
        }
        pad = pad.child(r);
    }
    let del_lit = hover(ui, id("pin-del"));
    pad = pad.child(
        row()
            .gap(22.0)
            .child(div().size(76.0, 76.0))
            .child(key(ui, id_at("pin-key", 0), "0"))
            .child(row().id(id("pin-del")).size(76.0, 76.0).radius(38.0).center().bg(Color::WHITE.with_alpha(0.06 * del_lit)).child(icon("arrowLeft", 24.0, TEXT))),
    );
    let note = shell.profiles.note.clone().unwrap_or_else(|| if shell.profiles.checking { "Checking...".into() } else { "Type your six-digit passcode".into() });
    let cancel_lit = hover(ui, id("pin-cancel"));
    col()
        .gap(22.0)
        .align_center()
        .child(if p.id == shell.profiles.registry.active { face(shell, 92.0) } else { avatar(p, 92.0) })
        .child(col().align_center().gap(6.0).child(text_raw(p.name.clone(), title(25.0, TEXT))).child(text(crate::i18n::tr(note.into()), font(16.0, if shell.profiles.note.is_some() { Color::hex(0xff8a80) } else { TEXT_SECONDARY }))))
        .child(dots)
        .child(pad)
        .child(row().id(id("pin-cancel")).h(44.0).px(18.0).center().child(text("Back", bold(16.0, TEXT_SECONDARY.lerp(TEXT, cancel_lit)))))
}

fn apply_profile_name(shell: &mut Shell, me: Option<&Profile>, name: String, dirty: &mut bool) {
    if let Some(p) = me {
        shell.backend.profile(ProfileEdit::Rename { id: p.id.clone(), name: name.clone() });
    }
    shell.settings.profile_name = name.clone();
    set_pref(&mut shell.settings, &["profile", "name"], json!(name.clone()));
    shell.home.set_greeting_name(&name);
    shell.profiles.rename = None;
    *dirty = true;
}

// the profiles page in settings, the Mobile-style Profile ID Card, switching, names, passcodes and adding someone
pub(super) fn settings_page<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let mut settings_dirty = ensure_profile_card_meta(&mut shell.settings);
    if let Some(picked) = shell.profiles.picked_avatar.take() {
        set_pref(&mut shell.settings, &["profile", "avatarPath"], json!(picked));
        set_pref(&mut shell.settings, &["profile", "avatarSynced"], json!(false));
        settings_dirty = true;
    }
    if (ui.clicked(id("pf-card-avatar")) || ui.clicked(id("pf-picture-row"))) && shell.profiles.avatar_rx.is_none() {
        let (tx, rx) = mpsc::channel();
        let wake = shell.wake.clone();
        shell.profiles.avatar_rx = Some(rx);
        std::thread::spawn(move || {
            let picked = crate::system::pick_file_now("Choose profile picture", "Images", &["png", "jpg", "jpeg", "webp"]);
            let _ = tx.send(picked);
            wake();
        });
    }

    let first_phone = shell.link_state.as_ref().and_then(|s| s.devices.first()).map(|d| (d.id.clone(), d.name.clone()));
    if let Some((dev_id, dev_name)) = &first_phone {
        if ui.clicked(id("pf-sync-phone")) {
            shell.backend.link_sync(dev_id.clone());
            shell.toast(format!("Syncing from {dev_name}..."));
        }
    }

    let reg = shell.profiles.registry.clone();
    let active = reg.active.clone();
    let me_profile = reg.profiles.iter().find(|p| p.id == active).cloned();
    let joined = crate::i18n::profile_date(&profile_joined_label(&shell.settings));
    let picture = id("pf-card-avatar");
    let press = bounce(ui, picture, 1.03, 0.96);
    let top = row().w_full().gap(20.0).margin(8.0, 0.0, 6.0, 0.0)
        .child(div().id(picture).no_shrink().scale(press).child(face(shell, 112.0)))
        .child(col().grow(1.0).min_w(0.0)
            .child(text_raw(me_profile.as_ref().map(|p| p.name.clone()).unwrap_or_default(), title(25.0, TEXT).lines(2)))
            .child(text(crate::i18n::tr(format!("joined at {joined}").into()).into_owned(), font(15.0, TEXT_SECONDARY)).margin(4.0, 0.0, 0.0, 0.0)));
    let change = list_row(ui, id("pf-picture-row"), Some("look"), "Change the picture", None, None);
    let sync = first_phone.as_ref().map(|(_, name)| list_row(ui, id("pf-sync-phone"), Some("swap"), crate::i18n::tr(format!("Sync from {name}").into()).into_owned(), None, None));

    let mut list = card_group();
    for (i, p) in reg.profiles.iter().enumerate() {
        let here = p.id == active;
        let switch = id_at("pf-switch", i);
        let delete = id_at("pf-delete", i);
        if ui.clicked(switch) {
            shell.settings_ui.close(&shell.backend);
            shell.profiles.gate = true;
            shell.choose_profile(p.id.clone());
        }
        if ui.clicked(delete) {
            if shell.profiles.delete_armed.as_deref() == Some(p.id.as_str()) {
                shell.backend.profile(ProfileEdit::Delete(p.id.clone()));
            } else {
                shell.profiles.delete_armed = Some(p.id.clone());
            }
        }
        let status = match (here, p.locked()) {
            (true, true) => "This profile · Passcode on",
            (true, false) => "This profile",
            (false, true) => "Passcode on",
            (false, false) => "",
        };
        let armed = shell.profiles.delete_armed.as_deref() == Some(p.id.as_str());
        let mut r = row().w_full().min_h(72.0).gap(16.0).no_shrink()
            .child(if here { face(shell, 48.0) } else { avatar(p, 48.0) })
            .child(col().grow(1.0).min_w(0.0).child(text_raw(p.name.clone(), bold(16.0, TEXT).lines(1))).child_if(!status.is_empty(), || text(status, font(14.5, TEXT_SECONDARY))));
        if !here {
            r = r.child(action_pill(ui, switch, "Switch", false, false));
            if p.id != mochy_core::profiles::PRIMARY {
                r = r.child(if armed { action_pill(ui, delete, "Press again to delete", true, false) } else { icon_button(ui, delete, "trash", (20.0, 20.0), 44.0, 0.76) });
            }
        }
        list = list.child(r.child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE)));
    }

    // the open profile's name and passcode
    let mut mine = card_group();
    if let Some(p) = &me_profile {
        let name = shell.profiles.rename.get_or_insert_with(|| p.name.clone());
        let (field, _, submitted) = text_field(ui, id("pf-name"), name, TextFieldOpts { placeholder: "Name", max_len: 32, ..TextFieldOpts::default() });
        let save = id("pf-name-save");
        let changed = shell.profiles.rename.as_deref().is_some_and(|n| n.trim() != p.name && !n.trim().is_empty());
        if (ui.clicked(save) || submitted) && changed {
            let trimmed = shell.profiles.rename.clone().unwrap_or_default().trim().to_string();
            apply_profile_name(shell, Some(p), trimmed, &mut settings_dirty);
        }
        mine = mine.child(row().w_full().gap(10.0).align_end().child(named("Your name", field).w(0.0).grow(1.0)).child_if(changed, || action_pill(ui, save, "Save", false, true))).child(div().h(10.0)).child(change).child_opt(sync);

        let (set, clear) = (id("pf-pass-set"), id("pf-pass-clear"));
        if ui.clicked(set) {
            shell.profiles.setup = Some(Setup::First);
            shell.profiles.setup_pin.clear();
        }
        if ui.clicked(clear) {
            shell.backend.profile(ProfileEdit::Passcode { id: p.id.clone(), code: None });
        }
        match shell.profiles.setup.clone() {
            None => {
                let clear = p.locked().then(|| action_pill(ui, clear, "Remove", true, false));
                let about = crate::i18n::tr_str("Asked for whenever Hummoth opens as you.").into();
                mine = mine.child(list_row(ui, set, Some("lock"), if p.locked() { "Change passcode" } else { "Add a passcode" }, Some(about), clear));
            }
            Some(stage) => {
                let placeholder = if stage == Setup::First { "New six-digit passcode" } else { "Type it again" };
                let (field, _, _) = text_field(ui, id("pf-pass"), &mut shell.profiles.setup_pin, TextFieldOpts { placeholder: "", max_len: PASSCODE_LENGTH, digits_only: true, ..TextFieldOpts::default() });
                if shell.profiles.setup_pin.len() == PASSCODE_LENGTH {
                    let code = std::mem::take(&mut shell.profiles.setup_pin);
                    match stage {
                        Setup::First => shell.profiles.setup = Some(Setup::Again(code)),
                        Setup::Again(first) if first == code => {
                            shell.backend.profile(ProfileEdit::Passcode { id: p.id.clone(), code: Some(code) });
                            shell.toast("Passcode set. It's asked for whenever Hummoth opens as you.".into());
                        }
                        Setup::Again(_) => {
                            shell.profiles.setup = Some(Setup::First);
                            shell.toast("Those didn't match. Try once more.".into());
                        }
                    }
                }
                mine = mine.child(named(placeholder, field));
            }
        }
    }

    if settings_dirty {
        shell.backend.update_settings(shell.settings.clone());
    }

    // someone new
    let create = id("pf-create");
    let (field, _, submitted) = text_field(ui, id("pf-new"), &mut shell.profiles.new_name, TextFieldOpts { placeholder: "Their name", max_len: 32, ..TextFieldOpts::default() });
    let ready = !shell.profiles.new_name.trim().is_empty();
    if (ui.clicked(create) || submitted) && ready {
        shell.backend.profile(ProfileEdit::Create(shell.profiles.new_name.trim().to_string()));
    }
    let add = row().w_full().gap(10.0).align_end().child(named("Add someone", field).w(0.0).grow(1.0)).child(action_pill(ui, create, "Add", false, ready));

    col()
        .w_full()
        .child(page_title("Profiles"))
        .child(top)
        .child(mine)
        .child(section_title("Everyone here"))
        .child(list)
        .child(add)
        .child(text("Each profile has its own library, settings, logins and paired devices.", font(15.0, TEXT_SECONDARY)).margin(14.0, 0.0, 0.0, 0.0))
}
