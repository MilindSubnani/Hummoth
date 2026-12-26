// the devices page in settings: what's connected, connecting another by code or by finding it nearby, and what each one may do

use super::settings::{action_pill, back_button, page_title, toggle_row};
use super::settings_prefs::animations_enabled;
use super::Shell;
use crate::gfx::{Color, Rect};
use crate::theme::{font, title, ACCENT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, paint, row, text, text_raw, El, Ui};
use crate::widgets::{list_row, named, text_field, TextFieldOpts};
use mochy_core::link::DeviceView;
use serde_json::json;
use std::collections::HashMap;

const RED: Color = Color::hex(0xff8a80);

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum DevicesSub {
    Main,
    Add,
    Detail(String),
}

pub(crate) struct DevicesUi {
    pub sub: DevicesSub,
    pub device_name_draft: String,
    pub device_name_synced: bool,
    pub peer_codes: HashMap<String, String>,
    pub show_address_form: bool,
    pub manual_addr: String,
    pub manual_code: String,
    pub pair_note: Option<(String, bool)>,
    pub confirm_unlink: Option<String>,
}

impl Default for DevicesUi {
    fn default() -> Self {
        Self {
            sub: DevicesSub::Main,
            device_name_draft: String::new(),
            device_name_synced: false,
            peer_codes: HashMap::new(),
            show_address_form: false,
            manual_addr: String::new(),
            manual_code: String::new(),
            pair_note: None,
            confirm_unlink: None,
        }
    }
}

impl DevicesUi {
    pub(crate) fn is_pairing(&self) -> bool {
        matches!(self.sub, DevicesSub::Add)
    }

    pub(crate) fn is_deeper(&self) -> bool {
        !matches!(self.sub, DevicesSub::Main)
    }

    pub(crate) fn reset_sub(&mut self) {
        self.sub = DevicesSub::Main;
        self.pair_note = None;
        self.confirm_unlink = None;
        self.show_address_form = false;
    }

    pub(crate) fn on_paired(&mut self, name: String) {
        self.sub = DevicesSub::Main;
        self.pair_note = Some((format!("Paired with {name}."), false));
        self.manual_code.clear();
        self.peer_codes.clear();
    }
}

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if !shell.settings_ui.devices.device_name_synced {
        shell.settings_ui.devices.device_name_draft = shell.settings.device_name.clone();
        shell.settings_ui.devices.device_name_synced = true;
    }

    if ui.clicked(id("dev-back")) {
        if shell.settings_ui.devices.is_pairing() {
            shell.backend.link_close_pairing();
        }
        shell.settings_ui.devices.reset_sub();
    }

    match shell.settings_ui.devices.sub.clone() {
        DevicesSub::Main => render_main(shell, ui, dirty),
        DevicesSub::Add => render_add(shell, ui),
        DevicesSub::Detail(dev_id) => render_detail(shell, ui, &dev_id),
    }
}

fn render_main<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if ui.clicked(id("dev-open-add")) {
        shell.settings_ui.devices.sub = DevicesSub::Add;
        shell.settings_ui.devices.pair_note = None;
        shell.backend.link_open_pairing();
    }

    let state = shell.link_state.clone();
    let remote_id = state.as_ref().and_then(|s| s.remote.as_ref().map(|r| r.id.clone()));
    let devices = state.as_ref().map(|s| s.devices.clone()).unwrap_or_default();
    let computer_name = state.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| crate::i18n::tr_str("This computer").into());

    // handle per-device button clicks
    for (idx, dev) in devices.iter().enumerate() {
        if ui.clicked(id_at("dev-ctrl", idx)) {
            if remote_id.as_deref() == Some(dev.id.as_str()) {
                shell.backend.link_remote_stop();
            } else {
                shell.backend.link_remote_start(dev.id.clone());
            }
        }
        if ui.clicked(id_at("dev-detail", idx)) {
            shell.settings_ui.devices.sub = DevicesSub::Detail(dev.id.clone());
            shell.settings_ui.devices.confirm_unlink = None;
        }
    }

    let mut list_section = col().w_full();
    if devices.is_empty() {
        let words = if shell.phone { "Your PC and this phone can share music, playlists and the player over your Wi-Fi." } else { "Your phone and this PC can share music, playlists and the player over your Wi-Fi." };
        list_section = list_section.child(text(words, font(16.0, TEXT_SECONDARY)).margin(0.0, 0.0, 10.0, 0.0));
    }
    for (idx, dev) in devices.iter().enumerate() {
        let steering = remote_id.as_deref() == Some(dev.id.as_str());
        let status = match (dev.live, dev.file_count) {
            (true, n) if n > 0 => format!("Live · {n} files"),
            (true, _) => "Live on Wi-Fi".to_string(),
            _ => "Offline".to_string(),
        };
        let can = steering || (dev.live && dev.remote_control);
        let control = action_pill(ui, id_at("dev-ctrl", idx), if steering { "Controlling" } else { "Control" }, false, steering).opacity(if can { 1.0 } else { 0.4 });
        list_section = list_section.child(list_row(ui, id_at("dev-detail", idx), Some(device_glyph(&dev.kind)), dev.name.clone(), Some(crate::i18n::tr(status.into()).into_owned().into()), Some(control)));
    }
    // once a phone has handed over its backup cloud, a line says the two keep in step through it while apart
    if let Some(cloud) = state.as_ref().and_then(|s| s.cloud.clone()) {
        list_section = list_section.child(text(cloud, font(15.0, TEXT_SECONDARY)).margin(10.0, 0.0, 0.0, 0.0));
    }

    let add_btn = list_row(ui, id("dev-open-add"), Some("plus"), "Connect another device", None, None);
    let speakers = list_row(ui, id("dev-speakers"), Some("speaker"), "Speakers and TVs", None, None);
    if ui.clicked(id("dev-speakers")) {
        if shell.current.is_some() {
            super::sheet::open_output(shell, id("dev-speakers"));
        } else {
            shell.toast("Play a song first, then pick where it plays.".into());
        }
    }

    // the device's name and whether it shares local files
    let (name_field, _, name_submitted) = text_field(
        ui,
        id("dev-name-input"),
        &mut shell.settings_ui.devices.device_name_draft,
        TextFieldOpts {
            placeholder: &computer_name,
            max_len: 40,
            ..TextFieldOpts::default()
        },
    );
    let name_changed = shell.settings_ui.devices.device_name_draft.trim() != shell.settings.device_name.trim();
    if (name_submitted || ui.clicked(id("dev-name-save"))) && name_changed {
        shell.settings.device_name = shell.settings_ui.devices.device_name_draft.trim().to_string();
        *dirty = true;
        shell.toast("Updated device name.".into());
    }
    let name_row = row().w_full().gap(10.0).align_end()
        .child(named("This device is called", name_field).w(0.0).grow(1.0))
        .child_if(name_changed, || action_pill(ui, id("dev-name-save"), "Save", false, true));

    let (share_row, flip_share) = toggle_row(ui, id("dev-share-local"), Some("music"), "Share local files", shell.settings.share_local_files);
    if flip_share {
        shell.settings.share_local_files = !shell.settings.share_local_files;
        *dirty = true;
    }

    let note_el = shell.settings_ui.devices.pair_note.as_ref().map(|(msg, err)| {
        text(crate::i18n::tr(msg.clone().into()), font(15.0, if *err { RED } else { TEXT_SECONDARY })).margin(8.0, 0.0, 0.0, 8.0)
    });

    col()
        .w_full()
        .child(page_title("Devices"))
        .child(list_section)
        .child(add_btn)
        .child(speakers)
        .child_opt(note_el)
        .child(name_row)
        .child(div().h(14.0))
        .child(share_row)
}

fn device_glyph(kind: &str) -> &'static str {
    match kind {
        "desktop" => "computer",
        "tv" => "tv",
        _ => "phone",
    }
}

// rings going out over the wi-fi while it looks for other devices
fn ripples<'a>(ui: &mut Ui, moving: bool) -> El<'a> {
    let time = if moving { ui.time() } else { 0.0 };
    if moving {
        ui.keep_moving();
    }
    paint(move |p, r| {
        let figure = super::moth::colours(p.scene).figure;
        let c = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        p.scene.push_clip(r, 0.0);
        for k in 0..5 {
            let q = (time * 0.22 + k as f32 / 5.0).fract();
            let ring = 18.0 + q * (r.w * 0.42).min(230.0);
            p.scene.stroke(Rect::new(c.0 - ring, c.1 - ring, ring * 2.0, ring * 2.0), ring, 1.4, figure.with_alpha(0.6 * (1.0 - q)));
        }
        p.scene.pop_clip();
        p.scene.fill(Rect::new(c.0 - 9.0, c.1 - 9.0, 18.0, 18.0), 9.0, figure);
    })
    .w_full()
    .h(150.0)
    .margin(8.0, 0.0, 0.0, 0.0)
}

fn render_add<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let state = shell.link_state.clone();
    let pairing = state.as_ref().and_then(|s| s.pairing.clone());
    let nearby = state.as_ref().map(|s| s.nearby.clone()).unwrap_or_default();
    let anim = animations_enabled(&shell.settings);

    // the code to type on the other device, a number to a line
    let code_block = match &pairing {
        Some(p) => {
            let mut code = row().w_full().gap(9.0).justify_center().margin(18.0, 0.0, 14.0, 0.0);
            for digit in p.code.chars() {
                code = code.child(row().w(0.0).grow(1.0).max_w(60.0).h(74.0).center().child(text_raw(digit.to_string(), title(33.0, TEXT))).child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(ACCENT)));
            }
            let place = p.address.as_ref().map_or_else(|| format!("{} · port {}", p.name, p.port), |ip| format!("{} · {ip}:{}", p.name, p.port));
            col().w_full().child(code).child(text_raw(place, font(14.5, TEXT_SECONDARY).align(crate::gfx::Align::Center)).w_full())
        }
        None => col().w_full().child(text("Opening pairing window...", font(15.5, TEXT_SECONDARY))),
    };
    let looking = col().w_full().child(ripples(ui, anim)).child(text("Looking for devices on your Wi-Fi", font(15.5, TEXT_SECONDARY).align(crate::gfx::Align::Center)).w_full().margin(0.0, 0.0, 16.0, 0.0));

    // discovered nearby peers in pairing mode
    let mut peers_col = col().w_full();
    for (idx, peer) in nearby.iter().enumerate() {
        let code_entry = shell.settings_ui.devices.peer_codes.entry(peer.id.clone()).or_default();
        let (code_el, _, sub) = text_field(
            ui,
            id_at("dev-peer-code", idx),
            code_entry,
            TextFieldOpts {
                placeholder: "6-digit code",
                max_len: 6,
                digits_only: true,
                ..TextFieldOpts::default()
            },
        );
        let pair_btn_id = id_at("dev-peer-pair", idx);
        let code_now = code_entry.clone();
        if (sub || ui.clicked(pair_btn_id)) && code_now.len() == 6 {
            shell.settings_ui.devices.pair_note = Some((format!("Pairing with {}...", peer.name), false));
            shell.backend.link_pair(Some(peer.id.clone()), None, code_now);
        }
        let entry = row().gap(10.0).no_shrink().child(div().w(112.0).no_shrink().child(code_el)).child(action_pill(ui, pair_btn_id, "Pair", false, true));
        peers_col = peers_col.child(list_row(ui, id_at("dev-peer", idx), Some("phone"), peer.name.clone(), Some(crate::i18n::tr_str("Found on your Wi-Fi").into()), Some(entry)));
    }

    // manual link-by-address toggle and form (pre-filled with Wi-Fi / hotspot gateway if found)
    if ui.clicked(id("dev-toggle-addr")) {
        shell.settings_ui.devices.show_address_form = !shell.settings_ui.devices.show_address_form;
        if shell.settings_ui.devices.show_address_form && shell.settings_ui.devices.manual_addr.trim().is_empty() {
            if let Some(gw) = state.as_ref().and_then(|s| s.gateway.as_ref()) {
                shell.settings_ui.devices.manual_addr = format!("{gw}:{}", mochy_core::link::PAIR_PORT);
            }
        }
    }
    let addr_toggle = list_row(ui, id("dev-toggle-addr"), Some("link"), if shell.settings_ui.devices.show_address_form { "Hide the address" } else { "Type its address instead" }, None, None);

    let addr_form = if shell.settings_ui.devices.show_address_form {
        let (addr_el, _, sub1) = text_field(
            ui,
            id("dev-manual-addr"),
            &mut shell.settings_ui.devices.manual_addr,
            TextFieldOpts {
                placeholder: "192.168.1.42:47802",
                max_len: 64,
                ..TextFieldOpts::default()
            },
        );
        let (code_el, _, sub2) = text_field(
            ui,
            id("dev-manual-code"),
            &mut shell.settings_ui.devices.manual_code,
            TextFieldOpts {
                placeholder: "Code",
                max_len: 6,
                digits_only: true,
                ..TextFieldOpts::default()
            },
        );
        if sub1 || sub2 || ui.clicked(id("dev-manual-go")) {
            let addr = shell.settings_ui.devices.manual_addr.trim().to_string();
            let code = shell.settings_ui.devices.manual_code.trim().to_string();
            if addr.is_empty() || code.len() != 6 {
                shell.settings_ui.devices.pair_note = Some(("Enter both the device's address and 6-digit code.".into(), true));
            } else {
                shell.settings_ui.devices.pair_note = Some((format!("Connecting to {addr}..."), false));
                shell.backend.link_pair(None, Some(addr), code);
            }
        }
        Some(
            row()
                .w_full()
                .gap(8.0)
                .margin(6.0, 0.0, 0.0, 0.0)
                .child(div().grow(1.0).min_w(0.0).child(addr_el))
                .child(div().w(108.0).no_shrink().child(code_el))
                .child(action_pill(ui, id("dev-manual-go"), "Link", false, true)),
        )
    } else {
        None
    };

    let note_el = shell.settings_ui.devices.pair_note.as_ref().map(|(msg, err)| {
        text(crate::i18n::tr(msg.clone().into()), font(15.0, if *err { RED } else { TEXT_SECONDARY })).margin(10.0, 0.0, 0.0, 4.0)
    });

    col()
        .w_full()
        .child(back_button(ui, id("dev-back")))
        .child(page_title("Connect a device"))
        .child(text("Open Hummoth on the other one, on the same Wi-Fi, and type this code there.", font(16.0, TEXT_SECONDARY)))
        .child(code_block)
        .child(looking)
        .child(peers_col)
        .child(addr_toggle)
        .child_opt(addr_form)
        .child_opt(note_el)
}

fn render_detail<'a>(shell: &mut Shell, ui: &mut Ui, dev_id: &str) -> El<'a> {
    let state = shell.link_state.clone();
    let Some(dev): Option<DeviceView> = state.as_ref().and_then(|s| s.devices.iter().find(|d| d.id == dev_id).cloned()) else {
        shell.settings_ui.devices.reset_sub();
        return col().child(text("Device not found.", font(15.5, TEXT_SECONDARY)));
    };
    let steering = state.as_ref().and_then(|s| s.remote.as_ref()).is_some_and(|r| r.id == dev.id);

    if ui.clicked(id("devd-ctrl")) {
        if steering {
            shell.backend.link_remote_stop();
        } else {
            shell.backend.link_remote_start(dev.id.clone());
        }
    }
    if dev.live && dev.remote_control && dev.kind != "tv" && ui.clicked(id("devd-take-over")) {
        shell.backend.link_take_over(dev.id.clone());
    }
    if ui.clicked(id("devd-sync")) {
        shell.backend.link_sync(dev.id.clone());
        shell.toast(format!("Syncing library with {}...", dev.name));
    }
    if ui.clicked(id("devd-sync-profile")) {
        shell.backend.link_sync_profile(dev.id.clone());
        shell.toast(format!("Syncing profile from {}...", dev.name));
    }
    if ui.clicked(id("devd-unlink-ask")) {
        shell.settings_ui.devices.confirm_unlink = Some(dev.id.clone());
    }
    if ui.clicked(id("devd-unlink-cancel")) {
        shell.settings_ui.devices.confirm_unlink = None;
    }
    if ui.clicked(id("devd-unlink-yes")) {
        shell.backend.link_unlink(dev.id.clone());
        shell.settings_ui.devices.reset_sub();
        shell.toast(format!("Unlinked {}.", dev.name));
    }

    let (r_rc, f_rc) = toggle_row(ui, id("devd-rc"), Some("play"), "Remote control", dev.remote_control);
    let (r_ac, f_ac) = toggle_row(ui, id("devd-ac"), Some("sparkles"), "Auto-control when nearby", dev.auto_control);
    let (r_ml, f_ml) = toggle_row(ui, id("devd-ml"), Some("library"), "Mirror library & playlists", dev.mirror_library);
    let (r_sl, f_sl) = toggle_row(ui, id("devd-sl"), Some("music"), "Stream local audio files", dev.stream_local);

    if f_rc {
        shell.backend.link_update_device(dev.id.clone(), json!({ "remoteControl": !dev.remote_control }));
    }
    if f_ac {
        shell.backend.link_update_device(dev.id.clone(), json!({ "autoControl": !dev.auto_control }));
    }
    if f_ml {
        shell.backend.link_update_device(dev.id.clone(), json!({ "mirrorLibrary": !dev.mirror_library }));
    }
    if f_sl {
        shell.backend.link_update_device(dev.id.clone(), json!({ "streamLocal": !dev.stream_local }));
    }

    let status_line = match (&dev.live, &dev.host) {
        (true, Some(h)) => format!("Live · {h}"),
        (true, None) => "Live on Wi-Fi".into(),
        (false, _) => "Offline".into(),
    };
    let sync_line = dev.sync.as_ref().and_then(|s| s.message.clone().or_else(|| Some(format!("Sync: {}", s.phase))));

    let unlink = if shell.settings_ui.devices.confirm_unlink.as_deref() == Some(dev.id.as_str()) {
        let answers = row().gap(8.0).no_shrink().child(action_pill(ui, id("devd-unlink-cancel"), "Cancel", false, false)).child(action_pill(ui, id("devd-unlink-yes"), "Disconnect", true, false));
        list_row(ui, id("devd-unlink-row"), Some("trash"), "Sure?", None, Some(answers))
    } else {
        list_row(ui, id("devd-unlink-ask"), Some("trash"), "Disconnect this device", None, None)
    };
    let status = crate::i18n::tr(status_line.into()).into_owned();

    col()
        .w_full()
        .child(back_button(ui, id("dev-back")))
        .child(text_raw(dev.name.clone(), title(32.0, TEXT).lines(2)))
        .child(text_raw(sync_line.map_or(status.clone(), |s| format!("{status}. {s}")), font(16.0, TEXT_SECONDARY)).margin(6.0, 0.0, 18.0, 0.0))
        .child(
            row()
                .w_full()
                .wrap()
                .gap(8.0)
                .margin(0.0, 0.0, 14.0, 0.0)
                .child(action_pill(ui, id("devd-ctrl"), if steering { "Stop controlling" } else { "Control it" }, false, !steering))
                .child_if(dev.live && dev.remote_control && dev.kind != "tv", || action_pill(ui, id("devd-take-over"), "Bring the music here", false, false))
                .child(action_pill(ui, id("devd-sync"), "Sync library", false, false))
                .child(action_pill(ui, id("devd-sync-profile"), "Sync profile", false, false)),
        )
        .child(r_rc)
        .child(r_ac)
        .child(r_ml)
        .child(r_sl)
        .child(unlink)
}
