// the app's frame, the corner nav, sidebar rail, the page, the floating pill and the right pane, or on an iphone the page under a mini player and tabs

mod asks;
mod alert;
pub(crate) mod along;
mod strings;
mod backups;
pub(crate) mod bits;
mod cover_fade;
mod devices;
mod integrations;
mod import_sheet;
mod lyrics;
mod lyrics_anim;
pub(crate) mod marks;
mod lyrics_menu;
mod mcp;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod mpris_bridge;
mod onboarding;
mod own;
mod phone;
mod now;
mod play_on;
mod playback;
mod profiles;
mod player;
pub(crate) mod moth;
mod player_styles;
mod queue;
mod ready;
mod remote;
pub(crate) mod hangul;
pub(crate) mod romanize;
mod settings;
#[cfg(any(windows, target_os = "ios"))]
mod smtc_bridge;
mod settings_integrations;
mod settings_modules;
mod module_theme;
mod module_pages;
mod module_motion;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod mini;
mod module_editor;
mod settings_prefs;
mod playlist_form;
mod sheet;
mod sleep_timer;
mod song_details;
mod share;
mod sound;
mod stats;
mod steer;
mod rail;
mod toast;
mod dj;
mod ease;
mod ear;
mod faces;
mod dj_page;
pub use dj_page::open_dj_how;
mod together;
mod crowd;
mod train;
mod transition_picture;
#[cfg(any(target_os = "linux", windows))]
mod tray_bridge;
mod update;
mod volume;
mod window_controls;
pub use phone::Insets;
pub use window_controls::WindowRequest;

use crate::audio::Player;
use crate::backend::{Backend, CollectionId, LibraryReply, LinkReply, Pixels, PlaylistEdit, Reply, StorageStats, Wake};
use alert::Alert;
use integrations::Integrations;
use mochy_core::lyrics::models::LyricsProvider;
use playback::PlayQueue;
use crate::gfx::{Color, Gpu, Rect, Renderer, RuntimeShader, Scene, TextSystem};
use crate::images::Images;
use crate::pages::collection::{Action, CollectionPage};
use crate::pages::hero::HeroAction;
use crate::pages::home::{Feed, Home};
use crate::pages::library::{LibraryAction, LibraryPage};
use crate::pages::local::{LocalAction, LocalPage};
use crate::pages::shelves::Frame;
use crate::pages::artist::{ArtistAction, ArtistView};
use crate::pages::search::{SearchAction, SearchPage};
use crate::pages::{Covers, Opened, Picks};
use crate::theme::{BG, PAGE_PAD_X};
use crate::ui::{id, id_at, sub, Curve, Id, Ui};
use mochy_core::library::AppSettings;
use mochy_core::link::LinkStateView;
use mochy_core::lyrics::models::Lyrics;
use mochy_core::youtube::models::SongItem;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

// whether a tap is felt as well as seen, on a phone that can
#[cfg(target_os = "ios")]
pub(crate) fn knocks(settings: &AppSettings) -> bool {
    settings_prefs::pref_bool(settings, &["behavior", "haptics"], true)
}

// whether a like here is passed on to the signed in youtube music account
pub(crate) fn likes_go_to_youtube(settings: &AppSettings) -> bool {
    settings_prefs::pref_bool(settings, &["youtube", "sendLikes"], false)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Home,
    Library,
    Local,
    Downloads,
    Search,
    Stats,
    Dj,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaneTab {
    Queue,
    Lyrics,
}


pub struct Shell {
    pub tab: Tab,
    pub pane: Option<PaneTab>,
    pub shuffle: bool,
    pub repeat: u8, // 0=off, 1=repeat one, 2=repeat all
    pub mac: bool,
    // the iphone layout, the page full screen with a mini player and tabs at its foot, and the screen edges the system keeps
    pub phone: bool,
    pub insets: Insets,
    // what the custom window buttons asked the window to do, and whether it's maximised or fullscreen
    pub window_request: Option<WindowRequest>,
    pub maximized: bool,
    pub fullscreen: bool,
    // the window is covered or minimised, so nothing on screen needs moving pictures
    hidden: bool,
    // background restriction is active so decorative animations and decoders rest until the window is back
    restricted: bool,
    // a track changed while hidden or restricted, so lyrics and animated covers load when the window comes back
    bg_media_pending: bool,
    // gpu texture ids retired while the renderer was not in scope
    retired_images: Vec<crate::gfx::ImageId>,
    // the pane's tab while it slides shut, so its content doesn't vanish halfway out
    // the song playing (or loading), what's queued around it, and where it sits in that queue
    current: Option<SongItem>,
    queue: Vec<SongItem>,
    index: usize,
    lyrics: LyricsState,
    translated_lyrics: Option<(&'static str, LyricsState)>,
    pub player: Player,
    // the last playback error already shown, so the same one isn't raised every frame
    reported: Option<String>,
    // stream requests, the song queued for crossfade, and autoplay's radio
    pub(crate) play: PlayQueue,
    // a popup over everything (a song that couldn't play, an update), the copy it fades out with, and the song it's about
    pub(crate) alert: Option<Alert>,
    alert_shown: Option<Alert>,
    alert_song: Option<usize>,
    // discord and the scrobble sites
    pub(crate) integrations: Integrations,
    pub(crate) update: update::UpdateState,
    pub(crate) profiles: profiles::ProfilesUi,
    pub(crate) modules: settings_modules::ModulesUi,
    theme: module_theme::Theme,
    pub(crate) mcp_status: mochy_core::mcp::McpStatus,
    pub(crate) mcp_advanced: bool,
    // the lyrics source people picked for this song (none is automatic), and which sources have lyrics for it
    pub(crate) lyrics_source: Option<LyricsProvider>,
    pub(crate) lyrics_found: Option<(String, Vec<(LyricsProvider, i32)>)>,
    lyrics_scanning: bool,
    // the lyrics source picker, the button it opened from, and that button kept while the picker fades out
    lyrics_menu: Option<Id>,
    // per-song lyrics timing offsets in milliseconds, mirrored from the library snapshot
    pub(crate) lyrics_offsets: HashMap<String, i32>,
    // replies that need the gpu, kept until the window draws again
    deferred: Vec<Reply>,
    // a message for the toast, and when it first showed
    toast: Option<(String, Option<f32>)>,
    toast_shown: String,
    toast_act: Option<(&'static str, toast::ToastAct)>,
    pub(crate) ledger: crate::ledger::Ledger,
    report: ease::Report,
    pub(crate) ready: ready::Ready,
    pub(crate) asks: asks::Asks,
    pub(crate) train: train::Train,
    // friends' phones, for as long as they may tap fire
    pub(crate) crowd: Option<crowd::Crowd>,
    // when the device was last asked how it's doing
    asked_device: f32,
    // the full player and the queue over it, and on a phone the lyrics that take the cover's place
    pub full_open: bool,
    pub queue_open: bool,
    pub lyrics_open: bool,
    pub(crate) along: along::Along,
    pub(crate) strings: strings::Strings,
    // the sheet every menu opens in, what it's about and where it opened from
    pub sheet: sheet::SheetState,
    // cached song about data for the shared song details menu pages
    pub song_about: song_details::SongAboutCache,
    // countdown state for the sleep timer inside the shared menu
    pub sleep_timer: sleep_timer::SleepTimer,
    play_on: play_on::PlayOnUi,
    // container and provider metadata for the playing audio stream and the prefetched next one
    pub stream_meta: Option<crate::backend::StreamMeta>,
    pub queued_stream_meta: Option<crate::backend::StreamMeta>,
    // the phone's sheet for making a playlist or changing one of yours
    pub playlist_form: playlist_form::PlaylistForm,
    pub(crate) song_form: marks::SongForm,
    pub(crate) marks: marks::Marks,
    pub import_sheet: import_sheet::ImportSheet,
    // this computer's own queue set aside while the player shows the phone it steers
    pub steer: Option<steer::Steer>,
    // the steered phone's own settings, shown at the top of the settings window
    // the playhead the lyrics follow, smoothed onto the frame clock, and when it was last worked out
    clock: f64,
    clock_at: f32,
    // pins the player's opening to one point, for snapshots of the animation
    pub full_progress: Option<f32>,
    // where the pill was last drawn, which is where the full player grows from
    pill_rect: Option<Rect>,
    // the queue as it was before shuffle, so turning shuffle off puts it back
    unshuffled: Option<Vec<SongItem>>,
    // an album or playlist page open over the tab, its closing copy while shrinking back, and the card rect it grew from
    pub route: Option<CollectionPage>,
    closing_route: Option<CollectionPage>,
    route_from: Option<Rect>,
    pub route_progress: Option<f32>,
    // compiled lazily when the full player or lyrics first open so startup doesn't pay for them
    pub(crate) lyrics_bloom: Option<Rc<RuntimeShader>>,
    // live animated cover streams (full player + open album/playlist page)
    canvas: Option<crate::canvas::CanvasPlayer>,
    pub(crate) canvas_image: Option<crate::gfx::ImageId>,
    // a small blurred copy of the canvas's newest frame, mirrored to the right of the cover behind the player
    pub(crate) canvas_bg: Option<crate::gfx::ImageId>,
    // live youtube music video synced to the audio playhead and its eased edge colors for the player backdrop
    yt_video: Option<crate::video::YoutubeVideoPlayer>,
    pub(crate) yt_video_image: Option<crate::gfx::ImageId>,
    col_canvas: Option<crate::canvas::CanvasPlayer>,
    col_canvas_image: Option<crate::gfx::ImageId>,
    wake: Wake,
    // the full player's controls hide after a while of no movement during playback and come back on hover or move
    pub(crate) fp_last_pointer: Option<(f32, f32)>,
    pub(crate) fp_controls_at: f32,
    // the full player's volume speaker and whether it's open into a slider
    own_moth: own::OwnMoth,
    // how far down a finger has the open sheet
    sheet_pull: f32,
    sheet_rests: bool,
    // the line on the picture being made, none for the song's own picture
    picture_line: Option<String>,
    volume: volume::VolumeUi,
    // decoded covers waiting to upload to the gpu, dripped a few per frame so bursts never hitch
    pending_images: VecDeque<(String, Option<Pixels>)>,
    // shared settings, storage stats and mochy link state
    pub settings: AppSettings,
    pub storage: StorageStats,
    pub link_state: Option<LinkStateView>,
    pub(crate) settings_ui: settings::SettingsUi,
    pub(crate) sound: sound::SoundUi,
    pub(crate) stats: stats::StatsUi,
    pub(crate) backups: backups::BackupUi,
    pub(crate) together: together::TogetherUi,
    pub(crate) dj: dj::Dj,
    dj_at: f32,
    // a picture waiting to be drawn and saved, and when it was asked for
    pub(crate) share: Option<share::Share>,
    share_since: Option<f32>,
    // the song here waits while the microphone listens for another
    paused_to_hear: bool,
    ear: ear::Ear,
    bits: Vec<bits::Bit>,
    pub(crate) bits_ui: bits::BitsUi,
    pub(crate) styles: player_styles::StylesUi,
    pub(crate) moth: moth::MothUi,
    pub(crate) wearing: moth::Wearing,
    // the song's colours this frame
    pub(crate) look: Option<crate::look::Look>,
    // when something on screen has to change by itself, like a clock's minute, on the ui's own clock
    pub(crate) wake_by: Option<f32>,
    // the small windows that stay on top
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub(crate) mini: mini::Mini,
    // a custom effect just opened or pasted, on its way onto the mixer
    pub(crate) new_script: Option<(String, String)>,
    pub(crate) onboarding: onboarding::OnboardingUi,
    settings_loaded: bool,
    library_empty: Option<bool>,
    liked_ids: HashSet<String>,
    mirror_pushed_at: f32,
    mirror_sig: u64,
    home: Home,
    library: LibraryPage,
    pub(crate) local: LocalPage,
    pub(crate) search: SearchPage,
    // the search field takes the keyboard the next time the search page draws
    focus_search: bool,
    // an artist's page over the tab (albums open over it), its closing copy, where it grew from, and its moving banner
    pub(crate) artist: Option<ArtistView>,
    closing_artist: Option<ArtistView>,
    artist_from: Option<Rect>,
    artist_canvas: Option<crate::canvas::CanvasPlayer>,
    artist_canvas_image: Option<crate::gfx::ImageId>,
    artist_banner_visible: bool,
    backend: Backend,
    images: Images,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    mpris: mpris_bridge::MprisState,
    #[cfg(any(windows, target_os = "ios"))]
    smtc: smtc_bridge::SmtcState,
    #[cfg(any(target_os = "linux", windows))]
    tray: tray_bridge::TrayState,
}

pub(crate) enum LyricsState {
    Nothing,
    Finding,
    Found(Lyrics),
    Missing,
}

// the stylesheet's breakpoints, worked out for this window size
pub(crate) struct Metrics {
    pub width: f32,
    pub height: f32,
    // the player down the right side, which a narrow window has no room for
    pub beside: bool,
    pub gutter: f32,
    // the iphone layout, and how much of the screen's top and foot the status bar and home bar keep
    pub phone: bool,
    pub safe_top: f32,
    pub safe_bottom: f32,
}

impl Metrics {
    fn new(width: f32, height: f32, phone: bool, insets: Insets) -> Self {
        if phone {
            return Self {
                width,
                height,
                beside: false,
                gutter: phone::GUTTER,
                phone: true,
                safe_top: insets.top,
                safe_bottom: insets.bottom,
            };
        }
        Self {
            width,
            height,
            beside: width >= 960.0,
            gutter: PAGE_PAD_X,
            phone: false,
            safe_top: 0.0,
            safe_bottom: 0.0,
        }
    }
}

impl Shell {
    pub fn new(_gpu: &Gpu, _renderer: &mut Renderer, wake: Wake) -> Result<Self, String> {
        let backend = Backend::start(wake.clone())?;
        backend.home();
        backend.library();
        backend.local_tracks();
        backend.modules();
        Ok(Self {
            tab: Tab::Home,
            pane: None,
            shuffle: false,
            repeat: 0, // 0=off, 1=repeat one, 2=repeat all
            mac: cfg!(target_os = "macos"),
            phone: cfg!(target_os = "ios"),
            insets: Insets::default(),
            window_request: None,
            maximized: false,
            fullscreen: false,
            hidden: false,
            restricted: false,
            bg_media_pending: false,
            retired_images: Vec::new(),
            current: None,
            queue: Vec::new(),
            index: 0,
            lyrics: LyricsState::Nothing,
            translated_lyrics: None,
            player: Player::new(),
            reported: None,
            play: PlayQueue::default(),
            alert: None,
            alert_shown: None,
            alert_song: None,
            integrations: Integrations::default(),
            update: update::UpdateState::default(),
            modules: settings_modules::ModulesUi::default(),
            theme: module_theme::Theme::default(),
            mcp_status: mochy_core::mcp::McpStatus::default(),
            mcp_advanced: false,
            profiles: {
                let mut p = profiles::ProfilesUi::default();
                p.load();
                p
            },
            lyrics_source: None,
            lyrics_found: None,
            lyrics_scanning: false,
            lyrics_menu: None,
            lyrics_offsets: HashMap::new(),
            deferred: Vec::new(),
            toast: None,
            toast_shown: String::new(),
            toast_act: None,
            ledger: crate::ledger::Ledger::load(),
            report: ease::Report::default(),
            ready: ready::Ready::default(),
            asks: asks::Asks::default(),
            train: train::Train::default(),
            crowd: None,
            asked_device: f32::MIN,
            full_open: false,
            queue_open: false,
            lyrics_open: false,
            along: along::Along::default(),
            strings: strings::Strings::default(),
            sheet: sheet::SheetState::default(),
            song_about: song_details::SongAboutCache::default(),
            sleep_timer: sleep_timer::SleepTimer::default(),
            play_on: play_on::PlayOnUi::default(),
            stream_meta: None,
            queued_stream_meta: None,
            playlist_form: playlist_form::PlaylistForm::default(),
            song_form: marks::SongForm::default(),
            marks: marks::Marks::default(),
            import_sheet: import_sheet::ImportSheet::default(),
            steer: None,
            clock: 0.0,
            clock_at: 0.0,
            full_progress: None,
            pill_rect: None,
            unshuffled: None,
            route: None,
            closing_route: None,
            route_from: None,
            route_progress: None,
            lyrics_bloom: None,
            canvas: None,
            canvas_image: None,
            canvas_bg: None,
            yt_video: None,
            yt_video_image: None,
            col_canvas: None,
            col_canvas_image: None,
            wake,
            fp_last_pointer: None,
            fp_controls_at: 0.0,
            own_moth: own::OwnMoth::default(),
            sheet_pull: 0.0,
            sheet_rests: false,
            picture_line: None,
            volume: volume::VolumeUi::default(),
            pending_images: VecDeque::new(),
            settings: AppSettings::default(),
            storage: StorageStats::default(),
            link_state: None,
            settings_ui: settings::SettingsUi::default(),
            sound: sound::SoundUi::default(),
            stats: stats::StatsUi::default(),
            backups: backups::BackupUi::default(),
            together: together::TogetherUi::default(),
            dj: dj::Dj::default(),
            dj_at: 0.0,
            share: None,
            share_since: None,
            paused_to_hear: false,
            ear: ear::Ear::Shut,
            bits: Vec::new(),
            bits_ui: bits::BitsUi::default(),
            styles: player_styles::StylesUi::default(),
            moth: moth::MothUi::default(),
            wearing: moth::Wearing::default(),
            look: None,
            wake_by: None,
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            mini: mini::Mini::default(),
            new_script: None,
            onboarding: onboarding::OnboardingUi::default(),
            settings_loaded: false,
            library_empty: None,
            liked_ids: HashSet::new(),
            mirror_pushed_at: -10.0,
            mirror_sig: 0,
            home: Home::new(),
            library: LibraryPage::new(),
            local: LocalPage::new(),
            search: SearchPage::default(),
            focus_search: false,
            artist: None,
            closing_artist: None,
            artist_from: None,
            artist_canvas: None,
            artist_canvas_image: None,
            artist_banner_visible: true,
            backend,
            images: Images::default(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            mpris: mpris_bridge::MprisState::default(),
            #[cfg(any(windows, target_os = "ios"))]
            smtc: smtc_bridge::SmtcState::default(),
            #[cfg(any(target_os = "linux", windows))]
            tray: tray_bridge::TrayState::default(),
        })
    }

    pub fn open_settings(&mut self, cat: Option<&str>, sub: Option<&str>) {
        let target = cat.and_then(settings_prefs::Category::from_str).unwrap_or(self.settings_ui.category);
        self.settings_ui.open_at(target, &self.backend);
        if let Some(s) = sub {
            match (target, s) {
                (settings_prefs::Category::AudioLab, "strings") => self.settings_ui.audio_lab_sub = Some("strings"),
                (settings_prefs::Category::AudioLab, "eq") => self.settings_ui.audio_lab_sub = Some("eq"),
                (settings_prefs::Category::AudioLab, "quality") => self.settings_ui.audio_lab_sub = Some("quality"),
                (settings_prefs::Category::AudioLab, "transition") => self.settings_ui.audio_lab_sub = Some("transition"),
                (settings_prefs::Category::AudioLab, "fx") => self.settings_ui.audio_lab_sub = Some("fx"),
                (settings_prefs::Category::AudioLab, "room") => self.settings_ui.audio_lab_sub = Some("room"),
                (settings_prefs::Category::AudioLab, "mixer") => self.settings_ui.audio_lab_sub = Some("mixer"),
                (settings_prefs::Category::AudioLab, "headphones") => self.settings_ui.audio_lab_sub = Some("headphones"),
                (settings_prefs::Category::Modules, page) => {
                    self.modules.theme_page = self.theme.module_id().map(|module| (module.to_owned(), page.to_owned()));
                }
                (settings_prefs::Category::Devices, "add") => {
                    self.settings_ui.devices.sub = devices::DevicesSub::Add;
                    self.backend.link_open_pairing();
                }
                _ => {}
            }
        }
    }

    // listen together, or a new playlist, for pictures of them
    pub fn open_sheet_sample(&mut self, together: bool, room: bool) {
        if together {
            self.show_together();
            if room {
                together::sample(self);
            }
        } else {
            playlist_form::open_new(self, Vec::new());
        }
    }

    // the cover pulled up as if to throw it, for a picture
    pub fn hold_up(&mut self) {
        moth::hold_up(self);
    }

    // a phone's list of settings, for pictures of it
    pub fn show_settings_list(&mut self) {
        self.settings_ui.phone_page = false;
    }

    // whichever settings scroll view shows, for pictures of its lower half
    pub fn settings_scroll_id(&self) -> crate::ui::Id {
        if self.phone && !self.settings_ui.phone_page {
            id("sp-list-scroll")
        } else {
            id_at("sp-pane", self.settings_ui.category as usize)
        }
    }

    pub fn launch_onboarding(&mut self) {
        self.onboarding.launch(&self.settings);
    }

    pub fn open_import_sample(&mut self, stage: &str) {
        import_sheet::open_sample(self, stage);
    }

    pub fn open_onboarding(&mut self, step: Option<&str>, modal: Option<&str>) {
        let s = step.and_then(onboarding::Step::from_str).unwrap_or(onboarding::Step::Splash);
        let m = modal.and_then(onboarding::PhoneModal::from_str).unwrap_or(onboarding::PhoneModal::Closed);
        self.onboarding.launch_at(s, m, &self.settings);
    }

    // greets with the welcome once the settings and library are in, if this turns out to be the first start
    pub fn welcome_first_start(&mut self) {
        self.onboarding.auto_checked = false;
        self.maybe_auto_launch_onboarding();
    }

    fn maybe_auto_launch_onboarding(&mut self) {
        if self.onboarding.auto_checked || self.onboarding.open || !self.settings_loaded {
            return;
        }
        let Some(empty) = self.library_empty else { return };
        self.onboarding.auto_checked = true;
        if empty && !settings_prefs::onboarding_completed(&self.settings) {
            self.onboarding.launch(&self.settings);
        }
    }

    pub(crate) fn apply_settings(&mut self) {
        self.marks = marks::Marks::read(&self.settings);
        self.bits = bits::read(&self.settings);
        let layout = crate::pages::sections::Layout { order: settings_prefs::pref_value(&self.settings, &["home", "order"]), hidden: settings_prefs::pref_value(&self.settings, &["home", "hidden"]) };
        self.home.set_layout(layout, settings_prefs::pref_bool(&self.settings, &["home", "compact"], false));
        crate::i18n::set_choice(settings_prefs::language(&self.settings));
        crate::theme::set_cover_rounding(settings_prefs::pref_f32(&self.settings, &["appearance", "coverRadius"], 14.0));
        romanize::HANGUL.store(settings_prefs::hangul_readings(&self.settings), std::sync::atomic::Ordering::Relaxed);
        self.give_strings(true);
        self.player.set_mixer(sound::mixer_settings(&self.settings));
        self.player.set_skip_silence(settings_prefs::pref_bool(&self.settings, &["playback", "skipSilence"], false));
        self.player.set_crossfade(settings_prefs::crossfade_secs(&self.settings));
        self.player.set_output(play_on::picked_output(self));
        self.restore_volume();
        if self.steer.is_none() {
            self.repeat = settings_prefs::pref_f32(&self.settings, &["playback", "repeat"], 0.0).clamp(0.0, 2.0) as u8;
        }
    }

    pub(crate) fn current_liked(&self) -> bool {
        if let Some(remote) = self.steered() {
            return remote.liked;
        }
        self.current.as_ref().is_some_and(|s| self.liked_ids.contains(&s.id))
    }

    pub(crate) fn toggle_like(&mut self) {
        if let Some(song) = self.current.clone().filter(|_| self.steer.is_none()) {
            self.love(song);
        }
    }

    pub(super) fn love(&mut self, song: SongItem) {
        if !self.liked_ids.remove(&song.id) {
            self.liked_ids.insert(song.id.clone());
        }
        self.backend.toggle_like(song);
    }

    pub(crate) fn steering_remote_name(&self) -> Option<String> {
        self.link_state.as_ref().and_then(|s| s.remote.as_ref()).map(|r| r.name.clone())
    }

    pub(crate) fn push_player_mirror(&mut self, force: bool) {
        // while the player shows the steered phone, what it shows isn't this computer's to tell anyone
        if self.steer.is_some() {
            return;
        }
        let now = self.clock_at;
        let song_id = self.current.as_ref().map(|s| s.id.as_str()).unwrap_or("");
        let mut sig = (self.playing() as u64) ^ ((self.index as u64) << 2) ^ ((self.queue.len() as u64) << 16) ^ ((self.current_liked() as u64) << 1) ^ (((self.player.volume() * 100.0).round() as u64) << 40);
        sig ^= (self.local_playback_ready() as u64) << 56;
        for b in song_id.bytes() {
            sig = (sig ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        let changed = sig != self.mirror_sig;
        let interval = if changed { 0.25 } else if self.playing() { 5.0 } else { 30.0 };
        if force || (now - self.mirror_pushed_at) >= interval {
            self.mirror_sig = sig;
            self.mirror_pushed_at = now;
            self.backend.link_update_player(remote::build_mirror(self));
        }
    }

    fn local_playback_ready(&self) -> bool {
        self.player.has_song() && self.play.want_now.is_none() && self.player.has_played_samples()
            && !self.player.output_stalled() && self.player.error().is_none()
    }

    // takes in whatever the backend finished since the last frame, capping gpu texture uploads per frame when max_uploads is above 0
    pub fn pump(&mut self, gpu: &Gpu, renderer: &mut Renderer) {
        self.pump_budget(gpu, renderer, 6);
    }

    pub fn pump_all(&mut self, gpu: &Gpu, renderer: &mut Renderer) {
        self.pump_budget(gpu, renderer, usize::MAX);
    }

    fn pump_budget(&mut self, gpu: &Gpu, renderer: &mut Renderer, max_uploads: usize) {
        for id in self.retired_images.drain(..) {
            renderer.remove_image(id);
        }
        self.onboarding.sync_resources(gpu, renderer);
        self.profiles.sync_resources(gpu, renderer, &self.settings);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.poll_mpris();
        #[cfg(any(target_os = "linux", windows))]
        self.poll_tray();
        #[cfg(any(windows, target_os = "ios"))]
        self.poll_smtc();
        self.follow_mute();
        // compiled only once it's actually needed
        if self.lyrics_bloom.is_none() && (self.full_open || self.full_progress.is_some() || self.pane == Some(PaneTab::Lyrics)) {
            if let Ok(shader) = renderer.shader(gpu, include_str!("../shaders/lyrics_bloom.agsl")) {
                self.lyrics_bloom = Some(shader);
            }
        }
        let mut replies: Vec<Reply> = std::mem::take(&mut self.deferred);
        replies.extend(self.backend.replies());
        for reply in replies {
            match reply {
                Reply::Canvas { song_id, clip } => {
                    if self.current.as_ref().is_some_and(|s| s.id == song_id) && settings_prefs::animated_covers_enabled(&self.settings) {
                        if let Some(old) = self.canvas.take() {
                            old.dispose(renderer);
                            self.canvas_image = None;
                            self.canvas_bg = None;
                        }
                        if let Some(path) = clip {
                            let hq = settings_prefs::canvas_high_quality(&self.settings);
                            self.canvas = Some(crate::canvas::CanvasPlayer::start(song_id, path, hq, self.wake.clone()));
                        }
                    }
                }
                Reply::CollectionCanvas { key, clip } => {
                    let matches_route = self.route.as_ref().is_some_and(|p| format!("{:?}", p.opened.id) == key);
                    if matches_route && settings_prefs::animated_covers_enabled(&self.settings) {
                        if let Some(old) = self.col_canvas.take() {
                            old.dispose(renderer);
                            self.col_canvas_image = None;
                        }
                        if let Some(path) = clip {
                            let hq = settings_prefs::canvas_high_quality(&self.settings);
                            self.col_canvas = Some(crate::canvas::CanvasPlayer::start(key, path, hq, self.wake.clone()));
                        }
                    }
                }
                Reply::ArtistClip { id, clip } => {
                    if self.artist.as_ref().is_some_and(|a| a.id == id) && settings_prefs::animated_covers_enabled(&self.settings) {
                        if let Some(old) = self.artist_canvas.take() {
                            old.dispose(renderer);
                        }
                        self.artist_canvas_image = None;
                        if let Some(path) = clip {
                            let (bw, bh) = if settings_prefs::canvas_high_quality(&self.settings) { crate::canvas::BANNER_HQ } else { crate::canvas::BANNER_LQ };
                            self.artist_canvas = Some(crate::canvas::CanvasPlayer::start_sized(id, path, bw, bh, self.wake.clone()));
                        }
                    }
                }
                Reply::VideoStream { song_id, stream } => {
                    if self.current.as_ref().is_some_and(|s| s.id == song_id) && settings_prefs::yt_video_enabled(&self.settings) {
                        if let Some(old) = self.yt_video.take() {
                            old.dispose(renderer);
                            self.yt_video_image = None;
                        }
                        if let Some(info) = stream {
                            let hq = settings_prefs::canvas_high_quality(&self.settings);
                            self.yt_video = Some(crate::video::YoutubeVideoPlayer::start(song_id, info, hq, player_styles::picked(&self.settings) == player_styles::Style::Video, self.wake.clone()));
                        }
                    }
                }
                other => self.take_reply(other),
            }
        }
        // the artist's banner moves only while their page and hero are on screen
        let artist_showing = settings_prefs::animated_covers_enabled(&self.settings)
            && self.artist.as_ref().is_some_and(|a| self.artist_canvas.as_ref().is_some_and(|c| c.song_id() == a.id));
        if !artist_showing {
            if let Some(old) = self.artist_canvas.take() {
                old.dispose(renderer);
                self.artist_canvas_image = None;
            }
        } else if let Some(c) = self.artist_canvas.as_mut() {
            let visible = !self.hidden && !self.restricted && !self.full_open && self.route.is_none() && self.artist_banner_visible;
            c.set_visible(visible);
            if visible {
                self.artist_canvas_image = c.upload(gpu, renderer);
            }
        }
        let mut uploaded = 0;
        while uploaded < max_uploads {
            let Some((key, pixels)) = self.pending_images.pop_front() else { break };
            self.images.accept(gpu, renderer, key, pixels);
            uploaded += 1;
        }
        // manage synced youtube music video playback and edge color adaptation when enabled in the player menu
        let yt_pos = self.position();
        let yt_paused = !self.playing();
        let want_yt = settings_prefs::yt_video_enabled(&self.settings)
            && self.current.as_ref().is_some_and(|s| self.yt_video.as_ref().is_some_and(|v| v.song_id() == s.id));
        if !want_yt {
            if let Some(old) = self.yt_video.take() {
                old.dispose(renderer);
                self.yt_video_image = None;
            }
        } else if let Some(yt) = self.yt_video.as_mut() {
            let showing = (self.full_open || self.full_progress.is_some()) && !self.hidden && !self.restricted;
            yt.sync_clock(yt_pos, yt_paused);
            yt.set_visible(showing);
            if showing {
                self.yt_video_image = yt.upload(gpu, renderer);
            }
        }
        // stop animated cover if disabled or song changed, otherwise upload its newest decoded frame in place
        let want_canvas = settings_prefs::animated_covers_enabled(&self.settings)
            && self.current.as_ref().is_some_and(|s| self.canvas.as_ref().is_some_and(|c| c.song_id() == s.id));
        if !want_canvas {
            if let Some(old) = self.canvas.take() {
                old.dispose(renderer);
                self.canvas_image = None;
                self.canvas_bg = None;
            }
        } else if let Some(canvas) = self.canvas.as_mut() {
            // rest the animated cover while a youtube video is actively drawing frames over it
            let showing = (self.full_open || self.full_progress.is_some()) && !self.hidden && !self.restricted && self.yt_video_image.is_none();
            let behind = settings_prefs::canvas_background_enabled(&self.settings);
            canvas.set_visible(showing);
            canvas.set_background(showing && behind);
            if showing {
                self.canvas_image = canvas.upload(gpu, renderer);
                self.canvas_bg = if behind { canvas.upload_bg(gpu, renderer) } else { None };
            }
        }
        // manage the album/playlist page's animated canvas lifecycle (auto-stops when leaving the page)
        let want_col_canvas = settings_prefs::animated_covers_enabled(&self.settings)
            && !self.full_open
            && self.route.as_ref().is_some_and(|r| self.col_canvas.as_ref().is_some_and(|c| c.song_id() == format!("{:?}", r.opened.id)));
        if !want_col_canvas {
            if let Some(old) = self.col_canvas.take() {
                old.dispose(renderer);
                self.col_canvas_image = None;
            }
        } else if let Some(c) = self.col_canvas.as_mut() {
            let visible = !self.hidden && !self.restricted;
            c.set_visible(visible);
            if visible {
                self.col_canvas_image = c.upload(gpu, renderer);
            }
        }
        self.take_side_replies();
        self.theme.sync(&self.modules.list, gpu, renderer);
        self.pump_mcp();
    }

    // one answer from the backend that doesn't need the gpu, the ones that do wait for the next drawn frame
    fn take_reply(&mut self, mut reply: Reply) {
        self.marks.polish(&mut reply);
        match reply {
            Reply::Home(Ok(page)) => {
                self.home.set_feed(Feed::Ready(page));
                // asked for once the feed is in, so the settings are known by then
                self.backend.recommend(self.settings.hide_explicit);
            }
            Reply::Recommended(kind, rows) => self.home.set_recommended(kind, rows),
            Reply::ArtistVideos { live, music } => self.home.set_artist_videos(live, music),
            Reply::Home(Err(e)) => {
                eprintln!("home feed failed: {e}");
                self.home.set_feed(Feed::Failed);
            }
            Reply::Image { key, pixels } => {
                // drop decoded bitmaps that land while hidden so pending images never pile up in ram
                if !self.hidden {
                    while self.pending_images.len() >= 64 {
                        self.pending_images.pop_front();
                    }
                    self.pending_images.push_back((key, pixels));
                }
            }
            Reply::Lyrics { song_id, lyrics, picked } => {
                if self.current.as_ref().is_some_and(|s| s.id == song_id) {
                    self.lyrics = lyrics.map_or(LyricsState::Missing, LyricsState::Found);
                    self.lyrics_source = picked;
                }
            }
            Reply::ImportedLyrics { song, lyrics } => {
                if self.current.as_ref().is_some_and(|current| crate::downloads::lyric_key(current) == crate::downloads::lyric_key(&song)) {
                    self.lyrics = LyricsState::Found(lyrics);
                    self.lyrics_source = Some(LyricsProvider::Module);
                }
                self.toast("Lyrics imported and available offline.".into());
            }
            Reply::TranslatedLyrics { song_id, language, lyrics } => {
                if self.current.as_ref().is_some_and(|song| song.id == song_id)
                    && self.translated_lyrics.as_ref().is_some_and(|(wanted, _)| *wanted == language)
                {
                    if let Some(lyrics) = lyrics {
                        self.translated_lyrics = Some((language, LyricsState::Found(lyrics)));
                    } else {
                        self.translated_lyrics = None;
                        self.toast("No translated YouTube captions are available for this song.".into());
                    }
                }
            }
            Reply::LyricsScan { song_id, found } => {
                self.lyrics_scanning = false;
                self.lyrics_found = Some((song_id, found));
            }
            Reply::Stream { song_id, handoff, result } => self.accept_stream(song_id, handoff, result),
            Reply::Next { song_id, result } => self.accept_next(song_id, result),
            Reply::More { seed, result } => self.accept_more(seed, result),
            Reply::Collection { id, result } => {
                sheet::collection_arrived(self, &id, result.as_ref().ok().map(|c| c.songs.clone()));
                if let Some(page) = self.route.as_mut().filter(|p| p.opened.id == id) {
                    if let Ok(col_data) = &result {
                        if settings_prefs::animated_covers_enabled(&self.settings) {
                            let key = format!("{:?}", id);
                            let is_album = matches!(id, CollectionId::Album(_));
                            let first = col_data.songs.first().cloned();
                            let hq = settings_prefs::canvas_high_quality(&self.settings);
                            self.backend.collection_canvas(key, col_data.title.clone(), col_data.subtitle.clone(), is_album, first, hq);
                        }
                    }
                    page.loaded = Some(result);
                }
            }
            reply @ (Reply::Settings(_) | Reply::Saved(..)) if self.backend.outdated(&reply) => {}
            Reply::Settings(s) | Reply::Saved(_, s) => {
                let was_yt = settings_prefs::yt_video_enabled(&self.settings);
                let was_canvas = settings_prefs::animated_covers_enabled(&self.settings);
                let was_hq = settings_prefs::canvas_high_quality(&self.settings);
                self.settings = s.clone();
                self.settings_ui.devices.device_name_synced = false;
                self.onboarding.sync_profile_from_settings(&s);
                self.apply_settings();
                self.settings_loaded = true;
                self.maybe_auto_launch_onboarding();
                self.refresh_greeting();
                // if a controlling phone toggled video or cover quality remotely, start or refresh the stream right away
                let now_yt = settings_prefs::yt_video_enabled(&self.settings);
                let now_canvas = settings_prefs::animated_covers_enabled(&self.settings);
                let now_hq = settings_prefs::canvas_high_quality(&self.settings);
                if let Some(song) = self.current.clone() {
                    if now_yt && (!was_yt || now_hq != was_hq) {
                        self.backend.video_stream(song.clone(), now_hq);
                    }
                    if now_canvas && (!was_canvas || now_hq != was_hq) {
                        self.backend.canvas(song, now_hq);
                    }
                }
                #[cfg(target_os = "linux")]
                self.sync_top_bar_pref_once();
                self.maybe_check_update();
            }
            Reply::Storage(stats) => self.storage = stats,
            Reply::Session(session) => self.restore_session(session),
            Reply::LocalTracks { tracks, scanning } => self.local.accept(tracks, scanning),
            Reply::Outputs(list) => self.accept_outputs(list),
            Reply::PickedPicture(path) if self.song_form.is_open() => self.song_form.picked(path),
            Reply::PickedPicture(path) => self.playlist_form.picked(path),
            #[cfg(target_os = "ios")]
            Reply::LockCover { url, file } => self.accept_lock_cover(url, file),
            Reply::Heard(result) => {
                let answer = match result {
                    Ok(Some(song)) => ear::Ear::Heard { title: song.title, artist: song.artist },
                    Ok(None) => ear::Ear::Missed("Nobody knows that one. Try again closer to the sound.".into()),
                    Err(trouble) => ear::Ear::Missed(trouble),
                };
                self.heard(answer);
            }
            Reply::Speakers(found) => self.play_on.found(found),
            Reply::Cast(result) => self.accept_cast(result),
            Reply::Room(way) => self.accept_room(way),
            Reply::DjSongs(result) => self.dj_found(result),
            Reply::DjGathered(known, new) => self.asks_found(known, new),
            Reply::DjAlike(id, songs) => self.asks_alike(&id, songs),
            Reply::DjWords(id, starts) => self.dj_read(&id, &starts),
            Reply::Backup { plan, files } => self.backups.accept(plan, files),
            Reply::Font(name, path) => {
                settings_prefs::set_pref(&mut self.settings, &["appearance", "font"], serde_json::json!({ "name": name, "path": path }));
                self.backend.update_settings(self.settings.clone());
            }
            Reply::Stats(found) => {
                if found.label.is_empty() {
                    self.grow_own_moth(&found);
                }
                self.stats.take(found);
            }
            Reply::Headphones(found) => self.sound.headphones = Some(found.map(std::sync::Arc::new)),
            Reply::Headphone(name, text) => {
                settings_prefs::set_pref(&mut self.settings, &["audioLab", "headphone"], serde_json::json!({ "name": name, "text": text }));
                self.apply_settings();
                self.backend.update_settings(self.settings.clone());
                self.toast(format!("Set up for {name}."));
            }
            Reply::Script(name, source) => self.new_script = Some((name, source)),
            Reply::Import(news) => {
                if let Some(note) = self.import_sheet.accept(news) {
                    self.toast_with(note, "Open", toast::ToastAct::Playlists);
                }
            }
            Reply::Toast(msg) => {
                self.modules.adding = false;
                self.toast(msg);
            }
            Reply::Integration(news) => settings_integrations::accept(self, news),
            Reply::Update(news) => self.accept_update(news),
            Reply::Profiles(news) => self.accept_profiles(news),
            Reply::Modules(list) => {
                self.modules.adding = false;
                self.modules.list = list;
            }
            Reply::ModuleCatalog(result) => self.modules.accept_catalog(result),
            Reply::McpStatus(status) => {
                self.mcp_status = status;
            }
            Reply::Search { query, filter, result } => self.search.accept(query, filter, result),
            Reply::SearchMore { query, filter, result } => self.search.accept_more(query, filter, result),
            Reply::SearchSuggestions { query, suggestions } => self.search.accept_suggestions(query, suggestions),
            Reply::Moods(result) => self.search.moods = Some(result),
            Reply::Category { browse_id, result } => self.search.accept_category(browse_id, result),
            Reply::MoodCovers { browse_id, params, covers } => self.search.accept_mood_covers(browse_id, params, covers),
            Reply::Artist { id, result } => {
                sheet::artist_arrived(self, &id, result.as_ref().ok().map(|d| crate::pages::artist::artist_songs(&d.page)));
                if let Some(view) = self.artist.as_mut().filter(|a| a.id == id) {
                    if let Ok(data) = &result {
                        view.name = data.page.artist.title.clone();
                    }
                    view.loaded = Some(result);
                    let already_playing = self.artist_canvas.as_ref().is_some_and(|c| c.song_id() == id);
                    if !already_playing {
                        if let (Some(url), true) = (view.video().map(str::to_string), settings_prefs::animated_covers_enabled(&self.settings)) {
                            self.backend.artist_clip(&id, &url, settings_prefs::canvas_high_quality(&self.settings));
                        }
                    }
                }
            }
            Reply::ArtistEditorial { id, apple } => {
                if let Some(view) = self.artist.as_mut().filter(|a| a.id == id) {
                    if apple.is_some() {
                        view.apple = apple;
                    }
                    let already_playing = self.artist_canvas.as_ref().is_some_and(|c| c.song_id() == id);
                    if !already_playing {
                        if let (Some(url), true) = (view.video().map(str::to_string), settings_prefs::animated_covers_enabled(&self.settings)) {
                            self.backend.artist_clip(&id, &url, settings_prefs::canvas_high_quality(&self.settings));
                        }
                    }
                }
            }
            Reply::SongAbout { song_id, about } => self.song_about.accept(&song_id, about),
            gpu @ (Reply::Canvas { .. } | Reply::CollectionCanvas { .. } | Reply::ArtistClip { .. } | Reply::VideoStream { .. }) => {
                // keep only the newest pending gpu reply of each kind while hidden
                self.deferred.retain(|prev| std::mem::discriminant(prev) != std::mem::discriminant(&gpu));
                self.deferred.push(gpu);
            }
        }
    }

    // the library and mochy link come on channels of their own
    fn take_side_replies(&mut self) {
        let library: Vec<LibraryReply> = self.backend.library_replies().collect();
        for reply in library {
            match reply {
                LibraryReply::Snapshot(mut snapshot) => {
                    self.marks.wear_library(&mut snapshot);
                    self.liked_ids = snapshot.liked_ids.iter().cloned().collect();
                    self.lyrics_offsets = snapshot.lyrics_offsets.clone();
                    self.library_empty = Some(snapshot.liked_songs.is_empty() && snapshot.recent_songs.is_empty() && snapshot.playlists.is_empty());
                    self.maybe_auto_launch_onboarding();
                    self.home.set_library(self.marks.suggestions(snapshot.clone()));
                    if self.library.snapshot().is_none() {
                        self.ask_own_moth();
                    }
                    self.library.accept(snapshot);
                    if self.tab == Tab::Stats && self.stats.story.is_none() {
                        self.stats.ask(&self.backend);
                    }
                }
                LibraryReply::CoverError(message) => self.toast(message),
            }
        }
        let link_events: Vec<LinkReply> = self.backend.link_replies().collect();
        for ev in link_events {
            match ev {
                LinkReply::State(state) => {
                    self.link_state = Some(state);
                    steer::follow(self);
                }
                LinkReply::Command(cmd) => remote::handle_command(self, cmd),
                LinkReply::Toast(msg) | LinkReply::RemoteError(msg) => self.toast(msg),
                LinkReply::PairResult(Ok(dev)) => {
                    self.onboarding.on_paired(dev.id.clone(), &self.backend);
                    self.settings_ui.devices.on_paired(dev.name.clone());
                    self.toast(format!("Paired with {}.", dev.name));
                }
                LinkReply::PairResult(Err(err)) => {
                    self.settings_ui.devices.pair_note = Some((err.clone(), true));
                    self.onboarding.pair_note = Some((err, true));
                }
                LinkReply::PairingResult(Err(err)) => {
                    self.settings_ui.devices.pair_note = Some((err.clone(), true));
                    self.onboarding.pair_note = Some((err, true));
                }
                LinkReply::PairingResult(Ok(_)) => {}
                LinkReply::Paired { id, name } => {
                    // the phone typed the code: leave the code screens, the same as when this computer started it
                    self.onboarding.on_paired(id, &self.backend);
                    if self.settings_ui.devices.is_pairing() {
                        self.backend.link_close_pairing();
                        self.settings_ui.devices.on_paired(if name.is_empty() { "your device".into() } else { name });
                    }
                }
                LinkReply::SyncResult { id, result } => {
                    self.onboarding.on_synced(&id);
                    match result {
                        Ok(msg) if msg.is_empty() => {}
                        // onboarding's first sync may already be running, and saying so there only confuses
                        Err(err) if err.contains("Already syncing") && self.onboarding.active() => {}
                        Ok(msg) | Err(msg) => self.toast(msg),
                    }
                }
            }
        }
    }

    // keeps the music going while the window is hidden, taking the backend's answers and the player's news with nothing drawn
    pub fn background(&mut self, time: f32) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.poll_mpris();
        #[cfg(any(target_os = "linux", windows))]
        self.poll_tray();
        #[cfg(any(windows, target_os = "ios"))]
        self.poll_smtc();
        self.follow_mute();
        let replies: Vec<Reply> = self.backend.replies().collect();
        for reply in replies {
            self.take_reply(reply);
        }
        self.take_side_replies();
        self.pump_mcp();
        self.tick_playback(time);
        self.tick_clock(time);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.sync_mpris();
        #[cfg(any(target_os = "linux", windows))]
        self.sync_tray();
        #[cfg(any(windows, target_os = "ios"))]
        self.sync_smtc();
    }

    // the window was covered, minimised or shown again, and animated covers rest while nobody can see them
    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        if hidden {
            self.pause_decoders();
        } else {
            self.resume_foreground_media();
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn is_restricted(&self) -> bool {
        self.restricted
    }

    pub fn background_restriction(&self) -> bool {
        settings_prefs::background_restriction_enabled(&self.settings)
    }

    pub fn has_cached_images(&self) -> bool {
        self.images.has_ready() || !self.retired_images.is_empty()
    }

    // sweeps expired cover textures, retired video textures and the idle japanese dictionary
    pub fn sweep_idle(&mut self, renderer: &mut Renderer) -> bool {
        let mut freed = false;
        for id in self.retired_images.drain(..) {
            renderer.remove_image(id);
            freed = true;
        }
        freed |= self.images.sweep(renderer);
        freed |= romanize::sweep_idle();
        freed
    }

    pub fn set_restricted(&mut self, restricted: bool) {
        self.restricted = restricted;
        if restricted {
            self.pause_decoders();
        } else if !self.hidden {
            self.resume_foreground_media();
        }
    }

    // frees cover textures, video buffers and the japanese dictionary when hidden so background ram stays tiny
    pub fn enter_background(&mut self, renderer: &mut Renderer) {
        self.hidden = true;
        self.restricted = true;
        self.release_video_gpu(renderer);
        self.pending_images.clear();
        self.pending_images.shrink_to_fit();
        self.images.trim_background(renderer);
        romanize::unload_dictionary();
    }

    // trims video decoders, offscreen covers and the dictionary while unfocused so the app stays light behind other windows
    pub fn trim_unfocused(&mut self, renderer: &mut Renderer) {
        self.restricted = true;
        self.release_video_gpu(renderer);
        self.images.trim_offscreen(renderer, Duration::from_secs(5));
        romanize::unload_dictionary();
    }

    fn pause_decoders(&self) {
        for canvas in [self.canvas.as_ref(), self.col_canvas.as_ref(), self.artist_canvas.as_ref()].into_iter().flatten() {
            canvas.set_visible(false);
        }
        if let Some(yt) = self.yt_video.as_ref() {
            yt.set_visible(false);
        }
    }

    fn release_video_gpu(&mut self, renderer: &mut Renderer) {
        for id in self.retired_images.drain(..) {
            renderer.remove_image(id);
        }
        if let Some(c) = self.canvas.as_mut() {
            c.release_gpu(renderer);
        }
        if let Some(c) = self.col_canvas.as_mut() {
            c.release_gpu(renderer);
        }
        if let Some(c) = self.artist_canvas.as_mut() {
            c.release_gpu(renderer);
        }
        if let Some(yt) = self.yt_video.as_mut() {
            yt.release_gpu(renderer);
        }
        self.canvas_image = None;
        self.canvas_bg = None;
        self.col_canvas_image = None;
        self.artist_canvas_image = None;
        self.yt_video_image = None;
    }

    // fetches lyrics and animated media skipped while a track changed in the background
    fn resume_foreground_media(&mut self) {
        if !self.bg_media_pending {
            return;
        }
        let Some(song) = self.current.clone() else {
            self.bg_media_pending = false;
            return;
        };
        if matches!(self.lyrics, LyricsState::Nothing) {
            self.lyrics = LyricsState::Finding;
            self.backend.lyrics(song.clone(), crate::backend::LyricsPick::Usual);
        }
        if self.restricted {
            // keep video deferred until the window is focused too
            return;
        }
        self.bg_media_pending = false;
        let hq = settings_prefs::canvas_high_quality(&self.settings);
        if settings_prefs::animated_covers_enabled(&self.settings) && self.canvas.as_ref().is_none_or(|c| c.song_id() != song.id) {
            self.backend.canvas(song.clone(), hq);
        }
        if settings_prefs::yt_video_enabled(&self.settings) && self.yt_video.as_ref().is_none_or(|v| v.song_id() != song.id) {
            self.backend.video_stream(song, hq);
        }
    }

    // the video again from where the song is, in whatever shape the player shows it now
    pub(crate) fn restart_video(&mut self) {
        // the old one is let go on the next frame, once it isn't for the playing song any more
        if let Some(old) = self.yt_video.as_mut() {
            old.forget_song();
        }
        if let Some(song) = self.current.clone().filter(|_| settings_prefs::yt_video_enabled(&self.settings)) {
            self.backend.video_stream(song, settings_prefs::canvas_high_quality(&self.settings));
        }
    }

    // whether hidden window ticks are needed at all, only while there's a song or timer to look after
    pub fn needs_background(&self) -> bool {
        self.current.is_some() || self.play.want_now.is_some() || self.sleep_timer.is_running() || self.ready.at_work()
    }

    // how long the event loop can sleep before the next frame, zero for live animations, a timer for slow ticks, none when idle
    pub fn next_wakeup(&self, ui: &Ui, _viewport_h: f32, time: f32) -> Option<Duration> {
        if self.restricted {
            // while unfocused with background restriction on, skip decorative animations and tick slowly only when playing
            if self.playing() || self.sleep_timer.is_running() || self.toast.is_some() {
                return Some(Duration::from_secs(1));
            }
            return None;
        }
        let closing_page = self.route_progress.is_none() && (self.closing_route.is_some() || (self.closing_artist.is_some() && self.route.is_none()));
        if self.share.is_some() || self.onboarding.active() || !self.pending_images.is_empty() || self.full_progress.is_some() || closing_page {
            return Some(Duration::ZERO);
        }
        if self.buffering() {
            return Some(Duration::ZERO);
        }
        let synced_lyrics = matches!(self.shown_lyrics(), LyricsState::Found(f) if f.is_synced);
        // the phone's player only moves its lyrics while they're the view showing
        let lyrics_shown = !self.queue_open && (!self.phone || self.lyrics_open);
        if self.full_open {
            if self.playing() && self.along.mode.is_some() && along::moves(self) {
                return Some(Duration::ZERO);
            }
            if self.playing() && lyrics_shown && synced_lyrics {
                return Some(Duration::ZERO);
            }
        } else if self.playing() && self.pane == Some(PaneTab::Lyrics) && synced_lyrics {
            return Some(Duration::ZERO);
        }
        let mut soonest: Option<Duration> = None;
        let mut push = |d: Duration| {
            soonest = Some(match soonest {
                Some(cur) => cur.min(d),
                None => d,
            });
        };
        if self.full_open {
            if self.theme.has_animation() && settings_prefs::animations_enabled(&self.settings) {
                push(Duration::from_millis(33));
            }
            if let Some(at) = self.wake_by {
                push(Duration::from_secs_f32((at - time).max(0.0)));
            }
            if let Some(left) = player::controls_hide_in(self, time) {
                push(Duration::from_secs_f32(left.max(0.05)));
            }
        }
        if !self.full_open && self.tab == Tab::Home && self.route.is_none() {
            if self.theme.has_animation() && settings_prefs::animations_enabled(&self.settings) {
                push(Duration::from_millis(50));
            }
            if matches!(self.home.feed, Feed::Loading) {
                return Some(Duration::ZERO);
            }
            let scroll_y = ui.scroll_offset(id("home"));
            if self.home.hero.is_animating(scroll_y) {
                return Some(Duration::ZERO);
            }
            if let Some(secs) = self.home.hero.next_auto_turn(scroll_y, time) {
                push(Duration::from_secs_f32(secs.max(0.05)));
            }
        }
        if !self.full_open && self.tab == Tab::Local && self.local.scanning {
            push(Duration::from_millis(60));
        }
        if self.dj.on() {
            // its page moves, and anywhere else it only has to think now and then
            push(Duration::from_millis(if self.tab == Tab::Dj && !self.full_open { 100 } else { 300 }));
        }
        if self.ready.at_work() {
            push(Duration::from_secs(2));
        }
        if self.together.in_room() {
            // a room starts songs at a set moment, so this looks often enough to be on time
            push(Duration::from_millis(30));
        }
        if self.playing() {
            // a 2px progress line moves less than a pixel every 250ms, so 4hz looks identical and keeps idle gpu near zero
            push(Duration::from_millis(250));
        }
        if !self.full_open && ui.has_focus() {
            push(Duration::from_millis(500));
        }
        if self.sleep_timer.is_running() {
            push(Duration::from_millis(500));
        }
        if let Some((_, shown)) = &self.toast {
            match shown {
                Some(since) => {
                    let left = (6.05 - (time - *since)).max(0.0);
                    push(Duration::from_secs_f32(left));
                }
                None => return Some(Duration::ZERO),
            }
        }
        soonest
    }

    // true while something the screen needs is still on its way, like the feed or covers it asked for
    pub fn waiting(&self) -> bool {
        matches!(self.home.feed, Feed::Loading) || self.images.loading() > 0 || !self.pending_images.is_empty() || matches!(self.lyrics, LyricsState::Finding)
    }

    pub fn open_menu_for_current(&mut self, page: Option<&str>) {
        if let Some(song) = self.current.clone() {
            sheet::open(self, sheet::Target::Song { song, playlist: None, queued: None }, id("fp-more"), None);
        }
        sheet::show_page(self, page);
    }

    pub(super) fn shown_lyrics(&self) -> &LyricsState {
        match &self.translated_lyrics {
            Some((_, translated @ LyricsState::Found(_))) => translated,
            _ => &self.lyrics,
        }
    }

    pub fn fake_word_timing(&mut self) {
        lyrics::fake_word_timing(&mut self.lyrics);
    }

    pub fn feed_ready(&self) -> bool {
        matches!(self.home.feed, Feed::Ready(_))
    }

    pub fn set_hero(&mut self, index: usize, time: f32) {
        self.home.hero.go_to(index, time);
    }

    pub fn end_frame(&mut self, renderer: &mut Renderer) {
        self.images.end_frame(renderer);
        // picked up from the next frame, so a change in settings shows right away
        renderer.blur_quality = settings_prefs::blur_quality(&self.settings);
    }

    // what pill.rs and pane.rs ask for covers through
    pub(crate) fn covers(&mut self, scale: f32) -> Covers<'_> {
        Covers::new(&mut self.images, &self.backend, scale)
    }

    // opens an album or playlist page over the current tab, morphing smoothly out of the clicked card's rect
    pub fn open(&mut self, opened: Opened, from: Option<Rect>) {
        self.backend.collection(opened.id.clone());
        self.closing_route = None;
        self.route_from = from;
        self.route = Some(CollectionPage::new(opened));
    }

    // an artist's page over whatever tab is showing, and an album page open on top of it goes away first
    pub(crate) fn open_artist(&mut self, id: String, name: String, from: Option<Rect>) {
        if id.trim().is_empty() {
            self.toast("This artist doesn't have a page on YouTube Music.".into());
            return;
        }
        self.close_route();
        self.full_open = false;
        self.backend.artist(&id);
        if !name.trim().is_empty() {
            self.backend.artist_editorial(&id, &name);
        }
        self.closing_artist = None;
        self.artist_from = from;
        self.artist = Some(ArtistView::new(id, name));
    }

    pub(crate) fn close_artist(&mut self) {
        if let Some(view) = self.artist.take() {
            self.closing_artist = Some(view);
        }
    }

    // what someone asked for on a page, a song to play, an album to open, an artist or a song's menu
    fn follow(&mut self, picks: Picks, ui: &Ui, from: Option<Rect>) {
        if let Some(song) = picks.picked {
            self.pick(song);
        }
        if let Some(opened) = picks.opened {
            self.open(opened, from);
        }
        if let Some((id, name)) = picks.artist {
            self.open_artist(id, name, from);
        }
        if let Some((browse_id, params, title)) = picks.category {
            self.open_category(browse_id, params, title);
        }
        if let Some(item) = picks.menu {
            sheet::open_item(self, item, id("pointer-menu"), ui.input.pointer);
        }
    }

    pub fn close_route(&mut self) {
        if let Some(page) = self.route.take() {
            self.closing_route = Some(page);
        }
    }

    // the first album or playlist on the home page, for snapshots of that page
    pub fn open_first(&mut self) -> bool {
        let Feed::Ready(page) = &self.home.feed else { return false };
        let first = page.sections.iter().flat_map(|s| s.items.iter()).find_map(crate::pages::opens);
        match first {
            Some(opened) => {
                self.open(opened, None);
                true
            }
            None => false,
        }
    }

    // plays the open album or playlist from its first song, for snapshots when the home page has no songs of its own
    pub fn play_route(&mut self) -> bool {
        let songs = self.route.as_ref().map(|r| r.songs().to_vec()).unwrap_or_default();
        if songs.is_empty() {
            return false;
        }
        self.play_list(songs, 0);
        true
    }

    // a genre row's header on home opens that genre the way its tile in search does
    fn open_category(&mut self, browse_id: String, params: Option<String>, title: String) {
        self.tab = Tab::Search;
        self.close_route();
        self.close_artist();
        self.backend.category(&browse_id, params.as_deref());
        self.search.category = Some(crate::pages::search::Category { title, browse_id, items: None });
    }

    pub fn route_waiting(&self) -> bool {
        self.route.as_ref().is_some_and(|r| r.loaded.is_none()) || self.artist.as_ref().is_some_and(|a| a.loaded.is_none()) || self.search.loading
    }

    // snapshots only, types a search so the results page can be looked at
    // one of the library's playlists opened on its page, for snapshots
    pub fn snapshot_open_playlist(&mut self, id: &str) {
        let title = self.library.snapshot().and_then(|s| s.playlists.iter().chain(&s.device_playlists).find(|p| p.id == id).map(|p| p.name.clone())).unwrap_or_default();
        self.open(crate::pages::Opened { id: CollectionId::Playlist(id.to_string()), title, cover: None }, None);
        self.route_progress = Some(1.0);
    }

    // the library on one of its tabs, for snapshots
    pub fn snapshot_library_filter(&mut self, filter: usize) {
        let _ = self.library.handle(LibraryAction::Filter(filter), &self.backend);
    }

    pub fn snapshot_search(&mut self, query: &str) {
        self.tab = Tab::Search;
        self.search.query = query.to_string();
        self.search.loading = true;
        self.backend.search(query, None, self.settings.hide_explicit);
    }

    // snapshots only, plays the first song the search found
    pub fn snapshot_play_result(&mut self) -> bool {
        let found = match &self.search.results {
            Some(Ok(r)) => r.top.iter().chain(r.sections.iter().flat_map(|s| s.items.iter())).find_map(|i| match i {
                mochy_core::youtube::models::YTItem::Song(s) => Some(s.clone()),
                _ => None,
            }),
            _ => None,
        };
        found.map(|song| self.pick(song)).is_some()
    }

    // snapshots only, made up content from a file, so every page can be looked at with no internet
    pub fn snapshot_sample(&mut self, path: &str, page: Option<&str>) {
        let read = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        let Some(mut all) = read else { return eprintln!("couldn't read {path}") };
        let mut take = |key: &str| all.get_mut(key).map(serde_json::Value::take).unwrap_or_default();
        self.home.set_feed(serde_json::from_value(take("home")).map_or(Feed::Failed, Feed::Ready));
        self.search.moods = Some(serde_json::from_value(take("moods")).map_err(|e| e.to_string()));
        let songs: Vec<SongItem> = serde_json::from_value(take("songs")).unwrap_or_default();
        let cover = songs.first().map(|s| s.thumbnail.clone());
        match page {
            Some(kind @ ("album" | "playlist")) => {
                let id = if kind == "album" { CollectionId::Album("sample".into()) } else { CollectionId::Playlist("sample".into()) };
                let (title, subtitle) = if kind == "album" { ("Puddle Maps", "Mira Salt • 2025") } else { ("Friday night", "8 songs") };
                self.route = Some(CollectionPage::new(Opened { id, title: title.into(), cover: cover.clone() }));
                self.route_progress = Some(1.0);
                if let Some(page) = self.route.as_mut() {
                    page.loaded = Some(Ok(crate::backend::Collection { title: title.into(), subtitle: subtitle.into(), cover, songs, continuation: None }));
                }
            }
            Some("artist") => {
                let mut view = ArtistView::new("sample".into(), "Mira Salt".into());
                view.loaded = Some(serde_json::from_value(take("artist")).map(|page| crate::backend::ArtistData { page, apple: None }).map_err(|e| e.to_string()));
                self.artist = Some(view);
                self.route_progress = Some(1.0);
            }
            Some("results") => {
                self.tab = Tab::Search;
                self.search.query = "rain".into();
                let found: mochy_core::youtube::models::SearchSummary = serde_json::from_value(take("search")).expect("sample search");
                self.search.accept("rain".into(), None, Ok(crate::backend::SearchOutcome { top: found.top, sections: found.sections, ..Default::default() }));
            }
            _ => {}
        }
    }

    // snapshots only, plays the songs in the local music folders once they've been read
    pub fn snapshot_play_local(&mut self) -> bool {
        let songs: Vec<SongItem> = self.local.tracks.iter().map(|track| track.song()).collect();
        let found = !songs.is_empty();
        if found {
            self.play_list(songs, 0);
        }
        found
    }

    // snapshots only, shows the player in one of its looks
    pub fn snapshot_style(&mut self, key: &str) {
        if let Some((style, ..)) = player_styles::STYLES.iter().find(|s| s.1 == key) {
            player_styles::pick(self, *style);
        }
    }

    // snapshots only, opens the first artist the search found
    pub fn snapshot_open_artist(&mut self) -> bool {
        let found = match &self.search.results {
            Some(Ok(r)) => r.top.iter().chain(r.sections.iter().flat_map(|s| s.items.iter())).find_map(|i| match i {
                mochy_core::youtube::models::YTItem::Artist(a) => Some((a.id.clone(), a.title.clone())),
                _ => None,
            }),
            _ => None,
        };
        match found {
            Some((id, name)) => {
                self.open_artist(id, name, None);
                self.route_progress = Some(1.0);
                true
            }
            None => false,
        }
    }

    pub fn frame(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, time: f32) {
        let m = Metrics::new(scene.width(), scene.height(), self.phone, self.insets);
        self.tick_playback(time);
        self.tick_clock(time);
        self.handle_clicks(ui);
        if let Some(action) = alert::clicked(self, ui) {
            self.alert_action(action);
        }
        ui.calm = !settings_prefs::animations_enabled(&self.settings);
        // the pages' names, the page, and the player beside it, with only thin lines between them
        let side = m.beside.then(|| Rect::new(m.width - now::SIDE_W, 0.0, now::SIDE_W, m.height));
        let foot = if m.phone || m.beside || self.current.is_none() { 0.0 } else { phone::MINI_H + 12.0 };
        let main = if m.phone {
            Rect::new(0.0, 0.0, m.width, m.height)
        } else {
            Rect::from_edges(rail::WIDTH, 0.0, side.map_or(m.width, |r| r.x), m.height - foot)
        };
        let full = ui.flag(id("full-player"), self.full_open, if self.full_open { player::OPEN_SECS } else { player::CLOSE_SECS });
        let full = self.full_progress.unwrap_or(full);
        // a font of someone's own goes everywhere, and a module's font only where they haven't picked one
        match settings_prefs::own_font(&self.settings) {
            Some(font) => text.set_module_fonts(&[font], true),
            None => self.theme.apply_fonts(text, full > 0.5),
        }
        self.theme.tick(time, self.current.as_ref().map(|song| song.id.as_str()), full > 0.001, self.playing(), self.current_liked());
        self.wake_by = None;
        sheet::follow_pull(self, ui);
        // the moth beats beside the page too, and the dj's records with it
        let beats = full > 0.001 || side.is_some() || self.strings_open() || (self.tab == Tab::Dj && self.dj.on());
        self.player.measure_theme_audio(beats && settings_prefs::animations_enabled(&self.settings));

        self.look = moth::wear(self, ui);
        scene.look = self.look;
        scene.background = scene.look.map_or(BG, |look| look.deep);
        if !self.onboarding.covers_app() {
            // once the player covers everything, nothing under it is drawn at all
            if m.phone {
                if full < 0.999 || now::pulled(ui) > 0.0 {
                    self.room(ui, scene, &m);
                    self.phone_page(ui, scene, text, main, &m, time);
                }
            } else if full < 0.999 {
                self.room(ui, scene, &m);
                // the dj's page has the whole window in the middle of a set
                let dj_live = self.tab == Tab::Dj && self.dj.on() && !self.settings_ui.open;
                scene.push_clip(if dj_live { Rect::from_edges(main.x, main.y, m.width, main.bottom()) } else { main }, 0.0);
                module_theme::home(self, scene, main, time);
                self.page(ui, scene, text, main, PAGE_PAD_X, side, &m, time);
                settings::draw(self, ui, scene, text, main);
                scene.pop_clip();
                rail::draw(self, ui, scene, text, Rect::new(0.0, 0.0, rail::WIDTH, m.height));
                match side {
                    Some(_) if dj_live => {}
                    Some(side) => {
                        now::side(self, ui, scene, text, side);
                        self.pill_rect = Some(side);
                    }
                    None if foot > 0.0 => {
                        let strip = Rect::new(main.x + PAGE_PAD_X, main.bottom(), main.w - PAGE_PAD_X * 2.0, phone::MINI_H + 5.0);
                        phone::strip(self, ui, scene, text, strip);
                        self.pill_rect = Some(strip);
                    }
                    None => {}
                }
            }
            if full > 0.001 {
                let from = self.pill_rect.unwrap_or(Rect::new(m.width * 0.5, m.height, 1.0, 1.0));
                player::draw(self, ui, scene, text, m.width, m.height, full, from, time);
            }
            sheet::draw(self, ui, scene, text, m.width, m.height, scene.scale());
            bits::draw(self, ui, scene, text, m.width, m.height);
            playlist_form::draw(self, ui, scene, text, m.width, m.height, scene.scale());
            marks::draw(self, ui, scene, text, m.width, m.height);
            together::draw(self, ui, scene, text, m.width, m.height);
            dj_page::how(self, ui, scene, text, m.width, m.height);
            ear::draw(self, ui, scene, text, m.width, m.height);
            lyrics_menu::draw(self, ui, scene, text, m.width, m.height);
            remote::draw(self, ui, scene, text);
        }
        // the listening story has pictures and colours of its own
        scene.look = None;
        stats::story(self, ui, scene, text, m.width, m.height);
        scene.look = self.look;
        onboarding::draw(self, ui, scene, text, m.width, m.height, time);
        // over the welcome screens too, since those open it
        import_sheet::draw(self, ui, scene, text, m.width, m.height, scene.scale());
        alert::draw(self, ui, scene, text, m.width, m.height);
        toast::draw(self, ui, scene, text, Rect::new(0.0, 0.0, m.width, m.height), m.safe_top.max(6.0) + 10.0, time);
        profiles::draw_gate(self, ui, scene, text, m.width, m.height);
        window_controls::draw(self, ui, scene, text, m.width);
        self.push_player_mirror(false);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.sync_mpris();
        #[cfg(any(target_os = "linux", windows))]
        self.sync_tray();
        #[cfg(any(windows, target_os = "ios"))]
        self.sync_smtc();
    }

    // the dark the app sits in, with the song's light falling into it from somewhere else on every page
    fn room(&self, ui: &mut Ui, scene: &mut Scene, m: &Metrics) {
        const LIGHTS: [(f32, f32); 5] = [(0.72, 0.3), (0.2, 0.05), (0.5, 0.34), (0.9, 0.02), (0.15, 0.3)];
        let (x, y) = if self.route.is_some() || self.artist.is_some() || self.settings_ui.open { (0.8, 0.0) } else { LIGHTS[rail::place(self)] };
        let dur = if settings_prefs::animations_enabled(&self.settings) { 1.1 } else { 0.0 };
        let (x, y) = (ui.anim(id("light-x"), x, dur, Curve::Ios), ui.anim(id("light-y"), y, dur, Curve::Ios));
        let reach = if m.phone { 560.0 } else { 720.0 };
        moth::room(scene, Rect::new(0.0, 0.0, m.width, m.height), &moth::colours(scene), (x * m.width, y * m.height), (reach, reach));
    }

    // the iphone's page with settings over it when they're open, and the playing song and the tabs along the foot of both
    fn phone_page(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, main: Rect, m: &Metrics, time: f32) {
        ui.set_floating_foot(Some(phone::foot_top(self, m)));
        if !self.settings_ui.phone_covers {
            self.page(ui, scene, text, main, phone::GUTTER, None, m, time);
        }
        settings::draw(self, ui, scene, text, main);
        ui.set_floating_foot(None);
        phone::draw(self, ui, scene, text, m);
    }

    // keyboard shortcuts, true when one was used
    pub fn shortcut(&mut self, key: &str, cmd: bool, alt: bool) -> bool {
        // nothing behind the who's listening screen answers the keyboard until someone's picked
        if self.profiles.gate {
            return false;
        }
        match (key, cmd, alt) {
            (",", true, false) => {
                if self.settings_ui.open {
                    self.settings_ui.close(&self.backend);
                } else {
                    self.open_settings(None, None);
                }
            }
            ("1", true, false) => self.tab = Tab::Home,
            ("2", true, false) => self.tab = Tab::Local,
            ("3", true, false) => self.tab = Tab::Library,
            ("f", true, false) => {
                self.tab = Tab::Search;
                self.focus_search = true;
                self.close_route();
                self.close_artist();
            }
            ("l", true, false) => self.toggle_pane(PaneTab::Lyrics),
            (" ", false, false) => self.toggle_play(),
            ("right", true, false) => self.next(),
            ("left", true, false) => self.previous(),
            ("p", true, false) => self.full_open = !self.full_open && self.current.is_some(),
            ("media_play_pause", false, false) => self.toggle_play(),
            ("media_play", false, false) => self.resume_or_retry(),
            ("media_pause", false, false) => self.pause_playback(),
            ("media_stop", false, false) => self.stop_playback(),
            ("media_next", false, false) => self.next(),
            ("media_prev", false, false) => self.previous(),
            ("escape", false, false) => return self.step_back(),
            _ => return false,
        }
        true
    }

    // escape, the mouse's back button and a two finger swipe right step back one layer at a time through settings, a menu, the remote, the queue, the player, then an open page
    fn step_back(&mut self) -> bool {
        if self.stats.story.take().is_some() {
            return true;
        }
        if self.onboarding.open {
            onboarding::step_back(self, self.clock_at);
        } else if self.settings_ui.open && self.phone && self.settings_ui.phone_page {
            self.settings_ui.phone_page = false;
        } else if self.settings_ui.open {
            self.settings_ui.close(&self.backend);
        } else if self.together.is_open() {
            self.together.close();
        } else if self.ear != ear::Ear::Shut {
            self.ear = ear::Ear::Shut;
        } else if self.bits_ui.is_open() {
            self.bits_ui.close();
        } else if self.song_form.is_open() {
            self.song_form.close();
        } else if self.playlist_form.is_open() {
            self.playlist_form.close();
        } else if self.import_sheet.is_open() {
            self.import_sheet.back();
        } else if self.sheet.step_back() {
        } else if self.lyrics_menu.is_some() {
            self.lyrics_menu = None;
        } else if self.along.mode.is_some() {
            along::close(self);
        } else if self.queue_open {
            self.queue_open = false;
        } else if self.full_open && self.lyrics_open && self.phone {
            self.lyrics_open = false;
        } else if self.fullscreen {
            self.window_request = Some(WindowRequest::ExitFullscreen);
        } else if self.full_open {
            self.full_open = false;
        } else if self.route.is_some() {
            self.close_route();
        } else if self.artist.is_some() {
            self.close_artist();
        } else if self.search.category.is_some() && self.tab == Tab::Search {
            self.search.category = None;
        } else if self.tab == Tab::Dj && !self.dj.on() && self.asks_back() {
        } else if self.tab == Tab::Local && self.local.step_back() {
        } else if self.tab == Tab::Downloads {
            self.tab = Tab::Library;
        } else if self.tab == Tab::Stats {
            self.tab = Tab::Library;
        } else if self.library.picker_open() {
            self.library.close_picker();
        } else {
            return false;
        }
        true
    }

    // the line of lyrics being sung, for a picture of it
    pub(super) fn sung_words(&self) -> Option<String> {
        lyrics::sung_and_next(self.shown_lyrics(), self.lyrics_clock()).0
    }

    // the stats page for a snapshot, with a page of the recap over it when one's asked for
    pub fn open_story(&mut self, page: Option<usize>) {
        self.show_stats();
        self.stats.story = page.map(|at| (at, 0.7));
    }

    pub(super) fn show_stats(&mut self) {
        self.tab = Tab::Stats;
        self.close_route();
        self.close_artist();
        self.stats.ask(&self.backend);
    }

    pub(super) fn show_downloads(&mut self) {
        self.tab = Tab::Downloads;
        self.full_open = false;
        self.close_route();
        self.close_artist();
    }

    pub(crate) fn play_first_download(&mut self) -> bool {
        let songs: Vec<_> = self.backend.downloads.rows().iter().filter_map(crate::downloads::offline_song).collect();
        if songs.is_empty() {
            return false;
        }
        self.play_list_local(songs, 0);
        true
    }

    // the phone's full player with its cover in view, which a finger carries about instead of scrolling
    pub(crate) fn cover_showing(&self) -> bool {
        self.phone && self.full_open && !self.lyrics_open && !self.queue_open && self.along.mode.is_none()
    }

    fn handle_clicks(&mut self, ui: &mut Ui) {
        let dragged = rail::dragged_destination(self, ui);
        let nav = |ui: &Ui, name| dragged == Some(id(name)) || ui.clicked(id(name));
        // a finger going sideways over the moth throws its cover, it doesn't close the player
        if ui.went_back() && !(self.cover_showing() && moth::on(self)) {
            self.step_back();
        }
        if nav(ui, "nav-home") {
            self.tab = Tab::Home;
            self.close_route();
            self.close_artist();
        }
        if nav(ui, "nav-library") || ui.clicked(id("home-offline-library")) {
            self.tab = Tab::Library;
            self.close_route();
            self.close_artist();
        }
        if nav(ui, "nav-dj") {
            self.show_dj();
        }
        if nav(ui, "nav-stats") {
            self.show_stats();
        }
        if ui.clicked(id("home-offline-local")) || ui.clicked(id("library-local")) {
            self.tab = Tab::Local;
            self.close_route();
            self.close_artist();
            self.backend.local_tracks();
        }
        if ui.clicked(id("library-downloads")) || ui.clicked(id("home-offline-downloads")) {
            self.show_downloads();
        }
        if nav(ui, "nav-search") {
            self.tab = Tab::Search;
            self.focus_search = true;
            self.close_route();
            self.close_artist();
        }
        if ui.clicked(id("fp-close")) {
            self.full_open = false;
            self.queue_open = false;
            self.sheet.close();
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        for (kind, name) in [(mini::Kind::Player, "pill-mini"), (mini::Kind::Lyrics, "pill-float")] {
            if ui.clicked(id(name)) {
                self.mini.toggle(kind);
            }
        }
        if ui.clicked(id("fp-fullscreen")) {
            self.window_request = Some(WindowRequest::ToggleFullscreen);
        }
        if ui.clicked(id("fp-play")) {
            self.toggle_play();
        }
        if ui.clicked(id("fp-prev")) {
            self.previous();
        }
        if ui.clicked(id("fp-next")) {
            self.next();
        }
        if ui.clicked(id("fp-shuffle")) {
            self.set_shuffle(!self.shuffle);
            self.push_player_mirror(true);
        }
        if ui.clicked(id("fp-repeat")) {
            self.toggle_repeat();
        }
        if ui.clicked(id("theme-fp-like")) {
            self.toggle_like();
        }
        let by = ui.nudged(id("fp-seek"));
        if by != 0.0 {
            self.seek((self.position() + 5.0 * by as f64).max(0.0));
        }
        if ui.released_from(id("fp-seek")) {
            if let Some(at) = ui.scrub_fraction(id("fp-seek")) {
                self.seek(f64::from(at) * self.duration());
            }
        }
        sheet::clicks(self, ui);
        lyrics_menu::clicks(self, ui);
        window_controls::clicks(self, ui);
        now::clicks(self, ui);
        phone::clicks(self, ui);
        if ui.clicked(id("fpq-shuffle")) {
            self.set_shuffle(!self.shuffle);
        }
        if ui.clicked(id("fpq-repeat")) {
            self.toggle_repeat();
        }
        if let Some(i) = (0..self.queue.len()).find(|i| ui.clicked(id_at("fpq-row", *i))) {
            self.play_queued(i);
        }
        if ui.clicked(id("open-settings")) {
            self.open_settings(None, None);
            self.settings_ui.phone_page = false;
        }
        if ui.clicked(id("tab-back")) {
            self.tab = Tab::Library;
        }
        if ui.clicked(id("library-together")) {
            self.show_together();
        }
        if ui.clicked(id("home-dj")) || ui.clicked(id("now-dj")) {
            self.show_dj();
        }
        if ui.clicked(id("home-profile")) {
            self.open_settings(Some("profiles"), None);
        }
        // a throw ends on the cover as well, and isn't a press
        let pressed = ui.clicked(id("moth-cover")) && !self.phone && !self.full_open && !moth::moving(self);
        if (pressed || ui.clicked(id("pill-expand"))) && self.current.is_some() {
            self.full_open = true;
        }
        if ui.clicked(id("pane-tab-queue")) {
            self.toggle_pane(PaneTab::Queue);
        }
        if ui.clicked(id("pane-tab-lyrics")) {
            self.toggle_pane(PaneTab::Lyrics);
        }
        if ui.clicked(id("home-retry")) {
            self.home.set_feed(Feed::Loading);
            self.backend.home();
        }
    }

    fn toggle_pane(&mut self, tab: PaneTab) {
        self.pane = if self.pane == Some(tab) { None } else { Some(tab) };
    }

    #[allow(clippy::too_many_arguments)]
    fn page(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, main: Rect, content_x: f32, side: Option<Rect>, m: &Metrics, time: f32) {
        // close on back click before reading the route or artist flags so the closing transition starts on this frame
        if self.route.is_some() && ui.clicked(id("collection-back")) {
            self.close_route();
        } else if self.closing_route.is_none() && self.route.is_none() && self.artist.is_some() && ui.clicked(id("artist-back")) {
            self.close_artist();
        }
        let page_state = (self.route.is_some(), self.artist.is_some(), self.search.category.is_some());

        let anim = settings_prefs::animations_enabled(&self.settings);
        let dur = if !anim {
            0.0
        } else if self.route.is_some() {
            0.54
        } else {
            0.40
        };
        let route_open = self.route_progress.unwrap_or_else(|| ui.flag(id("route-open"), self.route.is_some(), dur));
        if route_open <= 0.001 {
            self.closing_route = None;
        }
        let has_route_layer = route_open > 0.001 && (self.route.is_some() || self.closing_route.is_some());

        // draw the underlying tab whenever no collection page covers it (or while the card morph is mid-flight)
        if !has_route_layer || route_open < 0.999 {
            let under_moving = has_route_layer && route_open < 0.999;
            if under_moving {
                let s = 1.0 - 0.024 * route_open;
                scene.push_transform(s, (main.x + main.w * 0.5, main.y + main.h * 0.5), (0.0, 0.0));
            }
            self.base_page(ui, scene, text, main, content_x, side, m, time);
            if under_moving {
                scene.pop_transform();
                scene.fill(main, 0.0, Color::BLACK.with_alpha(0.55 * route_open));
            }
        }

        if has_route_layer {
            let moving = route_open < 0.999;
            if moving {
                let fallback = Rect::new(main.x + main.w * 0.5 - 90.0, main.y + main.h * 0.5 - 90.0, 180.0, 180.0);
                let from = self.route_from.unwrap_or(fallback);
                let lerp = |a: f32, b: f32| a + (b - a) * route_open;
                let rect = Rect::new(lerp(from.x, main.x), lerp(from.y, main.y), lerp(from.w, main.w), lerp(from.h, main.h));
                let radius = 16.0 * (1.0 - route_open) + 28.0 * (std::f32::consts::PI * route_open).sin();
                let scale = (rect.w / main.w.max(1.0)).max(rect.h / main.h.max(1.0));
                let offset = (rect.x + (rect.w - main.w * scale) * 0.5, rect.y + (rect.h - main.h * scale) * 0.5);
                scene.push_clip(rect, radius);
                scene.push_transform(scale, (0.0, 0.0), offset);
                scene.push_opacity((route_open * 2.8).min(1.0));
            }
            self.collection_page(ui, scene, text, main, content_x, m);
            if moving {
                scene.pop_opacity();
                scene.pop_transform();
                scene.pop_clip();
            }
        }

        // keep redrawing if drawing a page opened or closed a layer after its flag was read
        if (self.route.is_some(), self.artist.is_some(), self.search.category.is_some()) != page_state {
            ui.keep_moving();
        }
    }

    // the tab, or an artist's page grown over it from the card that opened it
    #[allow(clippy::too_many_arguments)]
    fn base_page(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, main: Rect, content_x: f32, side: Option<Rect>, m: &Metrics, time: f32) {
        let anim = settings_prefs::animations_enabled(&self.settings);
        let dur = if !anim { 0.0 } else if self.artist.is_some() { 0.54 } else { 0.40 };
        let open = self.route_progress.filter(|_| self.artist.is_some()).unwrap_or_else(|| ui.flag(id("artist-open"), self.artist.is_some(), dur));
        if open <= 0.001 {
            self.closing_artist = None;
        }
        let layer = open > 0.001 && (self.artist.is_some() || self.closing_artist.is_some());
        if !layer || open < 0.999 {
            let moving = layer;
            if moving {
                scene.push_transform(1.0 - 0.024 * open, (main.x + main.w * 0.5, main.y + main.h * 0.5), (0.0, 0.0));
            }
            self.tab_page(ui, scene, text, main, content_x, side, m, time);
            if moving {
                scene.pop_transform();
                scene.fill(main, 0.0, Color::BLACK.with_alpha(0.55 * open));
            }
        }
        if !layer {
            return;
        }
        let moving = open < 0.999;
        if moving {
            let fallback = Rect::new(main.x + main.w * 0.5 - 90.0, main.y + main.h * 0.5 - 90.0, 180.0, 180.0);
            let from = self.artist_from.unwrap_or(fallback);
            let lerp = |a: f32, b: f32| a + (b - a) * open;
            let rect = Rect::new(lerp(from.x, main.x), lerp(from.y, main.y), lerp(from.w, main.w), lerp(from.h, main.h));
            let radius = from.w.min(from.h) * 0.5 * (1.0 - open) + 28.0 * (std::f32::consts::PI * open).sin();
            let scale = (rect.w / main.w.max(1.0)).max(rect.h / main.h.max(1.0));
            let offset = (rect.x + (rect.w - main.w * scale) * 0.5, rect.y + (rect.h - main.h * scale) * 0.5);
            scene.push_clip(rect, radius);
            scene.push_transform(scale, (0.0, 0.0), offset);
            scene.push_opacity((open * 2.8).min(1.0));
        }
        self.artist_page(ui, scene, text, main, content_x, m);
        if moving {
            scene.pop_opacity();
            scene.pop_transform();
            scene.pop_clip();
        }
    }

    // a page opened over another one brings the same room with it
    fn cover_page(&self, scene: &mut Scene, main: Rect, m: &Metrics) {
        let reach = if m.phone { 560.0 } else { 720.0 };
        moth::room(scene, main, &moth::colours(scene), (main.x + main.w * 0.8, main.y), (reach, reach));
    }

    fn page_frame(&self, main: Rect, content_x: f32, m: &Metrics) -> Frame {
        let top = if m.phone { m.safe_top + 14.0 } else { 38.0 };
        let bottom = if m.phone { 132.0 } else { 36.0 };
        Frame { content_x, gutter: m.gutter, width: main.w, top, bottom }
    }

    fn artist_page(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, main: Rect, content_x: f32, m: &Metrics) {
        let scale = scene.scale();
        let closing = self.artist.is_none();
        let Some(view) = (if closing { self.closing_artist.take() } else { self.artist.take() }) else { return };
        self.cover_page(scene, main, m);
        let live = self.artist_canvas_image;
        self.artist_banner_visible = ui.scroll_offset(view.rows()) < ArtistView::hero_height(main.h);
        let fade_id = sub(id("artist-canvas-fade"), id(&view.id));
        let fade = ui.flag(fade_id, live.is_some(), if settings_prefs::animations_enabled(&self.settings) { 0.6 } else { 0.0 });
        let clicked_rect = ui.clicked_rect();
        let frame = self.page_frame(main, content_x, m);
        let (action, picks) = {
            let mut covers = Covers::new(&mut self.images, &self.backend, scale);
            let (el, action) = view.view(ui, &mut covers, &frame, main, live, fade);
            ui.render(scene, text, el, main);
            (action, covers.take())
        };
        let songs = view.songs();
        let reload = view.id.clone();
        if closing {
            self.closing_artist = Some(view);
            return;
        }
        self.artist = Some(view);
        match action {
            ArtistAction::None => {}
            ArtistAction::Back => self.close_artist(),
            ArtistAction::Retry => {
                if let Some(a) = self.artist.as_mut() {
                    a.loaded = None;
                }
                self.backend.artist(&reload);
            }
            ArtistAction::Play(list, shuffle) => {
                if list.is_empty() {
                    self.toast("There aren't any songs to play here yet.".into());
                } else {
                    self.play_list(list, 0);
                    if shuffle {
                        self.set_shuffle(true);
                    }
                }
            }
            ArtistAction::Radio => match songs.first().cloned() {
                Some(first) => self.pick(first),
                None => self.toast("There aren't any songs to start a radio from yet.".into()),
            },
            ArtistAction::Open(item) => {
                if let Some(opened) = crate::pages::opens(&item) {
                    self.open(opened, clicked_rect);
                }
            }
        }
        self.follow(picks, ui, clicked_rect);
    }

    // a search made it to a result, so the words are worth keeping in the history
    fn remember_search(&mut self) {
        let q = self.search.query.trim().to_string();
        if q.is_empty() || mochy_core::youtube::search::parse_youtube_url(&q).is_some() {
            return;
        }
        self.settings.recent_searches.retain(|s| !s.eq_ignore_ascii_case(&q));
        self.settings.recent_searches.insert(0, q);
        self.settings.recent_searches.truncate(20);
        self.backend.update_settings(self.settings.clone());
    }

    #[allow(clippy::too_many_arguments)]
    fn tab_page(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, main: Rect, content_x: f32, side: Option<Rect>, m: &Metrics, time: f32) {
        let scale = scene.scale();
        let frame = self.page_frame(main, content_x, m);
        let clicked_rect = ui.clicked_rect().or_else(|| ui.input.pointer.map(|(x, y)| Rect::new(x - 84.0, y - 84.0, 168.0, 168.0)));
        match self.tab {
            Tab::Home => {
                if module_pages::home(self, ui, scene, text, main, content_x, m.gutter) {
                    return;
                }
                let playing = self.playing();
                match self.home.update_hero(ui, self.current.as_ref(), playing, time) {
                    HeroAction::Play(song) => self.pick(song),
                    HeroAction::TogglePlay => self.toggle_play(),
                    HeroAction::Open(opened) => self.open(opened, clicked_rect),
                    HeroAction::None => {}
                }
                let face = profiles::face(self, 36.0);
                let playing = self.playing();
                let mut covers = Covers::new(&mut self.images, &self.backend, scale);
                let view = self.home.view(ui, &mut covers, &frame, main.h, self.current.as_ref(), playing, time, face);
                ui.render(scene, text, view, main);
                let picks = covers.take();
                self.follow(picks, ui, clicked_rect);
            }
            Tab::Library => {
                let mut covers = Covers::new(&mut self.images, &self.backend, scale);
                let playing = self.current.as_ref().map(|s| s.id.as_str());
                let (view, action) = self.library.view(ui, &mut covers, &frame, &self.bits, playing);
                ui.render(scene, text, view, main);
                let picks = covers.take();
                match action {
                    LibraryAction::Play(songs, i) => self.play_list(songs, i),
                    LibraryAction::Menu(item) => sheet::open_item(self, item, id("pointer-menu"), ui.input.pointer),
                    LibraryAction::NewPlaylist => playlist_form::open_new(self, Vec::new()),
                    LibraryAction::Import => import_sheet::open(self),
                    LibraryAction::PlayBits(i) => self.play_bits(i),
                    LibraryAction::ForgetBit(i) => self.forget_bit(i),
                    other => {
                        if let Some(opened) = self.library.handle(other, &self.backend) {
                            self.open(opened, clicked_rect);
                        }
                    }
                }
                self.follow(picks, ui, clicked_rect);
            }
            Tab::Dj => dj_page::draw(self, ui, scene, text, main, side, m),
            Tab::Stats => {
                let width = frame.width - frame.content_x - frame.gutter;
                let view = stats::page(self, ui, scale, (frame.top, frame.gutter, frame.bottom, frame.content_x), width);
                ui.render(scene, text, view, main);
            }
            Tab::Local => {
                let folders = self.settings.shared_folders.clone();
                let files = self.settings.local_files.clone();
                let playing_id = self.current.as_ref().map(|s| s.id.clone());
                let (action, picks) = {
                    let mut covers = Covers::new(&mut self.images, &self.backend, scale);
                    let (view, action) = self.local.view(ui, &mut covers, &frame, &folders, &files, playing_id.as_deref());
                    ui.render(scene, text, view, main);
                    (action, covers.take())
                };
                match action {
                    LocalAction::None => {}
                    LocalAction::Play(songs, i) => self.play_list(songs, i),
                    LocalAction::Shuffle(songs) => {
                        self.play_list(songs, 0);
                        self.set_shuffle(true);
                    }
                    LocalAction::Dj(songs) => self.dj_with(songs),
                    LocalAction::Menu(item) => sheet::open_item(self, item, id("pointer-menu"), ui.input.pointer),
                    LocalAction::AddFolder => self.backend.pick_music_folder(),
                    LocalAction::ImportFiles => self.backend.pick_local_files(),
                    LocalAction::ScanOs => {
                        self.local.scanning = true;
                        self.backend.scan_os_local();
                    }
                    LocalAction::Rescan => {
                        self.local.scanning = true;
                        self.backend.rescan_local();
                    }
                    LocalAction::RemoveFolder(folder) => self.backend.remove_local_folder(folder),
                    LocalAction::RemoveFile(file) => self.backend.remove_local_file(file),
                }
                self.follow(picks, ui, clicked_rect);
            }
            Tab::Downloads => {
                use crate::pages::downloads::{self, Action};
                let entries = self.backend.downloads.rows();
                let playlists = self.backend.downloads.playlists();
                let mut covers = Covers::new(&mut self.images, &self.backend, scene.scale());
                let (view, action) = downloads::view(ui, &mut covers, &entries, &playlists, &frame, (m.width, m.height));
                ui.render(scene, text, view, main);
                match action {
                    Some(Action::Dj(songs)) => self.dj_with(songs),
                    Some(Action::Play(songs, index)) => {
                        if self.steer.is_some() {
                            self.backend.link_remote_stop();
                            if let Some(state) = &mut self.link_state {
                                state.remote = None;
                            }
                            steer::follow(self);
                        }
                        self.play_list_local(songs, index);
                    }
                    Some(Action::Remove { id, cancel }) => self.backend.remove_download(id, cancel),
                    Some(Action::Retry(song)) => self.backend.download_song(song, settings_prefs::high_quality_stream(&self.settings)),
                    Some(Action::RetryPlaylist(playlist)) => self.backend.download_playlist(playlist, None, settings_prefs::high_quality_stream(&self.settings)),
                    Some(Action::RetryLyrics(id)) => {
                        self.backend.retry_download_lyrics(id);
                        self.toast("Looking for missing lyrics…".into());
                    }
                    Some(Action::SaveCovers) => {
                        self.backend.save_download_covers();
                        self.toast("Saving missing covers…".into());
                    }
                    Some(Action::ImportLyrics(song)) => self.backend.import_lyrics(song),
                    Some(Action::Ungroup(id)) => self.backend.ungroup_download(id),
                    None => {}
                }
            }
            Tab::Search => {
                if std::mem::take(&mut self.focus_search) {
                    ui.focus(id(crate::pages::search::FIELD));
                }
                let history = self.settings.recent_searches.clone();
                let hide_explicit = self.settings.hide_explicit;
                let (actions, picks) = {
                    let mut covers = Covers::new(&mut self.images, &self.backend, scale);
                    let (view, actions) = self.search.view(ui, &mut covers, &frame, &history, self.library.snapshot(), &self.local.tracks, hide_explicit);
                    ui.render(scene, text, view, main);
                    (actions, covers.take())
                };
                for action in actions {
                    match action {
                        SearchAction::Search { query, filter, submit } => {
                            if submit {
                                self.remember_search();
                            }
                            self.backend.search(&query, filter, hide_explicit);
                        }
                        SearchAction::LoadMore { query, filter, token } => self.backend.search_more(&query, filter, &token, hide_explicit),
                        SearchAction::Suggest(q) => self.backend.search_suggestions(&q, hide_explicit),
                        SearchAction::Moods => self.backend.moods(),
                        SearchAction::Hear => self.start_hearing(),
                        SearchAction::PrefetchMoodCovers { browse_id, params } => self.backend.mood_covers(&browse_id, params.as_deref()),
                        SearchAction::OpenCategory { browse_id, params, title } => {
                            self.backend.category(&browse_id, params.as_deref());
                            self.search.category = Some(crate::pages::search::Category { title, browse_id, items: None });
                        }
                        SearchAction::CloseCategory => self.search.category = None,
                        SearchAction::Forget(i) => {
                            if i < self.settings.recent_searches.len() {
                                self.settings.recent_searches.remove(i);
                                self.backend.update_settings(self.settings.clone());
                            }
                        }
                    }
                }
                if picks.any() && self.search.category.is_none() {
                    self.remember_search();
                }
                self.follow(picks, ui, clicked_rect);
            }
        }
    }

    // an album or playlist page with a subtle theme wash at the top and a full-width track table
    fn collection_page(&mut self, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, main: Rect, content_x: f32, m: &Metrics) {
        let scale = scene.scale();
        let is_closing = self.route.is_none();
        let Some(mut page) = (if is_closing { self.closing_route.take() } else { self.route.take() }) else { return };
        let playing_id = self.current.as_ref().map(|s| s.id.clone());
        let sounding = self.playing();
        let frame = self.page_frame(main, content_x, m);
        self.cover_page(scene, main, m);
        // your own playlist's songs can be dragged into a new order, and a drop is saved by song id
        page.editable = matches!(&page.opened.id, CollectionId::Playlist(pid) if sheet::is_yours(self, pid));
        let (drag, moved) = page.reorder(ui);
        if let (Some((song_id, onto)), CollectionId::Playlist(pid)) = (moved, &page.opened.id) {
            self.backend.playlist(PlaylistEdit::Move { playlist_id: pid.clone(), song_id, onto });
        }
        let action = {
            let mut covers = Covers::new(&mut self.images, &self.backend, scale);
            let (view, action) = page.view(ui, &mut covers, &frame, main, playing_id.as_deref(), sounding, &drag);
            ui.render(scene, text, view, main);
            action
        };
        let songs = page.songs().to_vec();
        let reload = page.opened.id.clone();
        if is_closing {
            self.closing_route = Some(page);
            return;
        }
        self.route = Some(page);
        match action {
            Action::None => {}
            Action::Back => self.close_route(),
            Action::Retry => {
                if let Some(r) = self.route.as_mut() {
                    r.loaded = None;
                }
                self.backend.collection(reload);
            }
            Action::Play(i) => self.play_list(songs, i),
            Action::Shuffle => {
                self.play_list(songs, 0);
                self.set_shuffle(true);
            }
            Action::Download => {
                if let (CollectionId::Playlist(id), Some(Ok(collection))) = (reload, self.route.as_ref().and_then(|page| page.loaded.as_ref())) {
                    self.backend.download_playlist(crate::downloads::DownloadPlaylist {
                        id, title: collection.title.clone(), songs, cover: collection.cover.clone(), cover_file: None,
                    }, collection.continuation.clone(), settings_prefs::high_quality_stream(&self.settings));
                    self.show_downloads();
                    self.toast("Preparing playlist download…".into());
                }
            }
            Action::Dj => self.dj_with(songs),
            Action::More => sheet::open_list(self, reload, id("collection-sheet")),
            Action::Edit => {
                if let CollectionId::Playlist(pid) = reload {
                    playlist_form::open_edit(self, &pid);
                }
            }
            Action::Menu(i, at_pointer) => {
                if let Some(song) = songs.get(i).cloned() {
                    sheet::open_listed(self, song, &reload, id_at("collection-more", i), if at_pointer { ui.input.pointer } else { None });
                }
            }
        }
    }
}
