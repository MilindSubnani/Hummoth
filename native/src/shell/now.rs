// the player as one column: the whole of an iphone's screen, and the right side of the window on a computer

use super::moth::{self, Perch};
use super::player::{seek_line, time_row, transport_row};
use super::player_styles::{self, Canvas, Style};
use super::settings_prefs::{animations_enabled, element_blur_enabled, high_bloom_enabled, romanize_enabled};
use super::{along, cover_fade, lyrics, lyrics_menu, queue, volume, LyricsState, PaneTab, Shell};
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::theme::{bold, font, title, ACCENT, LINE, SURFACE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, row, sub, text, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover, icon_button, word_button};

// how wide it is beside the page on a computer
pub(super) const SIDE_W: f32 = 356.0;
// how wide the cover is in the mini player
pub(super) const MINI_DISC: f32 = 44.0;

const SIDE: f32 = 26.0;
const TOP_H: f32 = 44.0;
const NAME_H: f32 = 62.0;
const SEEK_H: f32 = 54.0;
const TIME_H: f32 = 20.0;
const MORE_H: f32 = 44.0;
const WITH_H: f32 = 44.0;
// how far the player gets pulled down before letting go puts it away
const CLOSE_PULL: f32 = 130.0;

// where everything sits in the column, worked out from its foot up
pub(super) struct Spots {
    area: Rect,
    top: f32,
    name: f32,
    seek: f32,
    time: f32,
    buttons: f32,
    with: f32,
    more: f32,
    play: f32,
}

impl Spots {
    pub fn new(area: Rect, top: f32, foot: f32) -> Self {
        // a short screen gives up a little of the buttons so the cover keeps its room
        let play = if area.h < 700.0 { 72.0 } else { 84.0 };
        let more = area.bottom() - foot - MORE_H;
        let with = more - 6.0 - WITH_H;
        let buttons = with - 14.0 - play;
        let time = buttons - 10.0 - TIME_H;
        let seek = time - SEEK_H + 4.0;
        Self { area, top: area.y + top, name: seek - 2.0 - NAME_H, seek, time, buttons, with, more, play }
    }

    // the room the cover, the words or the queue have
    pub fn stage(&self) -> Rect {
        let y = self.top + TOP_H + 4.0;
        Rect::new(self.area.x, y, self.area.w, (self.name - 6.0 - y).max(80.0))
    }

    // how tall the song's own part is, from its name to the last row
    pub fn height(&self) -> f32 {
        self.more + MORE_H - self.name
    }

    pub fn more_row(&self) -> Rect {
        self.line(self.more, MORE_H)
    }

    fn line(&self, y: f32, h: f32) -> Rect {
        Rect::new(self.area.x + SIDE, y, self.area.w - SIDE * 2.0, h)
    }

    // the cover in the middle of its wings
    fn perch(&self) -> Perch {
        let s = self.stage();
        let across = (s.w * 0.4).min(s.h * 0.47);
        Perch { center: (s.x + s.w * 0.5, s.y + s.h * 0.5), across, wings: 1.0, reach: s.w * 0.5, loose: 1.0 }
    }
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    along::clicks(shell, ui);
    if ui.clicked(id("fpp-lyrics")) {
        shell.lyrics_open = !(shell.lyrics_open && !shell.queue_open);
        shell.queue_open = false;
    }
    if ui.clicked(id("fpp-queue")) {
        shell.queue_open = !shell.queue_open;
    }
    if ui.clicked(id("fpp-like")) {
        shell.toggle_like();
    }
    if ui.clicked(id("fpp-play-on")) {
        super::sheet::open_output(shell, id("fpp-play-on"));
    }
    if ui.clicked(id("fpp-sound")) {
        shell.full_open = false;
        shell.open_settings(Some("audiolab"), Some("strings"));
    }
}

// how far the player is pulled down right now, so the page under it gets drawn while it shows
pub(super) fn pulled(ui: &mut Ui) -> f32 {
    *ui.memory::<f32>(id("fpp-pull"))
}

// open is how far up it has come, its cover flying out of the mini player's on the way
#[allow(clippy::too_many_arguments)]
pub(super) fn phone(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, time: f32, open: f32) {
    let style = player_styles::picked(&shell.settings);
    let is_moth = style == Style::Moth;
    let pulled = pull(shell, ui, is_moth, open);
    let pull = pulled.max((1.0 - open) * h);
    if pull > 0.0 {
        // the sheet's the same colour as the page, so a shadow says where it starts
        scene.soft(Rect::new(0.0, pull, w, h), 32.0, 26.0, Color::BLACK.with_alpha(0.55));
        scene.push_clip(Rect::new(0.0, pull, w, h), (pull * 0.4).min(32.0));
        scene.push_transform(1.0, (0.0, 0.0), (0.0, pull));
    }
    let full = Rect::new(0.0, 0.0, w, h);
    let spots = Spots::new(full, shell.insets.top.max(14.0), shell.insets.bottom.max(16.0));
    let big = spots.perch();
    if style.is_dark() {
        scene.fill(full, 0.0, Color::hex(0x050304));
    } else {
        moth::ground(shell, scene, full, big.center, time);
    }

    let k = along::shown(shell, ui);
    if style.is_dark() && k > 0.0 {
        scene.push_opacity(k);
        moth::ground(shell, scene, full, big.center, time);
        scene.pop_opacity();
    }
    let dur = if animations_enabled(&shell.settings) { 0.36 } else { 0.0 };
    let words = ui.flag(id("fpp-words"), shell.lyrics_open && !shell.queue_open, dur);
    let list = ui.flag(id("fpp-list"), shell.queue_open, dur);
    let away = words.max(list);
    // a poster's top half is bright, so its buttons go over it in the dark colour
    let bright = style == Style::Poster && away < 0.5;
    if k < 0.999 {
        if k > 0.0 {
            scene.push_opacity(1.0 - k);
        }
        if !bright {
            top_bar(shell, ui, scene, text_system, &spots);
        }
        if !style.is_split() && away < 0.999 {
            // the other looks bring their own buttons and take the room down to the bottom row, until the lyrics or the queue comes in
            let y = spots.top + TOP_H;
            scene.push_opacity(1.0 - away);
            player_styles::draw(shell, &mut Canvas { ui, scene, text: text_system, area: Rect::new(0.0, y, w, spots.more - 6.0 - y), awake: 1.0, time }, style);
            scene.pop_opacity();
        } else if !is_moth && away < 0.999 {
            cover(shell, ui, scene, &spots, style, 1.0 - away);
        }
        if bright {
            moth::in_the_dark(scene, |scene| top_bar(shell, ui, scene, text_system, &spots));
        }
        over(shell, ui, scene, text_system, &spots, words, list);
        if style.is_split() || away > 0.5 {
            controls(shell, ui, scene, text_system, &spots, if style.is_split() { 1.0 } else { away });
        }
        more_row(shell, ui, scene, text_system, spots.more_row(), true);
        if k > 0.0 {
            scene.pop_opacity();
        }
    }
    if k > 0.0 {
        along::draw(shell, ui, scene, text_system, w, h, k);
    }

    // the cover's one disc everywhere, in the mini player and in the middle of the wings
    let perch = (is_moth || k > 0.0).then(|| {
        let mix = |a: f32, b: f32| a + (b - a) * open;
        let settled = open.clamp(0.0, 1.0) * (1.0 - away * (1.0 - k));
        // on its way it's measured against the screen, since the sheet it belongs to is still coming up
        let from = ui.rect(id("mini-art")).map_or((SIDE + 29.0, h - 120.0), |r| (r.x + r.w * 0.5, r.y + r.h * 0.5));
        let big = along::perch(shell, big, k, w, h);
        Perch { center: (mix(from.0, big.center.0), mix(from.1, big.center.1 + pulled) - pull), across: mix(MINI_DISC, big.across), wings: settled * settled, loose: settled, ..big }
    });
    if pull > 0.0 {
        scene.pop_transform();
        scene.pop_clip();
    }
    // from another look it fades in where it's going to be
    let seen = if is_moth { 1.0 - away * (1.0 - k) } else { k };
    if let Some(mut perch) = perch.filter(|_| seen > 0.001) {
        perch.center.1 += pull;
        scene.push_opacity(seen);
        moth::draw(shell, ui, scene, perch);
        scene.pop_opacity();
        moth::throw_hint(shell, scene, text_system, Rect::new(0.0, shell.insets.top + 8.0, w, 40.0));
    }
}

// the right side of a computer's window, always there on a wide one and sliding over the page on a narrow one
pub(super) fn side(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, area: Rect) {
    let dur = if animations_enabled(&shell.settings) { 0.36 } else { 0.0 };
    let words = ui.flag(id("side-words"), shell.pane == Some(PaneTab::Lyrics), dur);
    let list = ui.flag(id("side-list"), shell.pane == Some(PaneTab::Queue), dur);
    let away = words.max(list);
    let spots = Spots::new(area, if shell.mac { 14.0 } else { 46.0 }, 22.0);
    scene.fill(Rect::new(area.x, area.y, 1.0, area.h), 0.0, LINE);
    scene.push_clip(area, 0.0);
    side_bar(shell, ui, scene, text_system, &spots);
    let style = player_styles::picked(&shell.settings);
    if away < 0.999 {
        if style == Style::Moth {
            let perch = Perch { wings: 1.0 - away, ..spots.perch() };
            moth::step(shell, ui, area.w, away < 0.01);
            moth::handle(ui, scene, text_system, &perch);
            scene.push_opacity(1.0 - away);
            moth::draw(shell, ui, scene, perch);
            scene.pop_opacity();
            moth::throw_hint(shell, scene, text_system, Rect::new(area.x, area.y + 50.0, area.w, 40.0));
        } else {
            // the other looks are for the whole window, so beside a page they're the plain cover
            cover(shell, ui, scene, &spots, Style::Square, 1.0 - away);
        }
    }
    over(shell, ui, scene, text_system, &spots, words, list);
    controls(shell, ui, scene, text_system, &spots, 1.0);
    more_row(shell, ui, scene, text_system, spots.more_row(), false);
    scene.pop_clip();
}

// a finger pulling the cover down drags the player along, and letting go far enough down puts it away
fn pull(shell: &mut Shell, ui: &mut Ui, is_moth: bool, open: f32) -> f32 {
    let on_cover = shell.full_open && shell.along.mode.is_none() && !shell.lyrics_open && !shell.queue_open && !super::sheet::any_open(shell) && !(is_moth && moth::sideways(shell));
    let (dy, touching, dt) = (ui.input.raw_scroll_y(), ui.input.touching, ui.dt());
    let pulled = {
        let pulled: &mut f32 = ui.memory(id("fpp-pull"));
        if touching && on_cover {
            *pulled = (*pulled - dy).max(0.0);
        } else if *pulled > 0.0 {
            if *pulled > CLOSE_PULL && shell.full_open {
                shell.full_open = false;
            }
            // it goes on down from where it was let go
            if !shell.full_open {
                if open < 0.01 {
                    *pulled = 0.0;
                }
                return *pulled;
            }
            *pulled *= (-dt * 14.0).exp();
            if *pulled < 0.5 {
                *pulled = 0.0;
            }
        }
        *pulled
    };
    if pulled > 0.0 {
        ui.keep_moving();
    }
    pulled
}

// what the top of the player says: where the lyrics come from, how long until it sleeps, or the album
fn top_label<'a>(shell: &Shell, ui: &mut Ui, source: Id) -> El<'a> {
    if shell.lyrics_open && !shell.queue_open {
        return lyrics_menu::chip(ui, source, source_name(shell));
    }
    if let Some(badge) = shell.sleep_timer.badge() {
        return sleep_badge(ui, badge);
    }
    let album = shell.current.as_ref().and_then(|s| s.album.as_ref()).map(|a| a.name.clone()).unwrap_or_default();
    text(album, font(15.0, TEXT_SECONDARY).lines(1)).min_w(0.0)
}

pub(super) fn sleep_badge<'a>(ui: &mut Ui, badge: String) -> El<'a> {
    let me = id("fp-sleep-badge");
    let lit = hover(ui, me);
    row().id(me).h(36.0).px(12.0).gap(8.0).radius(18.0).no_shrink().bg(Color::WHITE.with_alpha(0.09 + 0.06 * lit)).child(icon("clock", 16.0, ACCENT)).child(text(badge, bold(14.0, TEXT)))
}

fn top_bar(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, s: &Spots) {
    let close = icon_button(ui, id("fp-close"), "down", (24.0, 24.0), TOP_H, 1.0);
    let label = top_label(shell, ui, id("fp-lyrics-src"));
    let sound = icon_button(ui, id("fpp-sound"), "equaliser", (22.0, 22.0), TOP_H, 1.0);
    let bar = row().w_full().h_full().justify_between().gap(8.0).child(close).child(row().grow(1.0).min_w(0.0).justify_center().child(label)).child(sound);
    ui.render(scene, text_system, bar, Rect::new(s.area.x + 16.0, s.top, s.area.w - 32.0, TOP_H));
}

// the same row on a computer, where the player can fill the window or shrink to its own little one
fn side_bar(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, s: &Spots) {
    let mut bar = row().w_full().h_full().gap(2.0).child(icon_button(ui, id("pill-expand"), "expand", (19.0, 19.0), 40.0, 0.76));
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        for (me, glyph, kind) in [("pill-mini", "window", super::mini::Kind::Player), ("pill-float", "float", super::mini::Kind::Lyrics)] {
            let on = shell.mini.wants(kind);
            bar = bar.child(icon_button(ui, id(me), glyph, (19.0, 19.0), 40.0, if on { 1.0 } else { 0.76 }));
        }
    }
    bar = bar.child(div().grow(1.0));
    if let Some(badge) = shell.sleep_timer.badge() {
        bar = bar.child(sleep_badge(ui, badge));
    }
    let bar = bar.child(volume::mini(shell, ui));
    ui.render(scene, text_system, bar, Rect::new(s.area.x + 16.0, s.top, s.area.w - 16.0 - SIDE, TOP_H));
}

// a square cover that settles back a little while paused, or one that fills the top of the screen and melts into it
fn cover(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, s: &Spots, style: Style, shown: f32) {
    let anim = animations_enabled(&shell.settings);
    let stage = s.stage();
    let edge = style == Style::Edge;
    let rest = if shell.playing() || shell.current.is_none() || edge { 1.0 } else { 0.9 };
    let k = ui.anim(id("fpp-cover-size"), rest, if anim { 0.5 } else { 0.0 }, Curve::Ios) * (0.94 + 0.06 * shown);
    let rect = if edge {
        let side = s.area.w.max(s.name - s.area.y + 40.0);
        Rect::new(s.area.x + (s.area.w - side) * 0.5, s.area.y, side, side)
    } else {
        let side = (s.area.w - SIDE * 2.0).min(stage.h - 14.0) * k;
        Rect::new(stage.x + (stage.w - side) * 0.5, stage.y + (stage.h - side) * 0.5, side, side)
    };
    let url = shell.current.as_ref().map(|song| shell.backend.downloads.song_cover(song)).unwrap_or_default();
    let song = shell.current.as_ref().map(|s| id(&s.id)).unwrap_or(0);
    let (scale, want) = (scene.scale(), (rect.w / k).round());
    let still = cover_fade::cover(ui, id("fpp-cover"), &url, anim, |u| shell.images.get(&shell.backend, u, want, want, scale));
    let live = shell.yt_video_image.or(shell.canvas_image);
    let live_fade = ui.flag(sub(id("fpp-canvas-fade"), song), live.is_some(), if anim { 0.45 } else { 0.0 });
    scene.push_opacity(shown);
    if edge {
        let fade = Some(((0.0, s.name - 4.0), (0.0, s.area.y + (s.name - s.area.y) * 0.5)));
        for (image, alpha) in [still.under, still.over, live.map(|l| (l, live_fade))].into_iter().flatten() {
            scene.image_ramped(image, rect, alpha, [fade, None]);
        }
        // the row over it has to read on any cover
        let shade = Rect::new(s.area.x, s.area.y, s.area.w, s.top - s.area.y + TOP_H + 40.0);
        scene.fill(shade, 0.0, crate::gfx::Fill::Linear { from: (0.0, shade.y), to: (0.0, shade.bottom()), start: Color::BLACK.with_alpha(0.6), end: Color::BLACK.with_alpha(0.0) });
    } else {
        let corner = crate::theme::cover_corner(16.0);
        scene.soft(rect.translate(0.0, 18.0), corner, 24.0, Color::BLACK.with_alpha(0.45));
        if still.gap() > 0.001 && live.is_none() {
            scene.fill(rect, corner, SURFACE);
        }
        still.draw(scene, rect, corner, 1.0);
        if let Some(live) = live {
            scene.image(live, rect, corner, live_fade);
        }
    }
    scene.pop_opacity();
}

// the words or what's next, in the cover's place
pub(super) fn over(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, s: &Spots, words: f32, list: f32) {
    let stage = s.stage();
    if words > 0.001 {
        self::words(shell, ui, scene, text_system, stage, 1.0, words);
        if !shell.phone && !shell.full_open {
            // beside a page the row above is full, so where they come from sits over the words
            let chip = lyrics_menu::chip(ui, id("pane-lyrics-src"), source_name(shell));
            ui.render(scene, text_system, row().justify_center().opacity(words).child(chip), Rect::new(stage.x, stage.y - 2.0, stage.w, 34.0));
        }
    }
    if list > 0.001 {
        let rows = queue::view(shell, ui, scene.scale(), 0.0, 20.0);
        let shown = col().w_full().h_full().px(SIDE - 6.0).opacity(list).offset(0.0, 18.0 * (1.0 - list)).child(rows);
        ui.render(scene, text_system, shown, stage);
    }
}

// the song's words in this much room, bigger for singing along to
pub(super) fn words(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, stage: Rect, bigger: f32, words: f32) {
    let size = (24.0 * bigger * (shell.settings.lyrics_size as f32).clamp(0.7, 1.6)).clamp(18.0, 46.0);
    let look = lyrics::LyricsLook {
        view: id(if shell.phone { "fp-lyrics" } else { "pane-lyrics" }),
        size,
        gap: size * 0.8,
        pad: (stage.h * 0.2, SIDE + size * 0.5, stage.h * 0.5, SIDE),
        follow_at: 0.34,
        blur_step: size * 0.09,
        blur_enabled: shell.settings.lyrics_blur && element_blur_enabled(&shell.settings),
        high_bloom: high_bloom_enabled(&shell.settings),
        romanize: romanize_enabled(&shell.settings),
        animations: animations_enabled(&shell.settings) && shell.theme.lyric_animations(),
        bloom_shader: shell.lyrics_bloom.clone(),
        edge_fade: true,
    };
    if let Some(t) = lyrics::clicked_time(ui, &look, shell.shown_lyrics()) {
        shell.seek_to_lyric(t);
    }
    let now = shell.lyrics_clock();
    let sung = lyrics::sung_line(shell.shown_lyrics(), now);
    lyrics::follow(ui, &look, shell.shown_lyrics(), sung);
    let pose = shell.theme.lyrics_motion(animations_enabled(&shell.settings));
    let view = col().w_full().h_full().opacity(words * pose.opacity).offset(pose.x, 18.0 * (1.0 - words) + pose.y).scale(pose.scale).child(lyrics::view(ui, shell.shown_lyrics(), sung, &look, now));
    ui.render(scene, text_system, view, stage);
}

// the song's name with the heart beside it, the string, the times and the buttons
pub(super) fn controls(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, s: &Spots, shown: f32) {
    let (name, artist) = match &shell.current {
        Some(song) => (song.title.clone(), song.artist_names()),
        None => (crate::i18n::tr_str("Nothing playing").into(), crate::i18n::tr_str("Pick a song").into()),
    };
    // the heart likes the song here, and steering a phone leaves liking to that phone
    let heart = (shell.current.is_some() && shell.steer.is_none()).then(|| {
        let me = id("fpp-like");
        let liked = shell.current_liked();
        let pop = ui.flag(sub(me, 5), liked, 0.4);
        let press = bounce(ui, me, 1.06, 0.8) * (1.0 + 0.25 * (pop * std::f32::consts::PI).sin());
        row().id(me).size(44.0, 44.0).center().no_shrink().scale(press).child(icon(if liked { "heartFilled" } else { "heart" }, 24.0, if liked { ACCENT } else { TEXT }))
    });
    let info = id("fp-song-info");
    let lit = hover(ui, info);
    let block = row().w_full().h_full().gap(12.0).align_end().opacity(shown).child(
        col().id(info).grow(1.0).min_w(0.0).gap(4.0)
            .child(super::module_theme::title_effect(shell, ui))
            .child(text(name, title(26.0, TEXT).lines(1)))
            .child(text(artist, font(15.5, TEXT_SECONDARY.lerp(TEXT, lit)).lines(1))),
    ).child_opt(heart);
    ui.render(scene, text_system, block, s.line(s.name, NAME_H));

    let duration = shell.duration();
    // the string and its time follow the thumb while it's held, and the song goes there once it lifts
    let scrubbed = ui.scrub_fraction(id("fp-seek"));
    let position = scrubbed.map_or(shell.position(), |at| f64::from(at) * duration);
    let progress = if duration > 0.0 { (position / duration) as f32 } else { 0.0 };
    let string = seek_line(shell, ui, progress, SEEK_H).opacity(shown);
    ui.render(scene, text_system, string, s.line(s.seek, SEEK_H));
    ui.render(scene, text_system, time_row(position, duration).opacity(shown), s.line(s.time, TIME_H));
    let buttons = transport_row(shell, ui, s.play).h_full().opacity(shown);
    ui.render(scene, text_system, buttons, s.line(s.buttons, s.play));
    let ways = along::ways_in(shell, ui).opacity(shown);
    ui.render(scene, text_system, ways, s.line(s.with, WITH_H));
}

// the words, what's next, where it plays and everything else, inside being the player that fills the screen
pub(super) fn more_row(shell: &Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, at: Rect, inside: bool) {
    let (words, list) = if inside { (shell.lyrics_open && !shell.queue_open, shell.queue_open) } else { (shell.pane == Some(PaneTab::Lyrics), shell.pane == Some(PaneTab::Queue)) };
    let (words_id, list_id) = if inside { ("fpp-lyrics", "fpp-queue") } else { ("pane-tab-lyrics", "pane-tab-queue") };
    let row = row().w_full().h_full().justify_between()
        .child(word_button(ui, id(words_id), "Lyrics", words))
        .child(word_button(ui, id(list_id), "Up next", list))
        .child(word_button(ui, id("fpp-play-on"), "Play on", false))
        .child(word_button(ui, id("fp-more"), "More", false));
    ui.render(scene, text_system, row, at);
}

// the name on the source chip, the source in use or what's happening
pub(super) fn source_name(shell: &Shell) -> String {
    if let Some((language, LyricsState::Found(_))) = &shell.translated_lyrics {
        return format!("YouTube · {}", language.to_uppercase());
    }
    match shell.shown_lyrics() {
        LyricsState::Found(l) if shell.lyrics_source.is_none() => format!("Auto · {}", l.provider_name),
        LyricsState::Found(l) => l.provider_name.clone(),
        LyricsState::Finding => "Looking...".into(),
        _ => "Pick a source".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_fits_in_order_on_a_small_phone_and_in_the_smallest_window() {
        for (area, top, foot) in [(Rect::new(0.0, 0.0, 375.0, 667.0), 20.0, 16.0), (Rect::new(600.0, 0.0, SIDE_W, 600.0), 46.0, 22.0)] {
            let s = Spots::new(area, top, foot);
            let stage = s.stage();
            assert!(stage.h > 150.0, "{}", stage.h);
            assert!(stage.bottom() <= s.name && s.name + NAME_H <= s.seek + 4.0 && s.time + TIME_H <= s.buttons && s.buttons + s.play <= s.with && s.with + WITH_H <= s.more);
            let p = s.perch();
            assert!(p.across * 0.5 * 1.86 < p.center.1 - s.top, "the feelers stay under the top row");
        }
    }
}
