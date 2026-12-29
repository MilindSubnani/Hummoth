// the queue in the full player in the lyrics' place, what already played, the song playing now, then what plays next with shuffle and repeat beside it

use super::Shell;
use crate::gfx::Color;
use crate::theme::{bold, font, title, ACCENT, HOVER, LIFT, PANEL, SURFACE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, row, sub, text, Curve, El, Id, Ui};
use crate::widgets::{bounce, hover, word_button};

// how many songs either side of the current one the list shows
const SHOWN: usize = 60;
const HISTORY: usize = 30;
const THUMB: f32 = 48.0;
const GAP: f32 = 2.0;

// a row is its cover plus its padding, and rows sit this far apart, which is what a drag counts in
const PITCH: f32 = THUMB + 12.0 + GAP;


// one song as the list shows it, its spot in the queue and a key from its id that a drag's slide follows
struct Shown {
    at: usize,
    key: Id,
    title: String,
    artist: String,
    thumbnail: String,
}

// whether the list has been put on the playing song since the queue opened
#[derive(Default)]
struct Placed(bool);

// top is how far down the list starts, and bottom keeps the last rows clear of the corner buttons
pub(super) fn view<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, top: f32, bottom: f32) -> El<'a> {
    // the clear and cross clicks land before the rows are built, so the list shows the queue as it is now
    if ui.clicked(id("fpq-clear")) {
        shell.clear_history();
    }
    if let Some(i) = (shell.index + 1..shell.queue.len()).find(|i| ui.clicked(id_at("fpq-remove", *i))) {
        shell.remove_from_queue(i);
    }
    if ui.clicked(id("fpq-dj")) {
        shell.dj_this_queue();
    }
    let list_id = id("fpq-list");
    let after = shell.index + 1;
    let ahead = shell.queue.len().saturating_sub(after).min(SHOWN);
    let drag = ui.reorder(list_id, ahead, PITCH, |k| id_at("fpq-grip", after + k));
    if let Some((from, to, _)) = drag.dropped {
        shell.move_in_queue(after + from, after + to);
    }

    let pick = |from: usize, to: usize| -> Vec<Shown> {
        shell.queue.iter().enumerate().take(to).skip(from).map(|(i, s)| Shown { at: i, key: id(&s.id), title: s.title.clone(), artist: s.artist_names(), thumbnail: shell.backend.downloads.song_cover(s) }).collect()
    };
    let history = pick(shell.index.saturating_sub(HISTORY), shell.index);
    let now = pick(shell.index, shell.index + 1);
    let upcoming = pick(after, after + SHOWN);

    let mut list = col().scroll_y(list_id).grow(1.0).min_h(0.0).gap(GAP).pad(0.0, 24.0, bottom, 0.0);
    if !history.is_empty() {
        list = list.child(heading("Played before", Some(clear_button(ui))));
        for item in history {
            list = list.child(song_row(shell, ui, scale, item, 0.55, false, None));
        }
    }
    let now_id = sub(list_id, 1);
    list = list.child(div().id(now_id).child(heading("Now playing", None)));
    for item in now {
        list = list.child(song_row(shell, ui, scale, item, 1.0, true, None));
    }
    let toggles = row().gap(8.0).child(toggle(ui, id("fpq-shuffle"), "shuffle", shell.shuffle)).child(toggle(ui, id("fpq-repeat"), if shell.repeat == super::playback::REPEAT_ONE { "repeatOne" } else { "repeat" }, shell.repeat != super::playback::REPEAT_OFF));
    list = list.child(heading("Up next", Some(toggles)));
    if !shell.dj.on() && shell.steer.is_none() && !upcoming.is_empty() {
        list = list.child(row().child(crate::widgets::go_with(ui, id("fpq-dj"), Some("dj"), "Let the DJ mix this queue", false).h(46.0)).margin(0.0, 0.0, 10.0, 6.0));
    }
    if upcoming.is_empty() {
        list = list.child(text("Nothing's queued after this song yet.", font(16.0, TEXT_SECONDARY)).margin(4.0, 0.0, 0.0, 6.0));
    }
    for (k, item) in upcoming.into_iter().enumerate() {
        let shift = ui.reorder_shift(&drag, k, item.key, PITCH);
        list = list.child(song_row(shell, ui, scale, item, 1.0, false, Some((shift, drag.lifts(k)))));
    }
    place_on_now(ui, shell.queue_open, list_id, now_id);
    col().w_full().h_full().pad(top, 0.0, 0.0, 0.0).child(list)
}

// the first time the queue shows after opening, it lands with the playing song at the top and history a scroll up
fn place_on_now(ui: &mut Ui, open: bool, list: Id, now: Id) {
    let memory = sub(list, 2);
    if !open {
        ui.memory::<Placed>(memory).0 = false;
        return;
    }
    if ui.memory::<Placed>(memory).0 {
        return;
    }
    let (Some(view), Some(at)) = (ui.rect(list), ui.rect(now)) else { return };
    let offset = ui.scroll_offset(list);
    ui.scroll_to(list, (at.y - view.y + offset).max(0.0));
    ui.memory::<Placed>(memory).0 = true;
}

fn heading<'a>(words: &'static str, side: Option<El<'a>>) -> El<'a> {
    row().justify_between().align_center().h(48.0).margin(14.0, 0.0, 2.0, 6.0).child(text(words, title(18.0, TEXT))).child_opt(side)
}

// one song with its cover, name and artist, the playing one sits lit and what already played sits back a little, and one still to come has a grip and a cross under the pointer
fn song_row<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, item: Shown, alpha: f32, playing: bool, upcoming: Option<(f32, bool)>) -> El<'a> {
    let Shown { at: i, title, artist, thumbnail, .. } = item;
    let me = id_at("fpq-row", i);
    if ui.context_clicked(me) {
        if let Some(song) = shell.queue.get(i).cloned() {
            super::sheet::open_queued(shell, song, i, me, ui.input.pointer);
        }
    }
    let lit = hover(ui, me);
    let picture = shell.images.get(&shell.backend, &thumbnail, THUMB, THUMB, scale);
    let art = div()
        .size(THUMB, THUMB)
        .no_shrink()
        .radius(crate::theme::cover_corner(8.0))
        .bg(SURFACE)
        .clip()
        .child_opt(picture.map(|p| image(p).size(THUMB, THUMB)))
        .child_if(playing, || div().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().bg(Color::BLACK.with_alpha(0.45)).child(icon("graphicEq", 20.0, ACCENT)));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(title, bold(16.0, if playing { ACCENT } else { TEXT }).lines(1)).min_w(0.0))
        .child(text(artist, font(14.5, TEXT_SECONDARY).lines(1)).min_w(0.0));
    let mut r = row()
        .id(me)
        .gap(14.0)
        .p(6.0)
        .radius(12.0)
        .align_center()
        .opacity(alpha + (1.0 - alpha) * lit)
        .bg(LIFT.with_alpha(LIFT.a * 0.7 * lit))
        .child(art)
        .child(words);
    let Some((shift, lifted)) = upcoming else { return r };
    // the buttons stay while the pointer is on them, since that takes the hover off the row itself, and a finger never hovers so a phone always shows them
    let over = shell.phone || ui.pointer_in(me) || lifted;
    let shown = ui.anim(sub(me, 3), if over { 1.0 } else { 0.0 }, HOVER, Curve::Ease);
    if shown > 0.01 {
        r = r.child(small_button(ui, id_at("fpq-remove", i), "close", shown));
        // the steered phone can't be told a new order, so there's nothing to drag
        if shell.steer.is_none() {
            r = r.child(small_button(ui, id_at("fpq-grip", i), "list", shown));
        }
    }
    if lifted {
        r = r.bg(PANEL).shadow(10.0, 24.0, Color::BLACK.with_alpha(0.4)).scale(1.02).opacity(1.0);
    }
    r.offset(0.0, shift)
}

// a small mark that fades in with its row
fn small_button<'a>(ui: &mut Ui, me: Id, glyph: &'static str, shown: f32) -> El<'a> {
    let lit = hover(ui, me);
    row().id(me).size(36.0, 44.0).no_shrink().center().opacity(shown).child(icon(glyph, 18.0, TEXT_SECONDARY.lerp(TEXT, lit)))
}

// forgets what already played
fn clear_button<'a>(ui: &mut Ui) -> El<'a> {
    word_button(ui, id("fpq-clear"), "Clear", false)
}

// shuffle or repeat beside the heading, in the song's colour with a dot under it while it's on
fn toggle<'a>(ui: &mut Ui, me: Id, glyph: &'static str, on: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.06, 0.92);
    let t = ui.flag(sub(me, 4), on, 0.24);
    row().id(me).size(40.0, 44.0).center().scale(press).child(icon(glyph, 20.0, TEXT_SECONDARY.lerp(TEXT, lit).lerp(ACCENT, t)))
        .child(div().absolute(None, Some(18.0), Some(4.0), Some(18.0)).h(4.0).radius(2.0).bg(ACCENT.with_alpha(t)))
}
