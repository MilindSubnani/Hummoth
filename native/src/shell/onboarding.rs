// the first run, a few steps with nothing to get wrong: hello, a name and a face, where the music lives, an android phone to bring it from, and off you go

use super::profiles::load_avatar_file;
use super::settings::action_pill;
use super::settings_prefs::{animations_enabled, ensure_profile_card_meta, profile_avatar_path, profile_name, set_pref};
use super::{faces, moth, Shell};
use crate::gfx::{Align, Color, Gpu, ImageId, Rect, Renderer, Scene, TextSystem};
use crate::theme::{bold, font, title, ACCENT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, row, text, text_raw, Curve, El, Ui};
use crate::widgets::{bounce, go, heading, hover, list_row, named, text_field, toggle_switch, TextFieldOpts};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    Splash,
    Profile,
    Importer,
    // music that comes over from mochy on an android phone
    Phone,
    Welcome,
}

const STEPS: [Step; 5] = [Step::Splash, Step::Profile, Step::Importer, Step::Phone, Step::Welcome];

impl Step {
    pub(crate) fn from_str(s: &str) -> Option<Self> {
        match s {
            "splash" | "0" => Some(Self::Splash),
            "first" | "phone" | "1" => Some(Self::Phone),
            "importer" | "import" | "2" => Some(Self::Importer),
            "profile" | "3" => Some(Self::Profile),
            "welcome" | "swipe" | "4" => Some(Self::Welcome),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PhoneModal {
    Closed,
    Connect,
    Syncing,
    AllSet,
}

impl PhoneModal {
    pub(crate) fn from_str(s: &str) -> Option<Self> {
        match s {
            "connect" => Some(Self::Connect),
            "syncing" => Some(Self::Syncing),
            "allset" | "done" => Some(Self::AllSet),
            _ => None,
        }
    }
}

pub(crate) struct OnboardingUi {
    pub open: bool,
    pub step: Step,
    pub phone_modal: PhoneModal,
    // stays where it is for a picture
    pub pinned: bool,
    step_at: Option<f32>,
    modal_at: Option<f32>,
    // the faces to pick from, there while they're being picked
    faces: Vec<ImageId>,
    // profile creator state + async avatar file picker
    pub username: String,
    username_seeded: bool,
    avatar_path: Option<String>,
    avatar_tex: Option<ImageId>,
    stale_avatar_tex: Option<ImageId>,
    avatar_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    // phone sync tracking
    sync_started_at: Option<f32>,
    sync_finished: bool,
    syncing_id: Option<String>,
    known_devices: usize,
    // inline manual/nearby pairing inside the Connect modal
    manual_open: bool,
    manual_addr: String,
    manual_code: String,
    peer_code: String,
    pub pair_note: Option<(String, bool)>,
    completing: bool,
    exit_progress: f32,
    // whether we already checked first-run auto-launch after settings + library landed
    pub auto_checked: bool,
}

impl Default for OnboardingUi {
    fn default() -> Self {
        Self {
            open: false,
            step: Step::Splash,
            phone_modal: PhoneModal::Closed,
            pinned: false,
            step_at: None,
            modal_at: None,
            faces: Vec::new(),
            username: String::new(),
            username_seeded: false,
            avatar_path: None,
            avatar_tex: None,
            stale_avatar_tex: None,
            avatar_rx: None,
            sync_started_at: None,
            sync_finished: false,
            syncing_id: None,
            known_devices: 0,
            manual_open: false,
            manual_addr: String::new(),
            manual_code: String::new(),
            peer_code: String::new(),
            pair_note: None,
            completing: false,
            exit_progress: 0.0,
            // only the running app greets a first start, snapshots never do
            auto_checked: true,
        }
    }
}

impl OnboardingUi {
    pub(crate) fn launch(&mut self, settings: &mochy_core::library::AppSettings) {
        self.open = true;
        self.step = Step::Splash;
        self.phone_modal = PhoneModal::Closed;
        self.pinned = false;
        self.step_at = None;
        self.modal_at = None;
        self.completing = false;
        self.exit_progress = 0.0;
        self.sync_started_at = None;
        self.sync_finished = false;
        self.username = profile_name(settings);
        self.username_seeded = true;
        self.avatar_path = profile_avatar_path(settings);
    }

    pub(crate) fn launch_at(&mut self, step: Step, modal: PhoneModal, settings: &mochy_core::library::AppSettings) {
        self.launch(settings);
        self.step = step;
        self.phone_modal = modal;
        self.pinned = true;
    }

    pub(crate) fn go(&mut self, step: Step, now: f32) {
        self.step = step;
        self.step_at = Some(now);
    }

    pub(crate) fn open_modal(&mut self, modal: PhoneModal, now: f32) {
        self.phone_modal = modal;
        self.modal_at = Some(now);
        if modal == PhoneModal::Syncing {
            self.sync_started_at = Some(now);
            self.sync_finished = false;
        }
    }

    // the faces and the picked picture are only kept while this is open
    pub(crate) fn sync_resources(&mut self, gpu: &Gpu, renderer: &mut Renderer) {
        if !self.open {
            for face in self.faces.drain(..) {
                renderer.remove_image(face);
            }
            if let Some(av) = self.avatar_tex.take() {
                renderer.remove_image(av);
            }
            if let Some(av) = self.stale_avatar_tex.take() {
                renderer.remove_image(av);
            }
            return;
        }
        if let Some(stale) = self.stale_avatar_tex.take() {
            renderer.remove_image(stale);
        }
        if self.faces.is_empty() && self.step == Step::Profile {
            self.faces = (0..faces::COUNT).filter_map(faces::draw).map(|p| renderer.upload_image_premul(gpu, faces::SIDE, faces::SIDE, p.data())).collect();
        }
        // poll async avatar picker result
        if let Some(rx) = &self.avatar_rx {
            if let Ok(picked) = rx.try_recv() {
                self.avatar_rx = None;
                if let Some(path) = picked {
                    let s = path.to_string_lossy().to_string();
                    if let Some(old) = self.avatar_tex.take() {
                        renderer.remove_image(old);
                    }
                    self.avatar_tex = load_avatar_file(gpu, renderer, &path);
                    self.avatar_path = Some(s);
                }
            }
        }
        if self.avatar_tex.is_none() {
            if let Some(path) = self.avatar_path.as_deref() {
                self.avatar_tex = load_avatar_file(gpu, renderer, Path::new(path));
            }
        }
    }

    pub(crate) fn sync_profile_from_settings(&mut self, settings: &mochy_core::library::AppSettings) {
        let name = profile_name(settings);
        if !name.is_empty() && (self.username.trim().is_empty() || self.phone_modal == PhoneModal::Syncing || !self.username_seeded) {
            self.username = name;
            self.username_seeded = true;
        }
        let next_avatar = profile_avatar_path(settings);
        if next_avatar.is_some() && next_avatar != self.avatar_path {
            self.avatar_path = next_avatar;
            if let Some(old) = self.avatar_tex.take() {
                self.stale_avatar_tex = Some(old);
            }
        }
    }

    // the link runs the first sync itself once a phone pairs, and onboarding waits for that one
    pub(crate) fn on_paired(&mut self, dev_id: String, backend: &crate::backend::Backend) {
        if self.open && self.phone_modal == PhoneModal::Connect {
            self.syncing_id = Some(dev_id);
            self.phone_modal = PhoneModal::Syncing;
            self.modal_at = None;
            self.sync_started_at = None;
            self.sync_finished = false;
            self.pair_note = None;
            // the code has done its job, so the computer stops waiting on the wi-fi for another one
            backend.link_close_pairing();
        }
    }

    pub(crate) fn start_syncing_existing(&mut self, dev_id: String, backend: &crate::backend::Backend) {
        if self.open && self.phone_modal == PhoneModal::Connect {
            self.syncing_id = Some(dev_id.clone());
            self.phone_modal = PhoneModal::Syncing;
            self.modal_at = None;
            self.sync_started_at = None;
            self.sync_finished = false;
            self.pair_note = None;
            backend.link_sync(dev_id);
        }
    }

    pub(crate) fn on_synced(&mut self, dev_id: &str) {
        if self.open && self.phone_modal == PhoneModal::Syncing && self.syncing_id.as_deref().map_or(true, |id| id == dev_id) {
            self.sync_finished = true;
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.open
    }

    pub(crate) fn covers_app(&self) -> bool {
        self.open && !self.completing
    }
}

pub(super) fn draw(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, time: f32) {
    if !shell.onboarding.open {
        return;
    }
    if !shell.onboarding.username_seeded {
        shell.onboarding.username = profile_name(&shell.settings);
        shell.onboarding.username_seeded = true;
    }

    let anim = animations_enabled(&shell.settings);
    let step_at = *shell.onboarding.step_at.get_or_insert(time);
    let step_age = if shell.onboarding.pinned { 4.0 } else { (time - step_at).max(0.0) };

    // keep frames ticking smoothly while onboarding animations or timers are active
    if anim || shell.onboarding.phone_modal != PhoneModal::Closed {
        ui.keep_moving();
    }

    // advance phone syncing modal once sync completes and the bar has had a beat to fill
    if shell.onboarding.phone_modal == PhoneModal::Syncing && !shell.onboarding.pinned {
        let start = *shell.onboarding.sync_started_at.get_or_insert(time);
        let elapsed = (time - start).max(0.0);
        if (shell.onboarding.sync_finished && elapsed >= 1.1) || elapsed >= 4.5 {
            shell.onboarding.open_modal(PhoneModal::AllSet, time);
        }
    }
    if shell.onboarding.phone_modal == PhoneModal::AllSet && !shell.onboarding.pinned {
        let start = *shell.onboarding.modal_at.get_or_insert(time);
        if (time - start) >= 1.8 {
            turn_to(shell, Step::Welcome, time);
        }
    }

    // detect when a phone initiates pairing from its own side while the Connect modal is showing
    if shell.onboarding.phone_modal == PhoneModal::Connect {
        let count = shell.link_state.as_ref().map(|s| s.devices.len()).unwrap_or(0);
        if count > shell.onboarding.known_devices {
            shell.onboarding.known_devices = count;
            if let Some(dev) = shell.link_state.as_ref().and_then(|s| s.devices.last()) {
                let dev_id = dev.id.clone();
                shell.onboarding.on_paired(dev_id, &shell.backend);
            }
        }
    }

    // smooth exit dissolution into the main app when Welcome swipe completes
    if shell.onboarding.completing {
        let dt = ui.dt().min(0.05);
        shell.onboarding.exit_progress = if anim { (shell.onboarding.exit_progress + dt * 2.8).min(1.0) } else { 1.0 };
        if shell.onboarding.exit_progress >= 0.999 {
            finish_onboarding(shell);
            return;
        }
    }

    let exit_e = Curve::Ios.at(shell.onboarding.exit_progress);
    let overlay_alpha = 1.0 - exit_e;
    let full = Rect::new(0.0, 0.0, w, h);

    scene.push_opacity(overlay_alpha);
    if exit_e > 0.001 {
        scene.push_transform(1.0 + 0.03 * exit_e, (w * 0.5, h * 0.5), (0.0, 0.0));
    }
    let look = moth::colours(scene);
    moth::room(scene, full, &look, (w * 0.5, h * 0.3), (w.max(620.0), h * 0.8));

    let safe = shell.insets;
    let at = if shell.phone { Rect::from_edges(28.0, safe.top + 18.0, w - 28.0, h - safe.bottom.max(14.0) - 6.0) } else { Rect::new((w - 520.0) * 0.5, 46.0, 520.0, h - 76.0) };
    page(shell, ui, scene, text_system, at, step_age, time, anim);

    if exit_e > 0.001 {
        scene.pop_transform();
    }
    scene.pop_opacity();
}

// goes to another step, with the pairing window open only while the phone's step shows
fn turn_to(shell: &mut Shell, step: Step, now: f32) {
    let was = shell.onboarding.step;
    if step == Step::Phone {
        shell.onboarding.known_devices = shell.link_state.as_ref().map_or(0, |s| s.devices.len());
        shell.backend.link_open_pairing();
        shell.onboarding.open_modal(PhoneModal::Connect, now);
    } else {
        if was == Step::Phone {
            shell.backend.link_close_pairing();
        }
        shell.onboarding.phone_modal = PhoneModal::Closed;
    }
    shell.onboarding.go(step, now);
}

fn finish_onboarding(shell: &mut Shell) {
    let name = shell.onboarding.username.trim().to_string();
    set_pref(&mut shell.settings, &["onboarding", "completed"], json!(true));
    ensure_profile_card_meta(&mut shell.settings);
    if !name.is_empty() {
        shell.settings.profile_name = name.clone();
        set_pref(&mut shell.settings, &["profile", "name"], json!(name.clone()));
        shell.home.set_greeting_name(&name);
        // the profile itself carries the name too, so the greeting and the profile page agree after a restart
        if let Some(active) = shell.profiles.active().map(|p| p.id.clone()) {
            shell.backend.profile(crate::backend::ProfileEdit::Rename { id: active, name: name.clone() });
        }
    }
    if let Some(av) = shell.onboarding.avatar_path.clone() {
        set_pref(&mut shell.settings, &["profile", "avatarPath"], json!(av));
    }
    shell.backend.update_settings(shell.settings.clone());
    shell.onboarding.open = false;
    shell.onboarding.completing = false;
    shell.onboarding.exit_progress = 0.0;
}

// one step: dots for how far along it is, what it's about, and the way on and back at the foot
#[allow(clippy::too_many_arguments)]
fn page(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, at: Rect, age: f32, time: f32, anim: bool) {
    let step = shell.onboarding.step;
    let place = STEPS.iter().position(|s| *s == step).unwrap_or(0);
    let on = STEPS.get(place + 1).copied();
    if !shell.onboarding.completing {
        if ui.clicked(id("ob-on")) {
            ui.blur();
            match on {
                Some(next) => turn_to(shell, next, time),
                None => shell.onboarding.completing = true,
            }
            return;
        }
        if ui.clicked(id("ob-back")) {
            ui.blur();
            if step == Step::Phone {
                turn_to(shell, Step::Welcome, time);
            } else {
                step_back(shell, time);
            }
            return;
        }
    }
    let come = if anim { Curve::Ios.at((age / 0.6).clamp(0.0, 1.0)) } else { 1.0 };

    // the moth takes the upper half on the first page and the last
    if matches!(step, Step::Splash | Step::Welcome) {
        let across = (at.w * 0.36).min(at.h * 0.24);
        moth::step(shell, ui, at.w, false);
        scene.push_opacity(come);
        moth::draw(shell, ui, scene, moth::Perch { center: (at.x + at.w * 0.5, at.y + at.h * 0.3 + 26.0 * (1.0 - come)), across, wings: 1.0, reach: at.w * 0.52, loose: 0.0 });
        let glyph = across * 0.5;
        let mark = row().w_full().h_full().center().child(icon("hummoth", glyph, ACCENT));
        ui.render(scene, text_system, mark, Rect::new(at.x + (at.w - glyph) * 0.5, at.y + at.h * 0.3 - glyph * 0.5, glyph, glyph));
        scene.pop_opacity();
    }

    let mut beads = row().w_full().h(20.0).gap(8.0).justify_center().no_shrink();
    for i in 0..STEPS.len() {
        beads = beads.child(div().size(22.0, 2.0).bg(if i <= place { ACCENT } else { LINE }));
    }
    let body = match step {
        Step::Splash => talk("Hello.\nI'm Hummoth.".into(), "All your music in one place, lit by the song that's playing."),
        Step::Profile => profile(shell, ui),
        Step::Importer => sources(shell, ui),
        Step::Phone => phone(shell, ui, time),
        Step::Welcome => {
            let name = shell.onboarding.username.trim();
            let words = if name.is_empty() { crate::i18n::tr_str("All yours.").to_string() } else { crate::i18n::tr(format!("All yours, {name}.").into()).into_owned() };
            talk(words, "Press play, and watch the room change colour.")
        }
    };
    let (go_on, go_back) = match step {
        Step::Splash => ("Let's begin", "Skip all this"),
        Step::Phone => ("Continue", "I don't have one"),
        Step::Welcome => ("Start listening", "Back"),
        _ => ("Continue", "Back"),
    };
    let quiet = id("ob-back");
    let lit = hover(ui, quiet);
    let foot = col().w_full().no_shrink().pad(22.0, 0.0, 0.0, 0.0)
        .child(go(ui, id("ob-on"), go_on, true).w_full())
        .child(row().id(quiet).w_full().h(48.0).center().child(text(go_back, bold(16.0, TEXT_SECONDARY.lerp(TEXT, lit)))));
    let inner = col().scroll_y(id_at("ob-page", place)).no_scrollbar().w_full().grow(1.0).min_h(0.0).pad(14.0, 0.0, 0.0, 0.0).opacity(come).offset(0.0, 18.0 * (1.0 - come)).child(body);
    ui.render(scene, text_system, col().w_full().h_full().child(beads).child(inner).child(foot), at);
}

// the quiet button, the phone's back swipe and escape all come here, and before the first step there's only the app
pub(super) fn step_back(shell: &mut Shell, now: f32) {
    let place = STEPS.iter().position(|s| *s == shell.onboarding.step).unwrap_or(0);
    match place.checked_sub(1) {
        Some(before) => turn_to(shell, STEPS[before], now),
        None => shell.onboarding.completing = true,
    }
}

fn big<'a>(words: String) -> El<'a> {
    text_raw(words, title(34.0, TEXT))
}

fn soft<'a>(words: &'static str) -> El<'a> {
    text(words, font(16.5, TEXT_SECONDARY)).margin(10.0, 0.0, 0.0, 0.0)
}

// words resting at the foot of the page, under the moth
fn talk<'a>(head: String, words: &'static str) -> El<'a> {
    col().w_full().grow(1.0).child(div().grow(1.0)).child(big(crate::i18n::tr(head.into()).into_owned())).child(soft(words))
}

fn say(words: &'static str) -> String {
    crate::i18n::tr_str(words).to_string()
}

// a name and a face
fn profile<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let (name, ..) = text_field(ui, id("ob-prof-name"), &mut shell.onboarding.username, TextFieldOpts { placeholder: "Name", max_len: 32, ..TextFieldOpts::default() });
    if ui.clicked(id("ob-prof-avatar")) && shell.onboarding.avatar_rx.is_none() {
        let (tx, rx) = mpsc::channel();
        let wake = shell.wake.clone();
        shell.onboarding.avatar_rx = Some(rx);
        std::thread::spawn(move || {
            let picked = crate::system::pick_file_now("Choose profile picture", "Images", &["png", "jpg", "jpeg", "webp"]);
            let _ = tx.send(picked);
            wake();
        });
    }
    let mut faces = col().w_full().gap(16.0).margin(14.0, 0.0, 0.0, 0.0);
    let pictures = shell.onboarding.faces.clone();
    for (r, line) in pictures.chunks(4).enumerate() {
        let mut four = row().w_full().justify_between();
        for (k, tex) in line.iter().enumerate() {
            let i = r * 4 + k;
            let me = id_at("ob-face", i);
            if ui.clicked(me) {
                if let Some(path) = faces::save(i) {
                    shell.onboarding.avatar_path = Some(path.to_string_lossy().into_owned());
                    shell.onboarding.stale_avatar_tex = shell.onboarding.avatar_tex.take();
                }
            }
            let mine = shell.onboarding.avatar_path.as_deref().is_some_and(|p| p.ends_with(&format!("face-{i}.png")));
            let shown = ui.flag(crate::ui::sub(me, 3), mine, 0.25);
            let press = bounce(ui, me, 1.05, 0.93);
            four = four.child(row().id(me).size(76.0, 76.0).radius(38.0).center().no_shrink().scale(press).stroke(2.0, ACCENT.with_alpha(shown)).child(image(*tex).size(68.0, 68.0).radius(34.0).opacity(0.72 + 0.28 * shown)));
        }
        faces = faces.child(four);
    }
    let own = shell.onboarding.avatar_tex.filter(|_| !shell.onboarding.avatar_path.as_deref().unwrap_or("face-").contains("face-"));
    let photo = id("ob-prof-avatar");
    let lit = hover(ui, photo);
    let mine = row().id(photo).h(56.0).gap(12.0).self_start().no_shrink()
        .child_opt(own.map(|tex| image(tex).size(44.0, 44.0).radius(22.0)))
        .child(text("Use my own photo", bold(16.0, ACCENT.lerp(TEXT, 0.3 * lit))));
    col().w_full()
        .child(big(say("What should I call you?")))
        .child(named("Your name", name))
        .child(heading("Pick a face").margin(28.0, 0.0, 0.0, 0.0))
        .child(faces)
        .child(mine.margin(10.0, 0.0, 0.0, 0.0))
}

// where the music already is
fn sources<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let note = |words: &'static str| Some(crate::i18n::tr_str(words).into());
    if ui.clicked(id("ob-imp-youtube")) {
        shell.toast("YouTube Music is already built into Hummoth.".into());
    }
    if ui.clicked(id("ob-imp-spotify")) || ui.clicked(id("ob-imp-apple")) {
        super::import_sheet::open(shell);
    }
    if ui.clicked(id("ob-imp-local")) {
        // a phone has no folders to give, only songs
        if crate::system::MOBILE {
            shell.backend.pick_local_files();
        } else {
            shell.backend.pick_music_folder();
        }
    }
    if ui.clicked(id("ob-imp-backup")) {
        shell.backend.import_user_data();
    }
    col().w_full()
        .child(big(say("Where does your music live?")))
        .child(soft("Bring it with you. You can do this later too."))
        .child(div().h(14.0))
        .child(list_row(ui, id("ob-imp-youtube"), Some("play"), "YouTube Music", note("Already built in"), Some(icon("check", 20.0, ACCENT))))
        .child(list_row(ui, id("ob-imp-spotify"), Some("link"), "Spotify", note("Paste a playlist link"), None))
        .child(list_row(ui, id("ob-imp-apple"), Some("link"), "Apple Music", note("Paste a playlist link"), None))
        .child(list_row(ui, id("ob-imp-local"), Some("folder"), "Files on this device", None, None))
        .child(list_row(ui, id("ob-imp-backup"), Some("cloud"), "A Hummoth backup", None, None))
}

// everything mochy has on an android phone, over the wi-fi
fn phone<'a>(shell: &mut Shell, ui: &mut Ui, time: f32) -> El<'a> {
    match shell.onboarding.phone_modal {
        PhoneModal::Syncing => {
            let start = shell.onboarding.sync_started_at.unwrap_or(time);
            let part = if shell.onboarding.pinned { 0.72 } else if shell.onboarding.sync_finished { 1.0 } else { (0.18 + 0.72 * Curve::Ios.at(((time - start) / 2.2).clamp(0.0, 1.0))).min(0.92) };
            return col().w_full()
                .child(big(say("Bringing it all over")))
                .child(soft("Keep both close to your Wi-Fi."))
                .child(div().w_full().h(2.0).bg(LINE).margin(34.0, 0.0, 0.0, 0.0).child(div().h_full().w_pct(part).bg(ACCENT)));
        }
        PhoneModal::AllSet => return col().w_full().child(big(say("Everything's here"))).child(soft("Your library and playlists came over.")),
        _ => {}
    }
    let share = id("ob-sync-local");
    if ui.clicked(share) {
        shell.settings.share_local_files = !shell.settings.share_local_files;
        shell.backend.update_settings(shell.settings.clone());
    }
    let state = shell.link_state.clone();
    let pairing = state.as_ref().and_then(|s| s.pairing.clone());
    let known = state.as_ref().and_then(|s| s.devices.first().cloned());
    let found = state.as_ref().and_then(|s| s.nearby.first().cloned());

    let code: Vec<char> = match &pairing {
        Some(p) => p.code.chars().collect(),
        None if shell.onboarding.pinned => "242145".chars().collect(),
        None => vec![' '; 6],
    };
    let mut digits = row().w_full().gap(9.0).justify_center().margin(20.0, 0.0, 12.0, 0.0);
    for digit in code {
        digits = digits.child(row().w(0.0).grow(1.0).max_w(60.0).h(70.0).center().child(text_raw(digit.to_string(), title(33.0, TEXT))).child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(ACCENT)));
    }
    let place = pairing.as_ref().and_then(|p| p.address.as_ref().map(|ip| format!("{} · {ip}:{}", p.name, p.port)))
        .or_else(|| mochy_core::link::local_address().map(|ip| format!("{ip}:{}", mochy_core::link::PAIR_PORT)));
    let mut page = col().w_full()
        .child(big(say("Mochy on an Android phone?")))
        .child(soft("On the phone, open Settings, Device integration, Add device, and type this code there."))
        .child(digits)
        .child_opt(place.map(|p| text_raw(p, font(14.5, TEXT_SECONDARY).align(Align::Center)).w_full()))
        .child(div().h(12.0));

    if let Some(dev) = known {
        if ui.clicked(id("ob-sync-existing")) {
            shell.onboarding.start_syncing_existing(dev.id.clone(), &shell.backend);
        }
        let sync = action_pill(ui, id("ob-sync-existing"), "Sync now", false, true);
        page = page.child(list_row(ui, id("ob-known"), Some("phone"), dev.name.clone(), Some(say("Already connected").into()), Some(sync)));
    }
    let digits_only = |placeholder| TextFieldOpts { placeholder, max_len: 6, digits_only: true, ..TextFieldOpts::default() };
    if let Some(peer) = found {
        let (entry, _, entered) = text_field(ui, id("ob-peer-code"), &mut shell.onboarding.peer_code, digits_only("Code"));
        let pair = id("ob-peer-pair");
        let typed = shell.onboarding.peer_code.trim().to_string();
        if (entered || ui.clicked(pair)) && typed.len() == 6 {
            shell.onboarding.pair_note = Some((format!("Pairing with {}...", peer.name), false));
            shell.backend.link_pair(Some(peer.id.clone()), None, typed);
        }
        let entry = row().gap(10.0).no_shrink().child(div().w(84.0).child(entry)).child(action_pill(ui, pair, "Pair", false, true));
        page = page.child(list_row(ui, id("ob-found"), Some("phone"), peer.name.clone(), Some(say("Found on your Wi-Fi").into()), Some(entry)));
    }
    let switch = toggle_switch(ui, share, shell.settings.share_local_files);
    page = page.child(list_row(ui, share, Some("music"), "Bring downloaded songs too", None, Some(switch)));

    if ui.clicked(id("ob-manual-toggle")) {
        shell.onboarding.manual_open = !shell.onboarding.manual_open;
        if shell.onboarding.manual_open && shell.onboarding.manual_addr.trim().is_empty() {
            if let Some(gateway) = state.as_ref().and_then(|s| s.gateway.as_ref()) {
                shell.onboarding.manual_addr = format!("{gateway}:{}", mochy_core::link::PAIR_PORT);
            }
        }
    }
    page = page.child(list_row(ui, id("ob-manual-toggle"), Some("link"), if shell.onboarding.manual_open { "Hide the address" } else { "Type its address instead" }, None, None));
    if shell.onboarding.manual_open {
        let (address, _, a) = text_field(ui, id("ob-manual-addr"), &mut shell.onboarding.manual_addr, TextFieldOpts { placeholder: "192.168.1.42:47802", max_len: 64, ..TextFieldOpts::default() });
        let (code, _, b) = text_field(ui, id("ob-manual-code"), &mut shell.onboarding.manual_code, digits_only("Code"));
        if a || b || ui.clicked(id("ob-manual-go")) {
            let (to, code) = (shell.onboarding.manual_addr.trim().to_string(), shell.onboarding.manual_code.trim().to_string());
            if to.is_empty() || code.len() != 6 {
                shell.onboarding.pair_note = Some(("Enter both phone IP and 6-digit code.".into(), true));
            } else {
                shell.onboarding.pair_note = Some((format!("Connecting to {to}..."), false));
                shell.backend.link_pair(None, Some(to), code);
            }
        }
        page = page.child(row().w_full().gap(10.0).child(div().w(0.0).grow(1.0).child(address)).child(div().w(84.0).no_shrink().child(code)).child(action_pill(ui, id("ob-manual-go"), "Link", false, true)));
    }
    page.child_opt(shell.onboarding.pair_note.clone().map(|(words, bad)| text(crate::i18n::tr(words.into()), font(15.0, if bad { Color::hex(0xff8a80) } else { TEXT_SECONDARY })).margin(12.0, 0.0, 0.0, 0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_and_modal_parsing_round_trips() {
        assert_eq!(Step::from_str("splash"), Some(Step::Splash));
        assert_eq!(Step::from_str("first"), Some(Step::Phone));
        assert_eq!(Step::from_str("importer"), Some(Step::Importer));
        assert_eq!(Step::from_str("profile"), Some(Step::Profile));
        assert_eq!(Step::from_str("welcome"), Some(Step::Welcome));
        assert_eq!(PhoneModal::from_str("connect"), Some(PhoneModal::Connect));
        assert_eq!(PhoneModal::from_str("syncing"), Some(PhoneModal::Syncing));
        assert_eq!(PhoneModal::from_str("allset"), Some(PhoneModal::AllSet));
    }
}
