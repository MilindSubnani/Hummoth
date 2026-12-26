// the home page: a hello, what to play now as a big record, a night with the dj, then every row of picks

use super::artwork::CoverStyle;
use super::hero::{Hero, HeroAction, Personal};
use super::sections::{self, Layout, Look, Own, Row};
use super::shelves::{self, Frame};
use super::Covers;
use crate::backend::LOCAL_LIKED_ID;
use crate::shell::moth;
use crate::theme::{bold, font, title, ACCENT, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, paint, row, text, El, Ui};
use crate::widgets::{bounce, go, hover, list_row};
use mochy_core::library::{LibrarySnapshot, PlaylistSummary};
use mochy_core::recommend::RowKind;
use mochy_core::youtube::models::{FeedSection, HomePage, PlaylistItem, SongItem, YTItem};
use std::collections::HashMap;

const HELLO_H: f32 = 48.0;
const TONIGHT_H: f32 = 226.0;

pub enum Feed {
    Loading,
    Ready(HomePage),
    Failed,
}

pub struct Home {
    pub feed: Feed,
    pub hero: Hero,
    library: Option<LibrarySnapshot>,
    recommended: Recommended,
    // built once when the feed, library or recommendations change, never inside a frame
    rows: Vec<Row>,
    rows_built: bool,
    layout: Layout,
    // only a greeting on top in place of the big banner
    pub compact: bool,
}

// home's recommendation rows by kind as they arrive, put in the phone's order, and the video rows from the artists played most
#[derive(Default)]
struct Recommended {
    by_kind: HashMap<RowKind, Vec<FeedSection>>,
    categories: Vec<FeedSection>,
    // every row for the carousel, new releases from your artists first, then what grew from your songs, your genres and your artists
    picks: Vec<FeedSection>,
    live_shows: Vec<SongItem>,
    music_videos: Vec<SongItem>,
}

impl Home {
    pub fn new() -> Self {
        Self {
            feed: Feed::Loading,
            hero: Hero::new(greeting()),
            library: None,
            recommended: Recommended::default(),
            rows: Vec::new(),
            rows_built: false,
            layout: Layout::default(),
            compact: false,
        }
    }

    pub fn set_layout(&mut self, layout: Layout, compact: bool) {
        self.compact = compact;
        if self.layout != layout {
            self.layout = layout;
            self.rebuild_rows();
        }
    }

    // one kind of recommendation row landed, and an empty one is a failed request so the rows already shown stay
    pub fn set_recommended(&mut self, kind: RowKind, rows: Vec<FeedSection>) {
        if rows.is_empty() {
            return;
        }
        let r = &mut self.recommended;
        r.by_kind.insert(kind, rows);
        let of = |kind| r.by_kind.get(&kind).map_or(&[][..], Vec::as_slice);
        r.categories = sections::categories(of(RowKind::BecauseYouLike), of(RowKind::MoreLike), of(RowKind::YourGenre), of(RowKind::NewFromArtists), of(RowKind::NewGenre));
        let order = [RowKind::NewFromArtists, RowKind::BecauseYouLike, RowKind::YourGenre, RowKind::MoreLike, RowKind::NewGenre];
        r.picks = order.iter().flat_map(|&k| of(k).iter().cloned()).collect();
        self.rebuild_rows();
    }

    pub fn set_artist_videos(&mut self, live: Vec<SongItem>, music: Vec<SongItem>) {
        if !live.is_empty() {
            self.recommended.live_shows = live;
        }
        if !music.is_empty() {
            self.recommended.music_videos = music;
        }
        self.rebuild_rows();
    }

    // updates the hero greeting when the user sets a profile name in onboarding
    pub fn set_greeting_name(&mut self, name: &str) {
        let trimmed = name.trim();
        let next = if trimmed.is_empty() { greeting() } else { format!("Hello, {trimmed}") };
        self.hero.set_greeting(next);
    }

    // stores a new feed state and rebuilds the ordered rows once
    #[allow(dead_code)]
    pub fn set_feed(&mut self, feed: Feed) {
        self.feed = feed;
        self.rebuild_rows();
    }

    // stores a fresh library snapshot and rebuilds the ordered rows once
    #[allow(dead_code)]
    pub fn set_library(&mut self, snapshot: LibrarySnapshot) {
        self.library = Some(snapshot);
        self.rebuild_rows();
    }

    // drops what someone just asked not to be shown
    pub fn forget(&mut self, unwanted: impl Fn(&YTItem) -> bool) {
        let r = &mut self.recommended;
        let song = |s: &SongItem| !unwanted(&YTItem::Song(s.clone()));
        r.live_shows.retain(song);
        r.music_videos.retain(song);
        let feed = match &mut self.feed {
            Feed::Ready(page) => Some(&mut page.sections),
            _ => None,
        };
        for rows in feed.into_iter().chain(r.by_kind.values_mut()).chain([&mut r.picks]) {
            rows.iter_mut().for_each(|s| s.items.retain(|i| !unwanted(i)));
            rows.retain(|s| !s.items.is_empty());
        }
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        let sections = match &self.feed {
            Feed::Ready(page) => page.sections.as_slice(),
            _ => &[],
        };
        self.rows = arrange_rows(sections, self.library.as_ref(), &self.recommended);
        self.layout.apply(&mut self.rows);
        self.rows_built = true;
    }

    // the first cover on the page, which colours the wash until something's picked
    // updates the hero carousel cards, transitions, gacha spin, and swipe/click input
    pub fn update_hero(&mut self, ui: &Ui, current: Option<&SongItem>, playing: bool, time: f32) -> HeroAction {
        let page = match &self.feed {
            Feed::Ready(p) => Some(p),
            _ => None,
        };
        let personal = match &self.library {
            Some(lib) => Personal { recent: lib.recent_songs.first().or(lib.on_repeat.as_ref()), gacha: &lib.gacha_pool, picks: &self.recommended.picks },
            None => Personal { picks: &self.recommended.picks, ..Personal::default() },
        };
        self.hero.sync(page, current, personal, time);
        let scroll_y = ui.scroll_offset(id("home"));
        let scroll_p = (scroll_y / Hero::STAGE).clamp(0.0, 1.0);
        self.hero.update(ui, current, playing, scroll_p, time)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn view<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, frame: &Frame, viewport_h: f32, current: Option<&SongItem>, playing: bool, time: f32, face: El<'a>) -> El<'a> {
        let scroll_y = ui.scroll_offset(id("home"));
        let me = id("home-profile");
        let face = row().id(me).size(44.0, 44.0).center().no_shrink().margin(0.0, -4.0, 0.0, 0.0).scale(bounce(ui, me, 1.04, 0.92)).child(face);
        let hello = row().w_full().h(HELLO_H).gap(12.0).no_shrink().child(text(self.hero.greeting.clone(), title(if frame.width >= 600.0 { 38.0 } else { 31.0 }, TEXT).lines(1)).grow(1.0).min_w(0.0)).child(face);
        let hello = div().w_full().no_shrink().h(frame.top + HELLO_H + 18.0).pad(frame.top, frame.gutter, 18.0, frame.content_x).child(hello);
        let page = col().scroll_y(id("home")).no_scrollbar().w_full().h_full().pad(0.0, 0.0, frame.bottom, 0.0).child(hello);
        match &self.feed {
            Feed::Loading => page.child(tonight(ui, frame)).children((0..3).map(|i| skeleton_shelf(i, frame))),
            Feed::Failed => page.child(failed(ui, frame)).children(
                self.rows.iter().enumerate().map(|(i, row)| shelves::shelf(ui, covers, &row.section, row.look, i, frame, self.library.as_ref())),
            ),
            Feed::Ready(home) => {
                let page = if self.compact { page } else { page.child(self.hero.view(ui, covers, frame, scroll_y, current, playing, time)) };
                let page = page.child(tonight(ui, frame));
                let hero_h = frame.top + HELLO_H + 18.0 + if self.compact { 0.0 } else { Hero::STAGE } + TONIGHT_H;
                // only build shelves overlapping the viewport plus a generous overscan, replacing far ones with exact-height spacers
                let vis_top = scroll_y - 360.0;
                let vis_bot = scroll_y + viewport_h + 360.0;
                let mut y = hero_h;
                let mut body = col();
                if self.rows_built {
                    for (i, row) in self.rows.iter().enumerate() {
                        let h = shelves::shelf_height(&row.section, row.look);
                        if y + h >= vis_top && y <= vis_bot {
                            body = body.child(shelves::shelf(ui, covers, &row.section, row.look, i, frame, self.library.as_ref()));
                        } else {
                            body = body.child(div().w_full().h(h).no_shrink());
                        }
                        y += h;
                    }
                } else {
                    for (i, s) in home.sections.iter().enumerate() {
                        let h = shelves::shelf_height(s, Look::Auto);
                        if y + h >= vis_top && y <= vis_bot {
                            body = body.child(shelves::shelf(ui, covers, s, Look::Auto, i, frame, self.library.as_ref()));
                        } else {
                            body = body.child(div().w_full().h(h).no_shrink());
                        }
                        y += h;
                    }
                }
                page.child(body)
            }
        }
    }
}

// the way into a night with the dj, its line drawn the way such a night goes
fn tonight<'a>(ui: &mut Ui, frame: &Frame) -> El<'a> {
    let me = id("home-dj");
    let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.985));
    let words = col().grow(1.0).min_w(0.0)
        .child(text("Let the DJ take tonight", title(18.0, TEXT).lines(1)))
        .child(text("One hour, from your own songs", font(15.0, TEXT_SECONDARY).lines(1)).margin(3.0, 0.0, 0.0, 0.0));
    let night = paint(move |p, r| {
        let look = moth::colours(p.scene);
        let points: Vec<(f32, f32)> = (0..=48).map(|i| {
            let u = i as f32 / 48.0;
            // it climbs, breathes twice and comes home
            let high = 0.12 + 0.8 * (u * std::f32::consts::PI).sin().powf(0.8) * (0.82 + 0.18 * (u * 14.0).sin()) * (0.7 + 0.3 * u);
            (r.x + 1.0 + (r.w - 2.0) * u, r.bottom() - 4.0 - (r.h - 8.0) * high)
        }).collect();
        p.scene.path(&points, 2.0 + 0.6 * lit, look.figure);
    });
    let body = col().id(me).w_full().h(TONIGHT_H - 48.0).pad(20.0, 0.0, 0.0, 0.0).scale(press)
        .child(div().absolute(Some(0.0), Some(0.0), None, Some(0.0)).h(1.0).bg(LINE))
        .child(row().w_full().gap(16.0).align_end().child(words).child(text("Start", bold(16.0, ACCENT)).no_shrink()))
        .child(night.w_full().h(70.0).margin(12.0, 0.0, 0.0, 0.0));
    div().w_full().h(TONIGHT_H).no_shrink().pad(26.0, frame.gutter, 0.0, frame.content_x).child(body)
}

// a row's shape in plain blocks while the real one is on its way
fn skeleton_shelf<'a>(index: usize, frame: &Frame) -> El<'a> {
    let block = |w: f32, h: f32| div().size(w, h).no_shrink().radius(4.0).bg(LIFT);
    let mut cards = row().align_start().gap(16.0).pad(0.0, 0.0, 0.0, frame.content_x).clip();
    for _ in 0..8 {
        cards = cards.child(col().gap(10.0).child(block(148.0, 148.0).radius(crate::theme::cover_corner(8.0))).child(block(112.0, 12.0)).child(block(74.0, 10.0)));
    }
    col().pad(0.0, 0.0, 26.0, 0.0).opacity(1.0 - index as f32 * 0.25).child(block(150.0, 16.0).margin(12.0, 0.0, 22.0, frame.content_x)).child(cards)
}

// said plainly, with a way to try again and to the songs that need no internet
fn failed<'a>(ui: &mut Ui, frame: &Frame) -> El<'a> {
    let mut ways = col().w_full().margin(18.0, 0.0, 26.0, 0.0);
    for (me, glyph, name) in [("home-offline-downloads", "download", "Downloads"), ("home-offline-local", "folder", "Music on this device"), ("home-offline-library", "library", "Library")] {
        ways = ways.child(list_row(ui, id(me), Some(glyph), name, None, None));
    }
    col()
        .pad(18.0, frame.gutter, 0.0, frame.content_x)
        .child(icon("cloud", 40.0, ACCENT))
        .child(text("You're offline", title(26.0, TEXT)).margin(14.0, 0.0, 6.0, 0.0))
        .child(text("Songs on this device still play. The rest comes back when the internet does.", font(16.0, TEXT_SECONDARY)))
        .child(row().margin(20.0, 0.0, 0.0, 0.0).child(go(ui, id("home-retry"), "Try again", true)))
        .child(ways)
}

// says hello with the name from this computer's account, or a plain welcome when there's no name
fn greeting() -> String {
    let name = whoami::realname().ok().and_then(|n| n.split_whitespace().next().map(str::to_string)).unwrap_or_default();
    if name.is_empty() {
        "Welcome back".into()
    } else {
        format!("Hello, {name}")
    }
}

// fills the own sections from the library snapshot and the recommendations, and orders every home row the phone's way
fn arrange_rows(feed: &[FeedSection], library: Option<&LibrarySnapshot>, picked: &Recommended) -> Vec<Row> {
    let recommended = Own { categories: &picked.categories, live_shows: &picked.live_shows, music_videos: &picked.music_videos, ..Own::default() };
    let Some(snap) = library else {
        return sections::arrange(feed, &recommended);
    };
    let liked = (!snap.liked_songs.is_empty()).then(|| PlaylistItem {
        id: LOCAL_LIKED_ID.to_string(),
        title: "Liked songs".into(),
        author: None,
        song_count_text: Some(song_count(snap.liked_songs.len())),
        thumbnail: snap.liked_songs.first().map(|s| s.thumbnail.clone()).filter(|u| !u.is_empty()),
    });
    let pinned: Vec<YTItem> = snap.playlists.iter().filter(|p| p.is_pinned).map(|p| YTItem::Playlist(playlist_card(p))).collect();
    let most_played: Vec<SongItem> = snap.recap.top_songs.iter().map(|e| e.song.clone()).collect();
    let your_playlists: Vec<YTItem> = snap.playlists.iter().chain(&snap.device_playlists).map(|p| YTItem::Playlist(playlist_card(p))).collect();
    let own = Own {
        recent_songs: &snap.recent_songs,
        liked: liked.as_ref(),
        pinned: &pinned,
        most_played: &most_played,
        // the phone's history is the same recent plays, shown as a track list
        history: &snap.recent_songs,
        your_playlists: &your_playlists,
        forgotten: &snap.forgotten_favorites,
        ..recommended
    };
    sections::arrange(feed, &own)
}

fn playlist_card(summary: &PlaylistSummary) -> PlaylistItem {
    let picked = summary
        .cover
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty() && CoverStyle::from_key(c).is_none())
        .map(str::to_string);
    PlaylistItem {
        id: summary.id.clone(),
        title: summary.name.clone(),
        author: summary.device_name.clone(),
        song_count_text: Some(song_count(summary.song_ids.len())),
        thumbnail: picked.or_else(|| summary.covers.first().cloned()),
    }
}

fn song_count(count: usize) -> String {
    let words = match count {
        0 => "No songs yet".into(),
        1 => "1 song".into(),
        n => format!("{n} songs"),
    };
    crate::i18n::tr(words.into()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::sections::Kind;
    use mochy_core::library::{MonthRecap, TopSongEntry};

    fn song(id: &str) -> SongItem {
        SongItem { id: id.into(), title: id.into(), artists: vec![], album: None, duration: None, thumbnail: format!("https://covers/{id}"), explicit: false, music_video_type: None, source: None }
    }

    #[test]
    fn library_snapshot_feeds_home_rows_in_phone_order() {
        let snap = LibrarySnapshot {
            liked_ids: vec!["l1".into()],
            liked_songs: vec![song("l1")],
            recent_songs: vec![song("r1")],
            playlists: vec![
                PlaylistSummary { id: "p1".into(), name: "Gym".into(), created_at: 1, song_ids: vec!["r1".into()], is_pinned: true, covers: vec!["https://covers/r1".into()], cover: Some("bl".into()), description: None, device_name: None, device_id: None, in_my_playlists: false },
                PlaylistSummary { id: "p2".into(), name: "Chill".into(), created_at: 2, song_ids: vec![], is_pinned: false, covers: vec![], cover: None, description: None, device_name: None, device_id: None, in_my_playlists: false },
            ],
            on_repeat: None,
            forgotten_favorites: vec![song("f1")],
            gacha_pool: vec![],
            recap: MonthRecap { month_label: "NOVEMBER".into(), plays: 5, minutes: 15, top_songs: vec![TopSongEntry { song: song("m1"), plays: 5 }], top_artists: vec![] },
            device_playlists: vec![],
            lyrics_offsets: std::collections::HashMap::new(),
        };
        let feed = vec![FeedSection { title: "Quick picks".into(), label: None, thumbnail: None, more_browse_id: None, more_params: None, items: vec![YTItem::Song(song("y1"))] }];
        let rows = arrange_rows(&feed, Some(&snap), &Recommended::default());
        let offline = arrange_rows(&[], Some(&snap), &Recommended::default());
        assert_eq!(offline, rows[..rows.len() - 1]);
        let summary: Vec<(Kind, Look)> = rows.iter().map(|r| (r.kind, r.look)).collect();
        assert_eq!(
            summary,
            vec![
                (Kind::RecentlyPlayed, Look::Covers),
                (Kind::Pinned, Look::Covers),
                (Kind::MostPlayed, Look::Ranked),
                (Kind::History, Look::Tracks),
                (Kind::YourPlaylists, Look::Covers),
                (Kind::DontForget, Look::Tracks),
                (Kind::Feed(0), Look::Auto),
            ]
        );
    }
}
