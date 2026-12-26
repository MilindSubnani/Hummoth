// an album or a playlist: its record sliding out of the sleeve or its covers dealt out, then its songs

use super::shelves::Frame;
use super::{Covers, Opened};
use crate::backend::{Collection, CollectionId};
use crate::gfx::{Color, Rect};
use crate::shell::moth;
use crate::theme::{bold, font, title, ACCENT, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, text_raw, El, Reorder, Ui};
use crate::widgets::{go_with, hover, icon_button, page_top};

const INDEX_W: f32 = 28.0;
// how tall a song's row is
const STRIDE: f32 = 64.0;
const LIFTED: Color = Color::hex(0x2a2a2e);

pub struct CollectionPage {
    pub opened: Opened,
    pub loaded: Option<Result<Collection, String>>,
    // one of your own playlists, whose songs can be dragged into a new order
    pub editable: bool,
}

pub enum Action {
    None,
    Play(usize),
    Shuffle,
    Download,
    // the whole list mixed by the dj, its own menu, and its name and picture changed
    Dj,
    More,
    Edit,
    Back,
    Retry,
    // a song's menu, from its ••• (anchored there) or a right click (at the pointer)
    Menu(usize, bool),
}

impl CollectionPage {
    pub fn new(opened: Opened) -> Self {
        Self { opened, loaded: None, editable: false }
    }

    // reads a drag on your own playlist's rows, and a drop moves the song on the page at once so this frame already draws the new order, handing back the song and the one whose spot it took
    pub fn reorder(&mut self, ui: &mut Ui) -> (Reorder, Option<(String, String)>) {
        let count = self.collection().map_or(0, |c| c.songs.len());
        if !self.editable || count == 0 {
            return (Reorder::default(), None);
        }
        let drag = ui.reorder(id("collection-rows"), count, STRIDE, |i| id_at("collection-grip", i));
        let Some((from, to, _)) = drag.dropped else { return (drag, None) };
        let Some(Ok(collection)) = self.loaded.as_mut() else { return (drag, None) };
        let moved = (collection.songs[from].id.clone(), collection.songs[to].id.clone());
        let song = collection.songs.remove(from);
        collection.songs.insert(to, song);
        (drag, Some(moved))
    }

    fn collection(&self) -> Option<&Collection> {
        self.loaded.as_ref().and_then(|r| r.as_ref().ok())
    }

    pub fn cover(&self) -> Option<&str> {
        self.collection().and_then(|c| c.cover.as_deref()).or(self.opened.cover.as_deref())
    }

    pub fn songs(&self) -> &[mochy_core::youtube::models::SongItem] {
        self.collection().map_or(&[], |c| c.songs.as_slice())
    }

    // playing is the song playing now, if any, so its row and the play pill can show it
    #[allow(clippy::too_many_arguments)]
    pub fn view<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, frame: &Frame, area: Rect, playing: Option<&str>, sounding: bool, drag: &Reorder) -> (El<'a>, Action) {
        let mut action = Action::None;
        if ui.clicked(id("collection-back")) {
            action = Action::Back;
        }
        if ui.clicked(id("collection-play")) {
            action = Action::Play(0);
        }
        if ui.clicked(id("collection-retry")) {
            action = Action::Retry;
        }
        let usable = (frame.width - frame.content_x - frame.gutter).max(240.0);
        let wide = usable >= 560.0;
        let show_album = usable >= 720.0 && matches!(self.opened.id, CollectionId::Playlist(_));
        let album_w = (usable * 0.24).clamp(130.0, 230.0);
        let (name, subtitle) = match self.collection() {
            Some(c) => (c.title.as_str(), c.subtitle.as_str()),
            None => (self.opened.title.as_str(), ""),
        };
        let mine = self.songs().iter().any(|s| Some(s.id.as_str()) == playing);
        let sounding_here = mine && sounding;

        let mut buttons = row().w_full().gap(4.0).margin(18.0, 0.0, 0.0, 0.0)
            .child(go_with(ui, id("collection-play"), Some(if sounding_here { "pause" } else { "play" }), if sounding_here { "Pause" } else { "Play" }, true));
        if !wide {
            buttons = buttons.child(div().grow(1.0));
        }
        let can_download = matches!(self.opened.id, CollectionId::Playlist(_)) && self.collection().is_some_and(|c| !c.songs.is_empty() || c.continuation.is_some());
        let does = [
            ("collection-shuffle", "shuffle", Action::Shuffle),
            ("collection-download", "download", Action::Download),
            ("collection-dj", "dj", Action::Dj),
            ("collection-sheet", "more", Action::More),
        ];
        for (me, glyph, act) in does {
            if me == "collection-download" && !can_download {
                continue;
            }
            if ui.clicked(id(me)) {
                action = act;
            }
            buttons = buttons.child(icon_button(ui, id(me), glyph, (23.0, 23.0), 48.0, 1.0));
        }

        let words = col()
            .w_full()
            .min_w(0.0)
            .child(text_raw(name, title(if wide { 36.0 } else { 29.0 }, TEXT).lines(3)))
            .child_if(!subtitle.is_empty(), || text_raw(subtitle, font(15.5, TEXT_SECONDARY).lines(2)).margin(8.0, 0.0, 0.0, 0.0))
            .child(buttons);
        let mut right = Vec::new();
        if self.editable {
            if ui.clicked(id("collection-edit")) {
                action = Action::Edit;
            }
            right.push(icon_button(ui, id("collection-edit"), "edit", (22.0, 22.0), 44.0, 1.0));
        }
        let top = page_top(ui, id("collection-back"), right);
        let (art, art_h) = match &self.opened.id {
            CollectionId::Album(_) => self.sleeve(ui, covers, if wide { 270.0 } else { usable.min(300.0) }, sounding_here),
            CollectionId::Playlist(_) => self.fan(covers, if wide { 150.0 } else { 104.0 }),
        };
        let hero = if wide {
            row().w_full().gap(36.0).child(art).child(words.w(0.0).grow(1.0))
        } else {
            col().w_full().gap(22.0).align_start().child(art).child(words)
        };
        let hero_block = col().id(id("collection-hero")).w_full().no_shrink().pad(0.0, 0.0, 18.0, 0.0).child(top).child(hero);
        // the rows start under it, however many lines the name took last frame
        let measured = ui.rect(id("collection-hero")).map_or(art_h + if wide { 62.0 } else { 250.0 }, |r| r.h);

        let view = self.rows(ui, covers, frame, hero_block, frame.top + measured, area.h, show_album, album_w, playing, drag, &mut action);
        (view, action)
    }

    // an album's sleeve with its record slid half out, turning while it plays
    fn sleeve<'a>(&self, ui: &mut Ui, covers: &mut Covers<'_>, w: f32, playing: bool) -> (El<'a>, f32) {
        let side = w * 0.74;
        let cover = self.cover().and_then(|u| covers.get(u, side, side));
        if playing {
            ui.keep_moving();
        }
        let turn = if playing { ui.time() * 0.7 } else { 0.0 };
        let out = ui.anim(id("collection-record"), 1.0, 0.7, crate::ui::Curve::Ios);
        let record = paint(move |p, r| {
            let radius = side * 0.46;
            let center = (r.x + side * 0.5 + (r.w - radius - side * 0.5) * out, r.y + side * 0.5);
            let disc = Rect::new(center.0 - radius, center.1 - radius, radius * 2.0, radius * 2.0);
            p.scene.soft(disc.translate(0.0, 10.0), radius, 16.0, Color::BLACK.with_alpha(0.4));
            p.scene.fill(disc, radius, Color::hex(0x0d0a14));
            for k in 0..15 {
                let groove = radius * (0.42 + k as f32 * 0.038);
                p.scene.stroke(Rect::new(center.0 - groove, center.1 - groove, groove * 2.0, groove * 2.0), groove, 0.8, Color::rgba(1.0, 1.0, 1.0, if k % 5 == 0 { 0.13 } else { 0.06 }));
            }
            moth::disc(p.scene, &[cover.map(|c| (c, 1.0))], center, radius * 0.36, turn);
            p.scene.soft(Rect::new(r.x, r.y + 14.0, side, side), 4.0, 20.0, Color::BLACK.with_alpha(0.45));
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
        let front = match cover {
            Some(tex) => image(tex).size(side, side).radius(crate::theme::cover_corner(6.0)),
            None => row().size(side, side).radius(crate::theme::cover_corner(6.0)).center().bg(LIFT).child(icon("album", 40.0, TEXT_SECONDARY)),
        };
        (div().size(w, side).no_shrink().child(record).child(front), side)
    }

    // a playlist's covers dealt out in a row, its own first
    fn fan<'a>(&self, covers: &mut Covers<'_>, size: f32) -> (El<'a>, f32) {
        let mut urls: Vec<&str> = Vec::new();
        for url in self.cover().into_iter().chain(self.songs().iter().map(|s| s.thumbnail.as_str())) {
            if !url.is_empty() && !urls.contains(&url) {
                urls.push(url);
            }
            if urls.len() == 4 {
                break;
            }
        }
        let pictures: Vec<_> = urls.into_iter().map(|u| covers.get(u, size, size)).collect();
        let step = size * 0.67;
        let w = size + step * pictures.len().saturating_sub(1) as f32;
        let fan = paint(move |p, r| {
            for (i, picture) in pictures.iter().enumerate() {
                moth::disc(p.scene, &[picture.map(|tex| (tex, 1.0))], (r.x + size * 0.5 + step * i as f32, r.y + size * 0.5), size * 0.5, 0.0);
            }
        });
        (fan.size(w, size).no_shrink(), size)
    }

    #[allow(clippy::too_many_arguments)]
    fn rows<'a>(
        &'a self,
        ui: &mut Ui,
        _covers: &mut Covers<'_>,
        frame: &Frame,
        hero_block: El<'a>,
        head_h: f32,
        viewport_h: f32,
        show_album: bool,
        album_w: f32,
        playing: Option<&str>,
        drag: &Reorder,
        action: &mut Action,
    ) -> El<'a> {
        let list_id = id("collection-rows");
        let list = col()
            .scroll_y(list_id)
            .w_full()
            .h_full()
            .no_scrollbar()
            .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
            .child(hero_block);
        match &self.loaded {
            None => {
                let block = |w: f32| div().h(12.0).w(w).radius(6.0).bg(LIFT);
                list.children((0..10).map(|i| row().h(STRIDE).gap(20.0).no_shrink().opacity(1.0 - i as f32 * 0.09).child(block(14.0)).child(block(180.0))))
            }
            Some(Err(message)) => list
                .child(text_raw(crate::i18n::tr(message.as_str().into()), font(16.0, TEXT_SECONDARY)).margin(12.0, 0.0, 16.0, 0.0))
                .child(row().child(go_with(ui, id("collection-retry"), None, "Try again", true))),
            Some(Ok(collection)) => {
                let count = collection.songs.len();
                let stride = STRIDE;
                let scroll_y = ui.scroll_offset(list_id);
                let start = (((scroll_y - head_h) / stride).floor() as isize - 3).clamp(0, count as isize) as usize;
                let end = (((scroll_y - head_h + viewport_h) / stride).ceil() as isize + 3).clamp(start as isize, count as isize) as usize;
                let mut list = list;
                if start > 0 {
                    list = list.child(div().h(start as f32 * stride).no_shrink());
                }
                for (i, song) in collection.songs[start..end].iter().enumerate().map(|(k, s)| (start + k, s)) {
                    let me = id_at("collection-row", i);
                    let more = id_at("collection-more", i);
                    if ui.clicked(me) {
                        *action = Action::Play(i);
                    }
                    if ui.clicked(more) {
                        *action = Action::Menu(i, false);
                    }
                    if ui.context_clicked(me) || ui.context_clicked(more) {
                        *action = Action::Menu(i, true);
                    }
                    let lit = hover(ui, me);
                    let current = Some(song.id.as_str()) == playing;
                    let (ink, quiet) = if current { (ACCENT, ACCENT) } else { (TEXT, TEXT_SECONDARY) };
                    let album = song.album.as_ref().map(|a| a.name.as_str()).unwrap_or("").to_string();
                    let mut line = row()
                        .id(me)
                        .w_full()
                        .h(STRIDE)
                        .gap(12.0)
                        .no_shrink()
                        .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.04 * lit)))
                        .child(text((i + 1).to_string(), font(16.0, quiet)).w(INDEX_W).no_shrink())
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text_raw(song.title.as_str(), bold(16.5, ink).lines(1)))
                                .child(text_raw(song.artist_names(), font(14.5, TEXT_SECONDARY).lines(1))),
                        )
                        .child_if(show_album, || text_raw(album, font(14.5, TEXT_SECONDARY).lines(1)).w(album_w).no_shrink())
                        .child(text(song.duration.map(clock).unwrap_or_default(), font(15.0, quiet).lines(1)).no_shrink())
                        .child(icon_button(ui, more, "more", (20.0, 20.0), 40.0, 0.76).margin(0.0, -10.0, 0.0, -6.0));
                    if self.editable {
                        let grip = id_at("collection-grip", i);
                        let grip_lit = hover(ui, grip);
                        line = line.child(row().id(grip).w(34.0).h(STRIDE).no_shrink().center().child(icon("list", 20.0, TEXT_SECONDARY.lerp(TEXT, grip_lit))));
                        let shift = ui.reorder_shift(drag, i, id(&song.id), STRIDE);
                        if drag.lifts(i) {
                            line = line.radius(12.0).bg(LIFTED).shadow(10.0, 24.0, Color::BLACK.with_alpha(0.45));
                        }
                        line = line.offset(0.0, shift);
                    }
                    list = list.child(line.child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE)));
                }
                if end < count {
                    list = list.child(div().h((count - end) as f32 * stride).no_shrink());
                }
                list
            }
        }
    }
}

fn clock(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}
