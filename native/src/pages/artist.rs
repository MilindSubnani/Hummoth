// an artist's page: their name over their moving banner or their photo in its rings, then their songs and releases, and who they are

use super::sections::Look;
use super::shelves::{self, Frame};
use super::Covers;
use crate::backend::ArtistData;
use crate::canvas::{apple_art, apple_art_format, ArtistEditorial};
use crate::gfx::{Fill, ImageId, Rect};
use crate::shell::moth;
use crate::theme::{bold, font, title, LIFT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, Id, image, paint, row, sub, text, text_raw, El, Painter, Ui};
use crate::widgets::{back_button, bounce, go_with, heading, icon_button};
use mochy_core::youtube::models::{ArtistPage, SongItem, YTItem};

// artist shelves keep their scroll ids apart from home's
const SHELF_BASE: usize = 700;

pub struct ArtistView {
    pub id: String,
    pub name: String,
    pub loaded: Option<Result<ArtistData, String>>,
    // stored apart from loaded so apple music's logo, banner and bio never get dropped if they land before youtube
    pub apple: Option<ArtistEditorial>,
}

pub enum ArtistAction {
    None,
    Back,
    Retry,
    Play(Vec<SongItem>, bool),
    Radio,
    Open(YTItem),
}

impl ArtistView {
    // its own place on the page, kept while another artist is looked at
    pub fn rows(&self) -> Id {
        id(&format!("artist {}", self.id))
    }

    pub fn new(id: String, name: String) -> Self {
        Self { id, name, loaded: None, apple: None }
    }

    pub fn editorial(&self) -> Option<&ArtistEditorial> {
        self.apple.as_ref().or_else(|| self.loaded.as_ref()?.as_ref().ok()?.apple.as_ref())
    }

    // the songs the play and shuffle buttons start
    pub fn songs(&self) -> Vec<SongItem> {
        let Some(Ok(data)) = &self.loaded else { return Vec::new() };
        artist_songs(&data.page)
    }

    // the link to the moving banner, if apple music or its fallback has one
    pub fn video(&self) -> Option<&str> {
        self.editorial()?.preferred_video()
    }

    pub fn hero_height(area_h: f32) -> f32 {
        (area_h * 0.44).clamp(300.0, 380.0)
    }

    // a still for behind the name, quantized so window resizes reuse the same cached banner
    fn still(&self, w: f32, h: f32) -> Option<String> {
        if let Some(t) = self.editorial().and_then(|a| a.preview_frame.as_deref().or(a.banner.as_deref())) {
            let rw = ((w * 2.0).ceil() as u32).div_ceil(128).saturating_mul(128).clamp(512, 1920);
            let rh = ((h * 2.0).ceil() as u32).div_ceil(128).saturating_mul(128).clamp(384, 1080);
            return Some(apple_art(t, rw, rh));
        }
        let Some(Ok(data)) = &self.loaded else { return None };
        data.page.banner.clone().or_else(|| data.page.artist.thumbnail.clone())
    }

    // apple's transparent artist name wordmark fitted cleanly without cropping, matching the phone's artist header
    fn logo(&self, covers: &mut Covers<'_>) -> Option<(ImageId, f32, f32)> {
        let apple = self.editorial()?;
        let tpl = apple.logo.as_deref()?;
        let hinted = apple.logo_aspect.unwrap_or(3.0).clamp(0.6, 12.0);
        let req_w = 900u32;
        let req_h = (req_w as f32 / hinted).round().max(1.0) as u32;
        let url = apple_art_format(tpl, req_w, req_h, "png");
        let max_w = 360.0f32;
        let max_h = 84.0f32;
        let (img, real_aspect) = covers.get_fit(&url, max_w, max_h)?;
        let aspect = real_aspect.clamp(0.6, 12.0);
        let (w, h) = if max_w / max_h > aspect { (max_h * aspect, max_h) } else { (max_w, max_w / aspect) };
        Some((img, w, h))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn view<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, frame: &Frame, area: Rect, live: Option<ImageId>, live_fade: f32) -> (El<'a>, ArtistAction) {
        let mut action = ArtistAction::None;
        if ui.clicked(id("artist-back")) {
            action = ArtistAction::Back;
        }
        if ui.clicked(id("artist-retry")) {
            action = ArtistAction::Retry;
        }
        if ui.clicked(id("artist-play")) {
            action = ArtistAction::Play(self.songs(), false);
        }
        if ui.clicked(id("artist-shuffle")) {
            action = ArtistAction::Play(self.songs(), true);
        }
        if ui.clicked(id("artist-radio")) {
            action = ArtistAction::Radio;
        }
        let hero_h = Self::hero_height(area.h);
        let scroll = ui.scroll_offset(self.rows());
        let still = self.still(area.w, hero_h).and_then(|url| covers.get(&url, area.w, hero_h));
        let logo = self.logo(covers);
        let thumb = match &self.loaded {
            Some(Ok(d)) => d.page.artist.thumbnail.clone(),
            _ => None,
        };
        let wide = frame.width >= 600.0;
        let r = (area.w * 0.4).min(hero_h * 0.46);
        let photo = thumb.as_deref().and_then(|u| covers.get(u, r * 2.0, r * 2.0));
        let time = ui.time();
        let moving = still.is_some() || live.is_some();
        if !moving {
            ui.keep_moving();
        }

        // their moving banner or its still melting into the page, or their photo in the middle of its own rings
        let backdrop = paint(move |p: &mut Painter<'_>, a: Rect| {
            let look = moth::colours(p.scene);
            p.scene.push_clip(a, 0.0);
            if moving {
                let pic = Rect::new(a.x, a.y + scroll * 0.35, a.w, a.h);
                // it fades out by itself, so whatever light the page has there shows through
                let melt = Some(((a.x, a.bottom()), (a.x, a.y + a.h * 0.3)));
                if let Some(s) = still.filter(|_| live_fade < 0.999) {
                    p.scene.image_ramped(s, pic, 1.0, [melt, None]);
                }
                if let Some(v) = live {
                    draw_cover(p, v, pic, 16.0 / 9.0, if still.is_some() { live_fade } else { 1.0 }, melt);
                }
                p.scene.fill(a, 0.0, Fill::Linear { from: (0.0, a.y), to: (0.0, a.y + 120.0), start: look.deep.with_alpha(0.5), end: look.deep.with_alpha(0.0) });
                p.scene.fill(a, 0.0, Fill::Radial { center: (a.x + a.w * 0.2, a.bottom()), radius: (a.w * 0.8, a.h * 0.6), inner: look.deep.with_alpha(0.55), outer: look.deep.with_alpha(0.0), eased: true });
            } else {
                let c = (a.x + a.w * 0.68, a.y + a.h * 0.46);
                for k in 0..24 {
                    let ring = r + 11.0 + k as f32 * 11.0 + (time * 1.1 - k as f32 * 0.35).sin() * 3.0;
                    p.scene.stroke(Rect::new(c.0 - ring, c.1 - ring, ring * 2.0, ring * 2.0), ring, if k % 4 == 0 { 1.8 } else { 1.0 }, look.figure.with_alpha(0.4 * (1.0 - k as f32 / 25.0)));
                }
                moth::disc(p.scene, &[photo.map(|tex| (tex, 1.0))], c, r, 0.0);
            }
            p.scene.pop_clip();
        })
        .absolute(Some(0.0), Some(0.0), None, Some(0.0))
        .h(hero_h);

        let (subscribers, listeners) = match &self.loaded {
            Some(Ok(d)) => (d.page.subscribers.clone(), d.page.monthly_listeners.clone()),
            _ => (None, None),
        };
        let line = [subscribers, listeners].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let logo_fade = ui.flag(sub(id("artist-logo-fade"), id(&self.id)), logo.is_some(), 0.35);
        let name = match logo {
            Some((img, lw, lh)) => image(img).size(lw, lh).no_shrink().opacity(logo_fade),
            None => text_raw(self.name.as_str(), title(if wide { 60.0 } else { 44.0 }, TEXT).lines(2)),
        };
        let words = col()
            .absolute(None, Some(frame.gutter), Some(4.0), Some(frame.content_x))
            .child(name)
            .child_if(!line.is_empty(), || text(line, font(15.5, TEXT_SECONDARY).lines(1)).margin(6.0, 0.0, 0.0, 0.0));
        let hero = div().w_full().h(hero_h).no_shrink().child(backdrop).child(words);
        let buttons = row().w_full().gap(4.0).pad(18.0, frame.gutter, 14.0, frame.content_x)
            .child(go_with(ui, id("artist-play"), Some("play"), "Play", true))
            .child_if(!wide, || div().grow(1.0))
            .child(icon_button(ui, id("artist-shuffle"), "shuffle", (23.0, 23.0), 48.0, 1.0))
            .child(icon_button(ui, id("artist-radio"), "radio", (23.0, 23.0), 48.0, 1.0));

        let mut page = col().scroll_y(self.rows()).no_scrollbar().w_full().h_full().child(hero).child(buttons);
        match &self.loaded {
            None => page = page.child(text("Opening...", font(15.5, TEXT_SECONDARY)).margin(16.0, 0.0, 0.0, frame.content_x)),
            Some(Err(message)) => {
                let retry = row().child(go_with(ui, id("artist-retry"), None, "Try again", true));
                page = page.child(col().gap(16.0).pad(16.0, frame.gutter, 0.0, frame.content_x).child(text(crate::i18n::tr(message.clone().into()), font(16.0, TEXT_SECONDARY))).child(retry));
            }
            Some(Ok(data)) => {
                for (i, section) in data.page.sections.iter().enumerate() {
                    if section.items.is_empty() {
                        continue;
                    }
                    page = page.child(shelves::shelf(ui, covers, section, Look::Auto, SHELF_BASE + i, frame, None));
                }
                page = page.child(self.about(ui, covers, data, frame, &mut action)).child(div().h(frame.bottom).no_shrink());
            }
        }
        let back = back_button(ui, id("artist-back")).absolute(Some(frame.top), None, None, Some(frame.content_x));
        (div().w_full().h_full().child(page).child(back), action)
    }

    // what's new from them and who they are
    fn about<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, data: &'a ArtistData, frame: &Frame, action: &mut ArtistAction) -> El<'a> {
        let apple = self.editorial();
        let bio = apple.and_then(|a| a.bio.clone()).or_else(|| data.page.description.clone()).unwrap_or_else(|| format!("{} on YouTube Music.", self.name));
        // a page, not a book: the first paragraph says who they are
        let bio = bio.split('\n').map(str::trim).find(|p| !p.is_empty()).unwrap_or_default().to_string();

        // youtube's newest album or single when it has one since that's what can open, and apple's details fill in the rest
        let latest_item = data.page.sections.iter().filter(|s| s.items.iter().any(|i| matches!(i, YTItem::Album(_)))).flat_map(|s| s.items.iter()).find(|i| matches!(i, YTItem::Album(_)));
        let apple_latest = apple.and_then(|a| a.latest.clone());
        let me = id("artist-latest");
        let press = bounce(ui, me, 1.0, 0.98);
        if ui.clicked(me) {
            if let Some(item) = latest_item {
                *action = ArtistAction::Open(item.clone());
            }
        }
        let (name, detail, cover) = match (latest_item, &apple_latest) {
            (Some(YTItem::Album(a)), apple) => {
                let kind = apple.as_ref().map(|r| if r.single { "Single" } else { "Album" }).unwrap_or("Album");
                let when = apple.as_ref().and_then(|r| r.date.clone()).or_else(|| a.year.map(|y| y.to_string())).unwrap_or_default();
                (a.title.clone(), if when.is_empty() { kind.to_string() } else { format!("{kind} · {when}") }, Some(a.thumbnail.clone()))
            }
            (_, Some(r)) => (r.name.clone(), r.date.clone().unwrap_or_default(), r.artwork.as_deref().map(|t| apple_art(t, 300, 300))),
            _ => (String::new(), String::new(), None),
        };
        let mut out = col().w_full().no_shrink().pad(0.0, frame.gutter, 24.0, frame.content_x);
        if !name.is_empty() {
            let art = match cover.as_deref().and_then(|u| covers.get(u, 84.0, 84.0)) {
                Some(img) => image(img).size(84.0, 84.0).radius(crate::theme::cover_corner(8.0)).no_shrink(),
                None => div().size(84.0, 84.0).radius(crate::theme::cover_corner(8.0)).bg(LIFT).no_shrink(),
            };
            let words = col().grow(1.0).min_w(0.0).child(text_raw(name, bold(17.0, TEXT).lines(2))).child(text(detail, font(15.0, TEXT_SECONDARY).lines(1)));
            out = out.child(heading("Latest Release")).child(row().id(me).w_full().gap(18.0).margin(12.0, 0.0, 30.0, 0.0).scale(press).child(art).child(words));
        }
        out.child(heading("About")).child(text(bio, font(16.0, TEXT_SECONDARY).line_height(1.45)).max_w(620.0).margin(10.0, 0.0, 0.0, 0.0))
    }
}

// an artist's songs for play and shuffle, from the first section that has songs in it
pub fn artist_songs(page: &ArtistPage) -> Vec<SongItem> {
    page.sections
        .iter()
        .find_map(|s| {
            let songs: Vec<SongItem> = s.items.iter().filter_map(|i| if let YTItem::Song(x) = i { Some(x.clone()) } else { None }).collect();
            (!songs.is_empty()).then_some(songs)
        })
        .unwrap_or_default()
}

// a video frame cropped from the middle to fill the rect, like css object-fit cover
fn draw_cover(p: &mut Painter<'_>, img: ImageId, r: Rect, aspect: f32, alpha: f32, melt: Option<((f32, f32), (f32, f32))>) {
    let want = r.w / r.h.max(1.0);
    let uv = if want > aspect {
        let v = aspect / want;
        [0.0, 0.5 - v * 0.5, 1.0, 0.5 + v * 0.5]
    } else {
        let u = want / aspect;
        [0.5 - u * 0.5, 0.0, 0.5 + u * 0.5, 1.0]
    };
    p.scene.image_uv_ramped(img, r, uv, alpha, [melt, None]);
}
