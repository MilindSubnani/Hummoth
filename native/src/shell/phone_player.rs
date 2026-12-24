// the iphone's full player, the cover and the song over the warped wash, with lyrics or the queue swapping in above the same seek bar and buttons

use super::player::{self, clock, mode_pill_button, round_button, WARP_SHADE};
use super::settings_prefs::{animations_enabled, element_blur_enabled, high_bloom_enabled, romanize_enabled};
use super::player_styles::{self, Canvas};
use super::moth::{self, Perch};
use super::{cover_fade, lyrics, lyrics_menu, pane, queue, LyricsState, Shell};
use crate::gfx::{Color, Fill, Rect, Scene, TextSystem};
use crate::theme::{bold, font, SURFACE, TEXT, TEXT_SECONDARY};
use crate::transport::{play_glyph, skip_glyph};
use crate::ui::{col, div, icon, id, image, row, sub, text, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover};

// the seek bar with the transport under it, shared by every view, and the row of buttons below that
const CONTROLS_H: f32 = 124.0;
const ROW_H: f32 = 44.0;
const SIDE: f32 = 24.0;

// the song's name and artist under the cover, and the small header the lyrics and queue views use instead
const TITLE_H: f32 = 58.0;
const HEADER_H: f32 = 52.0;

// how far the cover view gets pulled down before letting go puts the player away
const CLOSE_PULL: f32 = 130.0;

pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("fpp-lyrics")) {
        let showing = shell.lyrics_open && !shell.queue_open;
        shell.lyrics_open = !showing;
        shell.queue_open = false;
    }
    if ui.clicked(id("fpp-lyric-line")) {
        shell.lyrics_open = true;
        shell.queue_open = false;
    }
    if ui.clicked(id("fpp-like")) {
        shell.toggle_like();
    }
}

// how far the player is pulled down right now, so the page under it gets drawn while it shows
pub(super) fn pulled(ui: &mut Ui) -> f32 {
    *ui.memory::<f32>(id("fpp-pull"))
}

// open is how far up the moth's player has come, since its cover flies out of the mini player, and 1 for the other looks
#[allow(clippy::too_many_arguments)]
pub(super) fn content(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, h: f32, time: f32, open: f32) {
    let anim = animations_enabled(&shell.settings);
    let is_moth = moth::on(shell);
    let pulled = pull(shell, ui, is_moth, open);
    let pull = pulled.max((1.0 - open) * h);
    if pull > 0.0 {
        if is_moth {
            // the sheet's the same colour as the page, so a shadow says where it starts
            scene.soft(Rect::new(0.0, pull, w, h), 32.0, 26.0, Color::BLACK.with_alpha(0.55));
        }
        // the page shows through above the player as it comes down, rounding off like a card
        scene.fill(Rect::new(0.0, 0.0, w, h), 0.0, Color::BLACK.with_alpha(if is_moth { 0.0 } else { 0.5 * (1.0 - pull / h).max(0.0) }));
        scene.push_clip(Rect::new(0.0, pull, w, h), (pull * 0.4).min(32.0));
        scene.push_transform(1.0, (0.0, 0.0), (0.0, pull));
    }
    let style = player_styles::picked(&shell.settings);
    if is_moth {
        moth::ground(shell, scene, w, h, (w * 0.5, h * 0.36), time);
    } else if style.is_dark() {
        scene.fill(Rect::new(0.0, 0.0, w, h), 0.0, Color::BLACK);
    } else {
        wash(shell, ui, scene, w, h, time);
    }

    let top = shell.insets.top.max(20.0);
    let row_y = h - (shell.insets.bottom - 4.0).max(14.0) - ROW_H;
    let controls_y = row_y - 16.0 - CONTROLS_H;
    let head_y = top + 44.0;
    let dur = if anim { 0.36 } else { 0.0 };
    let words = ui.flag(id("fpp-words"), shell.lyrics_open && !shell.queue_open, dur);
    let list = ui.flag(id("fpp-list"), shell.queue_open, dur);
    let away = words.max(list);

    top_bar(shell, ui, scene, text_system, w, top);
    // the other looks bring their own buttons and take the room down to the bottom row, until the lyrics or the queue comes in
    let own = !style.is_split();
    if away < 0.999 && own {
        let area = Rect::new(0.0, head_y, w, row_y - 10.0 - head_y);
        scene.push_opacity(1.0 - away);
        player_styles::draw(shell, &mut Canvas { ui, scene, text: text_system, area, awake: 1.0, time }, style);
        scene.pop_opacity();
    } else if away < 0.999 && is_moth {
        name(shell, ui, scene, text_system, w, controls_y, 1.0 - away);
    } else if away < 0.999 {
        cover_view(shell, ui, scene, text_system, w, head_y, controls_y, 1.0 - away);
    }
    if away > 0.001 {
        header(shell, ui, scene, text_system, w, head_y, away);
    }
    let area_y = head_y + HEADER_H + 10.0;
    let area = Rect::new(0.0, area_y, w, (controls_y - 6.0 - area_y).max(120.0));
    if words > 0.001 {
        lyrics_view(shell, ui, scene, text_system, area, words);
    }
    if list > 0.001 {
        let rows = queue::view(shell, ui, scene.scale(), 4.0, 24.0);
        let shown = col().w_full().h_full().px(SIDE - 10.0).opacity(list).offset(0.0, 18.0 * (1.0 - list)).child(rows);
        ui.render(scene, text_system, shown, area);
    }
    if !own || away > 0.5 {
        let controls = controls(shell, ui).opacity(if own { away } else { 1.0 });
        ui.render(scene, text_system, controls, Rect::new(SIDE, controls_y, w - SIDE * 2.0, CONTROLS_H));
    }
    let buttons = bottom_row(shell, ui, 1.0 - away);
    ui.render(scene, text_system, buttons, Rect::new(SIDE - 4.0, row_y, w - SIDE * 2.0 + 8.0, ROW_H));

    // the cover's one disc everywhere: in the mini player, in the middle of the wings, and small beside the name over the words
    let disc = is_moth.then(|| {
        let title_y = controls_y - 8.0 - TITLE_H;
        let room = (title_y - head_y).max(80.0);
        let across = (w * 0.5).min(room * 0.56);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let big = (w * 0.5, head_y + room * 0.52);
        let small = (SIDE + HEADER_H * 0.5, head_y + HEADER_H * 0.5);
        let at = (mix(big.0, small.0, away), mix(big.1, small.1, away));
        let settled = open.clamp(0.0, 1.0) * (1.0 - away);
        // on its way it's measured against the screen, since the sheet it belongs to is still coming up
        let from = ui.rect(id("mini-art")).map_or((SIDE + 29.0, h - 120.0), |r| (r.x + r.w * 0.5, r.y + r.h * 0.5));
        let center = (mix(from.0, at.0, open), mix(from.1, at.1 + pulled, open) - pull);
        Perch { center, across: mix(MINI_DISC, mix(across, HEADER_H, away), open), wings: settled * settled, reach: title_y - big.1 - 16.0, loose: settled }
    });
    if let Some(perch) = disc.filter(|_| pull <= 0.0) {
        moth::draw(shell, ui, scene, perch);
    }
    if pull > 0.0 {
        scene.pop_transform();
        scene.pop_clip();
        if let Some(mut perch) = disc {
            perch.center.1 += pull;
            moth::draw(shell, ui, scene, perch);
        }
    }
}

// how wide the cover is in the mini player
pub(super) const MINI_DISC: f32 = 44.0;

// a finger pulling the cover view down drags the player along, and letting go far enough down puts it away
fn pull(shell: &mut Shell, ui: &mut Ui, is_moth: bool, open: f32) -> f32 {
    let on_cover = shell.full_open && !shell.lyrics_open && !shell.queue_open && !shell.sheet.is_open() && !(is_moth && moth::sideways(shell));
    let (dy, touching, dt) = (ui.input.raw_scroll_y(), ui.input.touching, ui.dt());
    let pulled = {
        let pulled: &mut f32 = ui.memory(id("fpp-pull"));
        if touching && on_cover {
            *pulled = (*pulled - dy).max(0.0);
        } else if *pulled > 0.0 {
            if *pulled > CLOSE_PULL && shell.full_open {
                shell.full_open = false;
            }
            // the moth's player goes on down from where it was let go
            if is_moth && !shell.full_open {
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

// the soft cover warped across the screen like the desktop's wash, with a darker foot so the buttons read over any cover
fn wash(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, w: f32, h: f32, time: f32) {
    let full = Rect::new(0.0, 0.0, w, h);
    let url = shell.current.as_ref().map(|song| song.thumbnail.clone()).unwrap_or_default();
    let anim = animations_enabled(&shell.settings);
    player::wash(shell, ui, scene, w, h, time, &url, anim);
    scene.fill(full, 0.0, Color::BLACK.with_alpha(WARP_SHADE + 0.08));
    let foot = Rect::new(0.0, h * 0.45, w, h * 0.55);
    scene.fill(foot, 0.0, Fill::Linear { from: (0.0, foot.y), to: (0.0, h), start: Color::TRANSPARENT, end: Color::BLACK.with_alpha(0.5) });
}

// the handle that puts the player away in the middle, and the song's menu on the right
fn top_bar(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, top: f32) {
    let close = id("fp-close");
    let lit = hover(ui, close);
    let handle = row().id(close).size(96.0, 32.0).center().child(div().size(38.0, 5.0).radius(2.5).bg(Color::WHITE.with_alpha(0.45 + 0.3 * lit)));
    let more = disc(ui, id("fp-more"), "more", shell.sheet.is_open());
    let bar = row().w_full().h_full().align_center().justify_between().px(SIDE - 6.0).child(div().size(36.0, 36.0)).child(handle).child(more);
    ui.render(scene, text_system, bar, Rect::new(0.0, top + 2.0, w, 38.0));
}

// the big cover that settles back a little while paused, then the song's name with the heart beside it
#[allow(clippy::too_many_arguments)]
fn cover_view(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, from_y: f32, controls_y: f32, shown: f32) {
    let anim = animations_enabled(&shell.settings);
    let title_y = controls_y - 8.0 - TITLE_H;
    let room = (title_y - 20.0 - from_y).max(80.0);
    let side = (w - SIDE * 2.0).min(room);
    let (x, y) = ((w - side) * 0.5, from_y + (room - side) * 0.5);
    let rest = if shell.playing() || shell.current.is_none() { 1.0 } else { 0.88 };
    let settle = ui.anim(id("fpp-cover-size"), rest, if anim { 0.5 } else { 0.0 }, Curve::Ios);
    let k = settle * (0.94 + 0.06 * shown);
    let rect = Rect::new(x + side * (1.0 - k) * 0.5, y + side * (1.0 - k) * 0.5, side * k, side * k);

    let url = shell.current.as_ref().map(|song| song.thumbnail.clone()).unwrap_or_default();
    let song_key = shell.current.as_ref().map(|s| s.id.clone()).unwrap_or_default();
    let s = scene.scale();
    let still = cover_fade::cover(ui, id("fpp-cover"), &url, anim, |u| shell.images.get(&shell.backend, u, side, side, s));
    let live = shell.yt_video_image.or(shell.canvas_image);
    let live_fade = ui.flag(sub(id("fpp-canvas-fade"), id(&song_key)), live.is_some(), if anim { 0.45 } else { 0.0 });
    let corner = crate::theme::cover_corner(16.0);
    scene.push_opacity(shown);
    scene.soft(rect.translate(0.0, 16.0), 18.0, 36.0, Color::BLACK.with_alpha(0.5));
    if still.gap() > 0.001 && live.is_none() {
        scene.fill(rect, corner, SURFACE);
    }
    if live_fade < 0.999 {
        still.draw(scene, rect, corner, 1.0);
    }
    if let Some(cv) = live.filter(|_| live_fade > 0.001) {
        scene.image(cv, rect, corner, live_fade);
    }
    scene.pop_opacity();

    name(shell, ui, scene, text_system, w, controls_y, shown);
}

// the song's name and artist with the heart beside them, under the cover
fn name(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, controls_y: f32, shown: f32) {
    let title_y = controls_y - 8.0 - TITLE_H;
    let (title, artist) = match &shell.current {
        Some(s) => (s.title.clone(), s.artist_names()),
        None => ("Nothing playing".to_string(), "Pick a song".to_string()),
    };
    // the heart likes the song here, and steering a phone leaves liking to that phone
    let heart = (shell.current.is_some() && shell.steer.is_none()).then(|| {
        let me = id("fpp-like");
        let lit = hover(ui, me);
        let press = bounce(ui, me, 1.0, 0.86);
        let glyph = if shell.current_liked() { "heartFilled" } else { "heart" };
        row().id(me).size(40.0, 40.0).radius(20.0).center().no_shrink().bg(Color::WHITE.with_alpha(0.12 + 0.08 * lit)).scale(press).child(icon(glyph, 18.0, Color::WHITE))
    });
    let block = row()
        .w_full()
        .h_full()
        .gap(12.0)
        .align_center()
        .opacity(shown)
        .offset(0.0, 10.0 * (1.0 - shown))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title, bold(22.0, TEXT).tracking(-0.03).lines(1)))
                .child(text(artist, font(16.0, Color::WHITE.with_alpha(0.65)).lines(1))),
        )
        .child_opt(heart);
    ui.render(scene, text_system, block, Rect::new(SIDE, title_y, w - SIDE * 2.0, TITLE_H));
}

// the small cover and the song's name the lyrics and queue sit under, with the lyrics source to pick from
#[allow(clippy::too_many_arguments)]
fn header(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, w: f32, y: f32, shown: f32) {
    let Some(song) = shell.current.clone() else { return };
    let cover = shell.covers(scene.scale()).get(&song.thumbnail, HEADER_H, HEADER_H);
    let art = match cover {
        // the moth's own cover flies here
        _ if moth::on(shell) => div().size(HEADER_H, HEADER_H).no_shrink(),
        Some(c) => image(c).size(HEADER_H, HEADER_H).radius(crate::theme::cover_corner(10.0)),
        None => div().size(HEADER_H, HEADER_H).no_shrink().radius(crate::theme::cover_corner(10.0)).bg(SURFACE),
    };
    let source = (shell.lyrics_open && !shell.queue_open).then(|| lyrics_menu::chip(ui, id("fp-lyrics-src"), pane::source_name(shell)));
    let head = row()
        .w_full()
        .h_full()
        .gap(12.0)
        .align_center()
        .opacity(shown)
        .offset(0.0, -10.0 * (1.0 - shown))
        .child(art)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(song.title.clone(), bold(16.0, TEXT).lines(1)))
                .child(text(song.artist_names(), font(13.5, TEXT_SECONDARY).lines(1))),
        )
        .child_opt(source);
    ui.render(scene, text_system, head, Rect::new(SIDE, y, w - SIDE * 2.0, HEADER_H));
}

// the same airy lyrics as the desktop's player, sized for a phone held upright
fn lyrics_view(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text_system: &mut TextSystem, area: Rect, shown: f32) {
    let scale_pref = (shell.settings.lyrics_size as f32).clamp(0.8, 1.35);
    let size = (30.0 * scale_pref).clamp(22.0, 40.0);
    let look = lyrics::LyricsLook {
        view: id("fp-lyrics"),
        size,
        gap: size * 0.8,
        pad: (area.h * 0.16, size * 1.3, area.h * 0.5, SIDE),
        follow_at: 0.28,
        blur_step: size * 0.09,
        blur_enabled: shell.settings.lyrics_blur && element_blur_enabled(&shell.settings),
        high_bloom: high_bloom_enabled(&shell.settings),
        romanize: romanize_enabled(&shell.settings),
        animations: animations_enabled(&shell.settings),
        bloom_shader: shell.lyrics_bloom.clone(),
        edge_fade: false,
    };
    if let Some(t) = lyrics::clicked_time(ui, &look, shell.shown_lyrics()) {
        shell.seek_to_lyric(t);
    }
    let now = shell.lyrics_clock();
    let sung = lyrics::sung_line(shell.shown_lyrics(), now);
    lyrics::follow(ui, &look, shell.shown_lyrics(), sung);
    let words = col().w_full().h_full().opacity(shown).offset(0.0, 18.0 * (1.0 - shown)).child(lyrics::view(ui, shell.shown_lyrics(), sung, &look, now));
    ui.render(scene, text_system, words, area);
}

// the seek bar with the times under it, then shuffle, back, play, skip and repeat
fn controls<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let duration = shell.duration();
    // the bar and its time follow the thumb while it's held, and the song goes there once it lifts
    let scrubbed = ui.scrub_fraction(id("fp-seek"));
    let position = scrubbed.map_or(shell.position(), |at| f64::from(at) * duration);
    let progress = if duration > 0.0 { (position / duration) as f32 } else { 0.0 };
    // the bar is five points, and the box around it reaches down over the times so a thumb finds it easily
    let line = div().id(id("fp-seek")).h(36.0).margin(0.0, 0.0, -14.0, 0.0).w_full().child(
        div()
            .absolute(None, Some(0.0), Some(22.5), Some(0.0))
            .h(5.0)
            .radius(2.5)
            .bg(Color::WHITE.with_alpha(0.25))
            .clip()
            .child(div().absolute(Some(0.0), None, Some(0.0), Some(0.0)).w_pct(progress.clamp(0.0, 1.0)).bg(Color::WHITE)),
    );
    let line = if moth::on(shell) { moth::string(shell, ui, progress, 50.0).margin(-11.0, 0.0, -17.0, 0.0) } else { line };
    let times = row()
        .justify_between()
        .child(text(clock(position), font(12.5, Color::WHITE.with_alpha(0.65))))
        .child(text(clock(duration), font(12.5, Color::WHITE.with_alpha(0.65))));

    let (prev_id, next_id, play_id) = (id("fp-prev"), id("fp-next"), id("fp-play"));
    let (went_back, went_on) = (ui.clicked(prev_id), ui.clicked(next_id));
    let prev_glyph = skip_glyph(ui, prev_id, true, went_back, (28.0, 20.0), Color::WHITE);
    let next_glyph = skip_glyph(ui, next_id, false, went_on, (28.0, 20.0), Color::WHITE);
    let look = player::ui_look(shell);
    let play_glyph = play_glyph(ui, play_id, shell.playing(), (24.0, 28.0), look.map_or(Color::WHITE, |l| l.on));
    let transport = row()
        .w_full()
        .justify_between()
        .align_center()
        .margin(10.0, 0.0, 0.0, 0.0)
        .child(mode_pill_button(ui, id("fp-shuffle"), "shuffle", shell.shuffle))
        .child(round_button(ui, prev_id, prev_glyph, 56.0))
        .child(player::play_button(ui, play_id, play_glyph, 70.0, look))
        .child(round_button(ui, next_id, next_glyph, 56.0))
        .child(mode_pill_button(ui, id("fp-repeat"),
    if shell.repeat == 1 { "repeatOne" } else { "repeat" },
    shell.repeat != 0));
    col().w_full().h_full().child(line).child(times).child(transport)
}

// the line being sung as a peek that opens the lyrics, and the lyrics and queue switch on the right
fn bottom_row<'a>(shell: &mut Shell, ui: &mut Ui, peek: f32) -> El<'a> {
    let line_id = id("fpp-lyric-line");
    let lit = hover(ui, line_id);
    let label = match (lyrics::sung_text(shell.shown_lyrics(), shell.lyrics_clock()), shell.shown_lyrics()) {
        (Some(words), _) => words.to_string(),
        (None, LyricsState::Found(_)) => crate::i18n::tr_str("Lyrics").to_string(),
        (None, LyricsState::Finding) => crate::i18n::tr_str("Looking for lyrics...").to_string(),
        _ => crate::i18n::tr_str("No lyrics for this one").to_string(),
    };
    let line = row()
        .id(line_id)
        .grow(1.0)
        .min_w(0.0)
        .h(40.0)
        .px(14.0)
        .gap(8.0)
        .radius(20.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.1 + 0.06 * lit))
        .opacity(peek)
        .child(icon("lyrics", 14.0, Color::WHITE.with_alpha(0.7)))
        .child(text(label, bold(13.5, Color::WHITE.with_alpha(0.92)).lines(1)).min_w(0.0));
    let sleep = shell.sleep_timer.badge().map(|badge| {
        row().h(40.0).px(12.0).gap(6.0).radius(20.0).align_center().no_shrink().bg(Color::WHITE.with_alpha(0.14)).child(icon("clock", 13.0, Color::WHITE)).child(text(badge, bold(12.5, Color::WHITE)))
    });
    let words_on = shell.lyrics_open && !shell.queue_open;
    let switch = row()
        .p(3.0)
        .gap(2.0)
        .radius(22.0)
        .no_shrink()
        .bg(Color::WHITE.with_alpha(0.1))
        .child(segment(ui, id("fpp-lyrics"), "lyrics", words_on))
        .child(segment(ui, id("fp-queue"), "queue", shell.queue_open));
    row().w_full().h_full().gap(10.0).align_center().child_opt(sleep).child(line).child(switch)
}

fn segment<'a>(ui: &mut Ui, me: Id, glyph: &'static str, on: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.9);
    row()
        .id(me)
        .size(46.0, 34.0)
        .radius(17.0)
        .center()
        .bg(if on { Color::WHITE.with_alpha(0.92) } else { Color::WHITE.with_alpha(0.08 * lit) })
        .scale(press)
        .child(icon(glyph, 16.0, if on { Color::BLACK } else { Color::WHITE }))
}

fn disc<'a>(ui: &mut Ui, me: Id, glyph: &'static str, on: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.9);
    row()
        .id(me)
        .size(36.0, 36.0)
        .radius(18.0)
        .center()
        .no_shrink()
        .bg(if on { Color::WHITE.with_alpha(0.9) } else { Color::WHITE.with_alpha(0.14 + 0.08 * lit) })
        .scale(press)
        .child(icon(glyph, 16.0, if on { Color::BLACK } else { Color::WHITE }))
}
