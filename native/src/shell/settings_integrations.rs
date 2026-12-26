// the integrations page in settings, discord's status with a live preview of what friends see, plus last.fm and listenbrainz scrobbling

use super::integrations::{accounts, activity, scrobbling_on};
use super::settings::{action_pill, back_button, card_group, choice_row, page_title, section_title, slider_row, toggle_row};
use super::settings_prefs::{pref_bool, pref_f32, pref_str, set_pref};
use super::Shell;
use crate::backend::Backend;
use crate::gfx::{Color, Rect};
use crate::theme::{bold, font, TEXT_SECONDARY};
use crate::ui::{col, icon, id, id_at, image, paint, row, text, text_raw, El, Painter, Ui};
use crate::widgets::{go, hover, list_row, named, text_field, TextFieldOpts};
use mochy_core::integrations::discord::DiscordStatus;
use mochy_core::youtube::models::{AlbumRef, ArtistRef, SongItem};
use serde_json::json;

// discord's own dark popout colours, so the preview reads like the real thing
const DC_CARD: Color = Color::hex(0x111214);
const DC_TEXT: Color = Color::hex(0xdbdee1);
const DC_MUTED: Color = Color::hex(0xb5bac1);
const DC_BUTTON: Color = Color::hex(0x4e5058);

// the text being typed on these pages, copied from settings when a page opens and written back as it changes
#[derive(Default)]
pub(crate) struct IntegrationsUi {
    pub sub: Option<&'static str>,
    loaded: bool,
    details: String,
    state: String,
    large_text: String,
    client_id: String,
    lb_token: String,
    lfm_key: String,
    lfm_secret: String,
    pub lastfm_waiting: bool,
    pub lb_checking: bool,
}

impl IntegrationsUi {
    pub fn reset(&mut self) {
        self.sub = None;
        self.loaded = false;
    }
}

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    if !shell.settings_ui.integrations.loaded {
        load_fields(shell);
    }
    if ui.clicked(id("int-back")) {
        shell.settings_ui.integrations.sub = None;
    }
    for (me, sub) in [("int-open-discord", "discord"), ("int-open-lastfm", "lastfm"), ("int-open-lb", "listenbrainz"), ("int-open-mcp", "mcp")] {
        if ui.clicked(id(me)) {
            shell.settings_ui.integrations.sub = Some(sub);
        }
    }
    match shell.settings_ui.integrations.sub {
        Some("discord") => discord_page(shell, ui, dirty),
        Some("lastfm") => lastfm_page(shell, ui, dirty),
        Some("listenbrainz") => listenbrainz_page(shell, ui, dirty),
        Some("mcp") => mcp_page(shell, ui, dirty),
        _ => hub(shell, ui, dirty),
    }
}

fn load_fields(shell: &mut Shell) {
    let s = &shell.settings;
    let f = &mut shell.settings_ui.integrations;
    f.details = pref_str(s, &["integrations", "discord", "details"], "{name}").to_string();
    f.state = pref_str(s, &["integrations", "discord", "state"], "{artist}").to_string();
    f.large_text = pref_str(s, &["integrations", "discord", "largeText"], "{album}").to_string();
    f.client_id = pref_str(s, &["integrations", "discord", "clientId"], "").to_string();
    f.lb_token = pref_str(s, &["integrations", "listenbrainz", "token"], "").to_string();
    f.lfm_key = pref_str(s, &["integrations", "lastfm", "key"], "").to_string();
    f.lfm_secret = pref_str(s, &["integrations", "lastfm", "secret"], "").to_string();
    f.loaded = true;
}

fn hub<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let s = &shell.settings;
    let discord_on = pref_bool(s, &["integrations", "discord", "enabled"], true);
    let discord_line = match (discord_on, shell.backend.discord_status()) {
        (false, _) => "Off",
        (true, DiscordStatus::Connected) => "Showing on your profile",
        (true, _) if discord_client_missing(shell) => "Needs an application ID",
        (true, _) => "Waiting for the Discord app",
    }
    .to_string();
    let lfm_user = pref_str(s, &["integrations", "lastfm", "user"], "").to_string();
    let lb_user = pref_str(s, &["integrations", "listenbrainz", "user"], "").to_string();
    let signed = |user: &str| if user.is_empty() { "Not connected".to_string() } else { format!("Signed in as {user}") };
    let mcp_on = pref_bool(s, &["integrations", "mcp", "enabled"], false);
    let mcp_line = if !mcp_on {
        "Off".to_string()
    } else if !shell.mcp_status.failure.is_empty() {
        "Listener error".to_string()
    } else if shell.mcp_status.listening {
        let n = shell.mcp_status.clients;
        format!("Listening \u{b7} {n} connected {}", if n == 1 { "client" } else { "clients" })
    } else {
        "Starting...".to_string()
    };

    let scrobble = scrobbling_on(s);
    let at = pref_f32(s, &["integrations", "scrobbleAt"], 0.5).clamp(0.3, 1.0);
    let (r_scrob, f_scrob) = toggle_row(ui, id("int-scrobble"), Some("chart"), "Send what I play to them", scrobble);
    let (r_at, at_changed) = slider_row(ui, id("int-scrobble-at"), "Count a song after", format!("{}%", (at * 100.0).round() as i32), at, 0.3, 1.0, 0.05);
    if f_scrob {
        set_pref(&mut shell.settings, &["integrations", "scrobble"], json!(!scrobble));
        *dirty = true;
    }
    if let Some(v) = at_changed {
        set_pref(&mut shell.settings, &["integrations", "scrobbleAt"], json!(v));
        *dirty = true;
    }
    let mut note = None;
    if let Some(err) = shell.integrations.last_error.clone() {
        note = Some(text(crate::i18n::tr(format!("{err} didn't take the last scrobble. It'll keep trying with the next song.").into()), font(15.0, TEXT_SECONDARY)).margin(10.0, 0.0, 0.0, 0.0));
    }

    let app = |ui: &mut Ui, me: &str, glyph: &'static str, name: &'static str, line: String| list_row(ui, id(me), Some(glyph), name, Some(crate::i18n::tr(line.into()).into_owned().into()), None);
    col()
        .w_full()
        .child(page_title("Other apps"))
        // both talk to other apps on the same computer, which an iphone never lets an app do
        .child_if(!cfg!(target_os = "ios"), || app(ui, "int-open-discord", "headphones", "Discord", discord_line))
        .child(app(ui, "int-open-lastfm", "radio", "Last.fm", signed(&lfm_user)))
        .child(app(ui, "int-open-lb", "chart", "ListenBrainz", signed(&lb_user)))
        .child_if(!crate::system::MOBILE, || app(ui, "int-open-mcp", "sparkles", "AI helpers", mcp_line))
        .child(section_title("Your listening history"))
        .child(r_scrob)
        .child(r_at)
        .child_opt(note)
}

fn discord_client_missing(shell: &Shell) -> bool {
    option_env!("DISCORD_CLIENT_ID").is_none() && pref_str(&shell.settings, &["integrations", "discord", "clientId"], "").trim().is_empty()
}

fn discord_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let s = &shell.settings;
    let on = pref_bool(s, &["integrations", "discord", "enabled"], true);
    let hide = pref_bool(s, &["integrations", "discord", "clearOnPause"], false);
    let buttons = pref_bool(s, &["integrations", "discord", "buttons"], true);
    let listening = pref_str(s, &["integrations", "discord", "kind"], "listening") != "playing";
    let (r_on, f_on) = toggle_row(ui, id("dc-on"), Some("share"), "Show on my profile", on);
    let (r_hide, f_hide) = toggle_row(ui, id("dc-hide"), Some("pause"), "Hide while paused", hide);
    let (r_btn, f_btn) = toggle_row(ui, id("dc-buttons"), Some("link"), "Buttons", buttons);
    for (flip, key, was) in [(f_on, "enabled", on), (f_hide, "clearOnPause", hide), (f_btn, "buttons", buttons)] {
        if flip {
            set_pref(&mut shell.settings, &["integrations", "discord", key], json!(!was));
            *dirty = true;
        }
    }
    let (kinds, picked) = choice_row(ui, "dc-kind", "It says", None, &["Listening", "Playing"], Some(usize::from(!listening)));
    if let Some(i) = picked {
        set_pref(&mut shell.settings, &["integrations", "discord", "kind"], json!(["listening", "playing"][i]));
        *dirty = true;
    }

    let fields = [
        ("dc-details", "Top line", "details", 0usize),
        ("dc-state", "Second line", "state", 1),
        ("dc-large", "Cover hover text", "largeText", 2),
    ];
    let mut lines = card_group();
    for (me, label, key, slot) in fields {
        let value = match slot {
            0 => &mut shell.settings_ui.integrations.details,
            1 => &mut shell.settings_ui.integrations.state,
            _ => &mut shell.settings_ui.integrations.large_text,
        };
        let (field, changed, _) = text_field(ui, id(me), value, TextFieldOpts { placeholder: "Leave empty to hide this line", max_len: 120, ..TextFieldOpts::default() });
        if changed {
            let v = value.clone();
            set_pref(&mut shell.settings, &["integrations", "discord", key], json!(v));
            *dirty = true;
        }
        lines = lines.child(named(label, field));
    }
    lines = lines.child(text("You can write {name}, {artist}, {album} and {app}, and the song fills them in.", font(15.0, TEXT_SECONDARY)).margin(12.0, 0.0, 0.0, 0.0));

    let (id_field, id_changed, _) = text_field(
        ui,
        id("dc-client"),
        &mut shell.settings_ui.integrations.client_id,
        TextFieldOpts { placeholder: if option_env!("DISCORD_CLIENT_ID").is_some() { "Built in" } else { "Application ID" }, max_len: 24, digits_only: true, ..TextFieldOpts::default() },
    );
    if id_changed {
        let v = shell.settings_ui.integrations.client_id.clone();
        set_pref(&mut shell.settings, &["integrations", "discord", "clientId"], json!(v));
        *dirty = true;
    }

    let preview = discord_preview(shell, ui);
    col()
        .w_full()
        .child(back_button(ui, id("int-back")))
        .child(page_title("Discord"))
        .child(preview)
        .child(r_on)
        .child(r_hide)
        .child(r_btn)
        .child(kinds)
        .child(lines)
        .child(named("Application ID", id_field))
}

// what friends see in discord, the playing song or a stand-in, built from the same activity discord is sent
fn discord_preview<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let sample = SongItem {
        id: "dQw4w9WgXcQ".into(),
        title: crate::i18n::tr_str("Song name").into(),
        artists: vec![ArtistRef { name: crate::i18n::tr_str("Artist").into(), id: None }],
        album: Some(AlbumRef { id: String::new(), name: crate::i18n::tr_str("Album").into() }),
        duration: Some(214),
        thumbnail: String::new(),
        explicit: false,
        music_video_type: None,
        source: None,
    };
    let playing = shell.playing();
    let song = shell.current.clone().unwrap_or(sample);
    let (position, duration) = if shell.current.is_some() { (shell.player.position(), shell.player.duration()) } else { (72.0, 214.0) };
    let a = activity(&shell.settings, &song, position, duration, playing || shell.current.is_none());
    let scale = 2.0;
    let cover = a.large_image.as_deref().and_then(|url| shell.images.get(&shell.backend, url, 80.0, 80.0, scale));
    let heading = if a.kind == 2 { "LISTENING TO HUMMOTH" } else { "PLAYING HUMMOTH" };
    let art = match cover {
        Some(img) => image(img).size(80.0, 80.0).radius(10.0).clip(),
        None => row().size(80.0, 80.0).radius(10.0).center().bg(Color::hex(0x2b2d31)).child(icon("music", 26.0, DC_MUTED)),
    };
    let mut words = col().grow(1.0).min_w(0.0).gap(3.0).justify_center();
    if let Some(d) = a.details.clone() {
        words = words.child(text(d, bold(14.0, DC_TEXT).lines(1)));
    }
    if let Some(s) = a.state.clone() {
        words = words.child(text(s, font(13.0, DC_MUTED).lines(1)));
    }
    if let Some(t) = a.large_text.clone() {
        words = words.child(text(t, font(12.0, DC_MUTED).lines(1)));
    }
    let progress = if a.end_ms.is_some() && duration > 0.0 { (position / duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let bar = if a.end_ms.is_some() {
        Some(
            col()
                .w_full()
                .gap(4.0)
                .margin(10.0, 0.0, 0.0, 0.0)
                .child(paint(move |p: &mut Painter<'_>, r: Rect| {
                    p.scene.fill(Rect::new(r.x, r.y, r.w, 4.0), 2.0, DC_BUTTON);
                    p.scene.fill(Rect::new(r.x, r.y, r.w * progress, 4.0), 2.0, Color::WHITE);
                }).w_full().h(4.0))
                .child(row().justify_between().child(text(clock(position), font(11.0, DC_MUTED))).child(text(clock(duration), font(11.0, DC_MUTED)))),
        )
    } else if a.start_ms.is_some() {
        Some(text(crate::i18n::tr(format!("{} elapsed", clock(position)).into()), font(12.0, DC_MUTED)).margin(8.0, 0.0, 0.0, 0.0))
    } else {
        None
    };
    let mut card = col()
        .w_full()
        .max_w(420.0)
        .p(16.0)
        .radius(18.0)
        .bg(DC_CARD)
        .stroke(1.0, Color::WHITE.with_alpha(0.06))
        .child(text(heading, bold(11.5, DC_TEXT).tracking(0.04)).margin(0.0, 0.0, 10.0, 0.0))
        .child(row().w_full().gap(12.0).child(art).child(words))
        .child_opt(bar);
    for (i, (label, _)) in a.buttons.iter().enumerate() {
        let me = id_at("dc-preview-btn", i);
        let h = hover(ui, me);
        card = card.child(
            row().id(me).w_full().h(32.0).radius(6.0).center().margin(8.0, 0.0, 0.0, 0.0).bg(DC_BUTTON.lerp(Color::hex(0x6d6f78), h)).child(text(label.clone(), bold(13.0, Color::WHITE))),
        );
    }
    let caption = if shell.current.is_some() { "Live preview" } else { "Preview, with a stand-in song" };
    col().w_full().gap(8.0).child(card).child(text(caption, font(14.0, TEXT_SECONDARY)).margin(0.0, 0.0, 6.0, 0.0))
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn lastfm_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let user = pref_str(&shell.settings, &["integrations", "lastfm", "user"], "").to_string();
    if ui.clicked(id("lfm-connect")) && !shell.settings_ui.integrations.lastfm_waiting {
        let acc = accounts(&shell.settings);
        shell.settings_ui.integrations.lastfm_waiting = true;
        shell.backend.lastfm_connect(acc.lastfm_key, acc.lastfm_secret);
    }
    if ui.clicked(id("lfm-disconnect")) {
        set_pref(&mut shell.settings, &["integrations", "lastfm", "session"], json!(""));
        set_pref(&mut shell.settings, &["integrations", "lastfm", "user"], json!(""));
        *dirty = true;
    }
    let account = if user.is_empty() {
        let label = if shell.settings_ui.integrations.lastfm_waiting { "Waiting for you in the browser..." } else { "Connect Last.fm" };
        row().margin(8.0, 0.0, 0.0, 0.0).child(go(ui, id("lfm-connect"), label, true))
    } else {
        let out = action_pill(ui, id("lfm-disconnect"), "Disconnect", true, false);
        list_row(ui, id("lfm-account"), Some("check"), crate::i18n::tr(format!("Signed in as {user}").into()).into_owned(), None, Some(out))
    };
    let mut keys = card_group();
    let built_in = mochy_core::integrations::scrobble::LASTFM_KEY.is_some();
    for (me, slot, key, hint) in [("lfm-key", 0, "key", "API key"), ("lfm-secret", 1, "secret", "Shared secret")] {
        let value = if slot == 0 { &mut shell.settings_ui.integrations.lfm_key } else { &mut shell.settings_ui.integrations.lfm_secret };
        let placeholder = if built_in { "Built in" } else { hint };
        let (field, changed, _) = text_field(ui, id(me), value, TextFieldOpts { placeholder, max_len: 64, ..TextFieldOpts::default() });
        if changed {
            let v = value.clone();
            set_pref(&mut shell.settings, &["integrations", "lastfm", key], json!(v));
            *dirty = true;
        }
        keys = keys.child(named(hint, field));
    }
    col()
        .w_full()
        .child(back_button(ui, id("int-back")))
        .child(page_title("Last.fm"))
        .child(account)
        .child(section_title("Your own API key"))
        .child(keys)
}

fn listenbrainz_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let user = pref_str(&shell.settings, &["integrations", "listenbrainz", "user"], "").to_string();
    if ui.clicked(id("lb-connect")) && !shell.settings_ui.integrations.lb_checking {
        let token = shell.settings_ui.integrations.lb_token.trim().to_string();
        if token.is_empty() {
            shell.toast("Paste your ListenBrainz token first.".into());
        } else {
            shell.settings_ui.integrations.lb_checking = true;
            shell.backend.listenbrainz_check(token);
        }
    }
    if ui.clicked(id("lb-disconnect")) {
        set_pref(&mut shell.settings, &["integrations", "listenbrainz", "token"], json!(""));
        set_pref(&mut shell.settings, &["integrations", "listenbrainz", "user"], json!(""));
        shell.settings_ui.integrations.lb_token.clear();
        *dirty = true;
    }
    let body = if user.is_empty() {
        let (field, _, submitted) = text_field(ui, id("lb-token"), &mut shell.settings_ui.integrations.lb_token, TextFieldOpts { placeholder: "Paste it here", max_len: 64, ..TextFieldOpts::default() });
        if submitted && !shell.settings_ui.integrations.lb_checking && !shell.settings_ui.integrations.lb_token.trim().is_empty() {
            shell.settings_ui.integrations.lb_checking = true;
            shell.backend.listenbrainz_check(shell.settings_ui.integrations.lb_token.trim().to_string());
        }
        let label = if shell.settings_ui.integrations.lb_checking { "Checking..." } else { "Connect" };
        card_group().child(named("User token", field)).child(row().margin(20.0, 0.0, 0.0, 0.0).child(go(ui, id("lb-connect"), label, true)))
    } else {
        let out = action_pill(ui, id("lb-disconnect"), "Disconnect", true, false);
        list_row(ui, id("lb-account"), Some("check"), crate::i18n::tr(format!("Signed in as {user}").into()).into_owned(), None, Some(out))
    };
    col().w_full().child(back_button(ui, id("int-back"))).child(page_title("ListenBrainz")).child(body)
}

fn mcp_page<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let on = pref_bool(&shell.settings, &["integrations", "mcp", "enabled"], false);
    let (r_on, flipped) = toggle_row(ui, id("mcp-on"), Some("link"), "Allow AI control", on);
    if flipped {
        set_pref(&mut shell.settings, &["integrations", "mcp", "enabled"], json!(!on));
        *dirty = true;
    }
    if ui.clicked(id("mcp-retry")) {
        shell.backend.mcp_restart();
    }
    if ui.clicked(id("mcp-advanced")) {
        shell.mcp_advanced = !shell.mcp_advanced;
    }

    let exe = std::env::current_exe().ok();
    if ui.clicked(id("mcp-prompt")) {
        if let Some(ref p) = exe {
            if crate::system::copy_text(mochy_core::mcp::mcp_setup_prompt(p)) {
                shell.toast("Setup prompt copied.".into());
            }
        }
    }
    if ui.clicked(id("mcp-json")) {
        if let Some(ref p) = exe {
            if crate::system::copy_text(mochy_core::mcp::mcp_config_json(p)) {
                shell.toast("JSON config copied.".into());
            }
        }
    }

    let quiet = |words: String| text_raw(words, font(15.5, TEXT_SECONDARY).line_height(1.4)).margin(8.0, 0.0, 0.0, 0.0);
    let mut page = col()
        .w_full()
        .child(back_button(ui, id("int-back")))
        .child(page_title("AI helpers"))
        .child(text("Lets an AI app on this computer, like Claude or Cursor, search for music, change the queue and press play.", font(16.0, TEXT_SECONDARY)).margin(0.0, 0.0, 8.0, 0.0))
        .child(r_on);
    if !on {
        return page;
    }

    let st = &shell.mcp_status;
    let status = if !st.failure.is_empty() {
        format!("Could not listen for MCP clients: {}", st.failure)
    } else if st.listening {
        format!("Listening \u{b7} {} connected {}", st.clients, if st.clients == 1 { "client" } else { "clients" })
    } else {
        "Starting local MCP listener...".to_string()
    };
    page = page.child(quiet(crate::i18n::tr(status.into()).into_owned()).margin(16.0, 0.0, 0.0, 0.0));
    if !st.failure.is_empty() {
        page = page.child(row().margin(12.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("mcp-retry"), "Retry", false, false)));
    }
    if !st.last_tool.is_empty() {
        let suffix = if st.last_failed { crate::i18n::tr_str(" (failed)") } else { "" };
        page = page.child(quiet(crate::i18n::tr(format!("Last agent action \u{b7} {}{} \u{b7} {}", st.last_tool, suffix, st.last_at_hms).into()).into_owned()));
    }
    page = page
        .child(quiet(crate::i18n::tr_str("Nothing leaves this computer. Paste the setup text into your AI app and keep Hummoth open while it's connected.").into()))
        .child(row().wrap().gap(8.0).margin(18.0, 0.0, 0.0, 0.0)
            .child(action_pill(ui, id("mcp-prompt"), "Copy the setup text", false, true))
            .child(action_pill(ui, id("mcp-advanced"), if shell.mcp_advanced { "Hide advanced" } else { "Advanced" }, false, false)));
    if shell.mcp_advanced {
        let config = exe.as_deref().map(mochy_core::mcp::mcp_config_json).unwrap_or_else(|| crate::i18n::tr_str("Could not find Hummoth's executable path.").into());
        page = page.child(quiet(config)).child(row().margin(14.0, 0.0, 0.0, 0.0).child(action_pill(ui, id("mcp-json"), "Copy JSON config", false, false)));
    }
    page
}

// what the sign-ins answered, saved into settings
pub(super) fn accept(shell: &mut Shell, news: crate::backend::IntegrationNews) {
    use crate::backend::IntegrationNews;
    match news {
        IntegrationNews::LastfmSignedIn { user, session } => {
            shell.settings_ui.integrations.lastfm_waiting = false;
            set_pref(&mut shell.settings, &["integrations", "lastfm", "session"], json!(session));
            set_pref(&mut shell.settings, &["integrations", "lastfm", "user"], json!(user.clone()));
            shell.backend.update_settings(shell.settings.clone());
            shell.toast(format!("Last.fm connected as {user}."));
        }
        IntegrationNews::LastfmFailed(message) => {
            shell.settings_ui.integrations.lastfm_waiting = false;
            shell.toast(message);
        }
        IntegrationNews::ListenbrainzChecked(result) => {
            shell.settings_ui.integrations.lb_checking = false;
            match result {
                Ok(user) => {
                    let token = shell.settings_ui.integrations.lb_token.trim().to_string();
                    set_pref(&mut shell.settings, &["integrations", "listenbrainz", "token"], json!(token));
                    set_pref(&mut shell.settings, &["integrations", "listenbrainz", "user"], json!(user.clone()));
                    shell.backend.update_settings(shell.settings.clone());
                    shell.toast(format!("ListenBrainz connected as {user}."));
                }
                Err(message) => shell.toast(message),
            }
        }
        IntegrationNews::ScrobbleFailed(site) => shell.integrations.last_error = Some(site),
    }
}

#[allow(dead_code)]
fn _uses(_: &Backend) {}
