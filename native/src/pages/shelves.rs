// a page's rows: songs as a list, videos as wide stills and everything else as covers, each under its name

use super::artwork::{self, Art, CoverStyle};
use super::sections::Look;
use super::Covers;
use crate::backend::LOCAL_LIKED_ID;
use crate::gfx::Color;
use crate::theme::{bold, font, title, ACCENT, ACCENT_INK, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id_at, id_pair, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{bounce, hover};
use mochy_core::library::{LibrarySnapshot, PlaylistSummary};
use mochy_core::youtube::models::{FeedSection, SongItem, YTItem};

// youtube's music video kinds, plain audio tracks are atv and podcasts have their own
const VIDEO_TYPES: [&str; 3] = ["MUSIC_VIDEO_TYPE_OMV", "MUSIC_VIDEO_TYPE_UGC", "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC"];
const GRID_MIN_SONGS: usize = 3;
const GRID_ROWS: usize = 4;

const COVER: f32 = 148.0;
const VIDEO_W: f32 = 240.0;
const VIDEO_H: f32 = 135.0;
// the name and the quieter line under a cover
const WORDS_H: f32 = 56.0;
pub const SONG_ROW: f32 = 68.0;
const GAP: f32 = 16.0;
const HEAD_H: f32 = 40.0;
const LABEL_H: f32 = 20.0;
const FOOT: f32 = 26.0;

// the seed song's or artist's cover beside a recommendation row's title, 30dp on the phone
const HEADER_COVER: f32 = 30.0;

// the browse id every genre and mood page opens with, told apart by its params
const GENRE_PAGE: &str = "FEmusic_moods_and_genres_category";

enum Kind<'s> {
    Videos(Vec<&'s SongItem>),
    Tracks(Vec<&'s SongItem>),
    Ranked(Vec<&'s SongItem>),
    Covers,
}

// picks a shelf layout from the row's requested look, or from its items when look is auto
fn resolve_kind(section: &FeedSection, look: Look) -> Kind<'_> {
    match look {
        Look::Auto => kind(section),
        Look::Covers => Kind::Covers,
        Look::Tracks => Kind::Tracks(section.items.iter().filter_map(YTItem::song).collect()),
        Look::Ranked => Kind::Ranked(section.items.iter().filter_map(YTItem::song).collect()),
        Look::Videos => Kind::Videos(section.items.iter().filter_map(YTItem::song).collect()),
    }
}

// how a section is drawn depends on what's in it
fn kind(section: &FeedSection) -> Kind<'_> {
    let songs: Option<Vec<&SongItem>> = section
        .items
        .iter()
        .map(|i| match i {
            YTItem::Song(s) => Some(s),
            _ => None,
        })
        .collect();
    if let Some(songs) = songs.filter(|s| !s.is_empty()) {
        if songs.iter().all(|s| is_video(s)) {
            return Kind::Videos(songs);
        }
        if songs.len() >= GRID_MIN_SONGS {
            return Kind::Tracks(songs);
        }
    }
    Kind::Covers
}

fn is_video(song: &SongItem) -> bool {
    song.music_video_type.as_deref().is_some_and(|t| VIDEO_TYPES.contains(&t))
}

// the page's measurements a shelf lines itself up with
pub struct Frame {
    pub content_x: f32,
    pub gutter: f32,
    pub width: f32,
    pub top: f32,
    pub bottom: f32,
}

// exact vertical height of a shelf, used to skip building shelves far outside the viewport with zero scroll jump
pub fn shelf_height(section: &FeedSection, look: Look) -> f32 {
    let has_label = section.label.as_deref().is_some_and(|l| !l.is_empty());
    let body = match resolve_kind(section, look) {
        Kind::Videos(_) => VIDEO_H + WORDS_H,
        Kind::Covers => COVER + WORDS_H,
        Kind::Tracks(songs) | Kind::Ranked(songs) => songs.len().clamp(1, GRID_ROWS) as f32 * SONG_ROW,
    };
    HEAD_H + if has_label { LABEL_H } else { 0.0 } + 10.0 + body + FOOT
}

// visible slice of fixed-width items in a horizontal shelf plus exact left/right spacers so offscreen cards cost nothing
fn visible_window(scroll: f32, viewport: f32, lead: f32, item: f32, gap: f32, count: usize) -> (usize, usize, f32, f32) {
    if count == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let stride = item + gap;
    let start = (((scroll - lead) / stride).floor() as isize - 1).clamp(0, count as isize) as usize;
    let end = (((scroll - lead + viewport) / stride).ceil() as isize + 1).clamp(start as isize, count as isize) as usize;
    let left = if start > 0 { (start as f32 * stride - gap).max(0.0) } else { 0.0 };
    let right = if end < count { ((count - end) as f32 * stride - gap).max(0.0) } else { 0.0 };
    (start, end, left, right)
}

pub fn shelf<'a>(
    ui: &mut Ui,
    covers: &mut Covers<'_>,
    section: &'a FeedSection,
    look: Look,
    index: usize,
    frame: &Frame,
    library: Option<&'a LibrarySnapshot>,
) -> El<'a> {
    let scroll_x = ui.scroll_offset(id_at("shelf", index));
    let cards = |ui: &mut Ui, covers: &mut Covers<'_>, wide: f32, count: usize, card: &mut dyn FnMut(&mut Ui, &mut Covers<'_>, usize) -> El<'a>| {
        let (start, end, left, right) = visible_window(scroll_x, frame.width, frame.content_x, wide, GAP, count);
        let shown: Vec<El<'a>> = (start..end).map(|i| card(ui, covers, i)).collect();
        row().align_start().scroll_x(id_at("shelf", index)).pad(0.0, frame.gutter, 0.0, frame.content_x).gap(GAP)
            .child_if(left > 0.0, || div().w(left).h(1.0).no_shrink())
            .children(shown)
            .child_if(right > 0.0, || div().w(right).h(1.0).no_shrink())
    };
    let body = match resolve_kind(section, look) {
        Kind::Videos(songs) => cards(ui, covers, VIDEO_W, songs.len(), &mut |ui, covers, i| video_card(ui, covers, songs[i], index, i)),
        Kind::Tracks(songs) => track_grid(ui, covers, songs, index, frame, false, scroll_x),
        Kind::Ranked(songs) => track_grid(ui, covers, songs, index, frame, true, scroll_x),
        Kind::Covers => cards(ui, covers, COVER, section.items.len(), &mut |ui, covers, i| cover_card(ui, covers, &section.items[i], index, i, library)),
    };
    col().h(shelf_height(section, look)).no_shrink().child(header(ui, covers, section, index, frame)).child(body)
}

// a row's name over it, with the seed's cover beside it when it grew from a song or artist, and a chevron when it opens more
fn header<'a>(ui: &mut Ui, covers: &mut Covers<'_>, section: &'a FeedSection, index: usize, frame: &Frame) -> El<'a> {
    let me = id_at("shelf head", index);
    let more = section.more_browse_id.is_some();
    // artist channels show round like everywhere else, songs keep a soft square
    let round = section.more_browse_id.as_deref().is_some_and(|b| b.starts_with("UC"));
    // artist rows open the artist and genre rows open the genre, other shelves' more pages can't be shown yet
    if let (true, Some(browse_id)) = (ui.clicked(me), section.more_browse_id.as_ref()) {
        if round {
            covers.artist = Some((browse_id.clone(), section.title.clone()));
        } else if browse_id == GENRE_PAGE {
            covers.category = Some((browse_id.clone(), section.more_params.clone(), section.title.clone()));
        }
    }
    let seed = section.thumbnail.as_deref().and_then(|url| covers.get(url, HEADER_COVER, HEADER_COVER));
    let label = section.label.as_deref().filter(|l| !l.is_empty());
    let titles = col().min_w(0.0)
        .child_opt(label.map(|l| text_raw(sentence_case(l), font(14.0, TEXT_SECONDARY).lines(1)).h(LABEL_H)))
        .child(text_raw(crate::i18n::tr(section.title.as_str().into()), title(18.0, TEXT).lines(1)));
    let head = row()
        .self_start()
        .h(HEAD_H + if label.is_some() { LABEL_H } else { 0.0 })
        .gap(12.0)
        .no_shrink()
        .margin(0.0, 0.0, 10.0, frame.content_x)
        .max_w((frame.width - frame.content_x - frame.gutter).max(120.0))
        .child_opt(seed.map(|p| image(p).size(HEADER_COVER, HEADER_COVER).radius(if round { HEADER_COVER / 2.0 } else { 6.0 })))
        .child(titles);
    if !more {
        return head;
    }
    let lit = hover(ui, me);
    head.id(me).child(icon("chevron", 15.0, TEXT_SECONDARY.lerp(TEXT, lit)).offset(3.0 * lit, 0.0))
}

// resolves local playlists and liked songs to their real artwork so home cards match the library tab
fn card_art<'a>(item: &'a YTItem, library: Option<&'a LibrarySnapshot>) -> Art<'a> {
    if let (YTItem::Playlist(p), Some(snap)) = (item, library) {
        if p.id == LOCAL_LIKED_ID {
            return artwork::liked_art(&snap.liked_songs);
        }
        if let Some(summary) = snap.playlists.iter().chain(&snap.device_playlists).find(|s| s.id == p.id) {
            return local_playlist_art(summary);
        }
    }
    artwork::item_art(item)
}

fn local_playlist_art(summary: &PlaylistSummary) -> Art<'_> {
    if let Some(raw) = summary.cover.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        return match CoverStyle::from_key(raw) {
            Some(style) => Art::Generated {
                style,
                title: &summary.name,
                seed: &summary.id,
                artwork: summary.covers.iter().map(String::as_str).find(|c| !c.is_empty()),
            },
            None => Art::Custom(raw),
        };
    }
    artwork::summary_art(summary, None)
}

// a cover with its name and a quieter line under it, round for artists, and a play button under the pointer for what plays at once
fn cover_card<'a>(ui: &mut Ui, covers: &mut Covers<'_>, item: &'a YTItem, shelf: usize, index: usize, library: Option<&'a LibrarySnapshot>) -> El<'a> {
    let me = id_pair("cover", shelf, index);
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.96);
    let playable = matches!(item, YTItem::Song(_) | YTItem::Album(_));
    if ui.clicked(me) {
        covers.activate(item);
    }
    if ui.context_clicked(me) {
        covers.menu = Some(item.clone());
    }
    let art = artwork::artwork(covers, card_art(item, library), artwork::shape(item, crate::theme::cover_corner(8.0)), COVER, COVER)
        .child_if(playable && lit > 0.001, || play_button(lit))
        .scale(1.0 + 0.02 * lit);
    col().id(me).w(COVER).no_shrink().scale(press).child(art).child(words(item.title().to_string(), subtitle(item)))
}

pub fn words<'a>(name: String, under: String) -> El<'a> {
    col().w_full().h(WORDS_H).pad(13.0, 0.0, 0.0, 0.0).min_w(0.0)
        .child(text_raw(name, bold(15.5, TEXT).lines(1)))
        .child(text(under, font(14.0, TEXT_SECONDARY).lines(1)))
}

// the round play button that settles into the corner of a cover under the pointer
fn play_button<'a>(shown: f32) -> El<'a> {
    row()
        .absolute(None, Some(9.0), Some(9.0), None)
        .size(40.0, 40.0)
        .radius(20.0)
        .center()
        .bg(ACCENT)
        .opacity(shown)
        .offset(0.0, 5.0 * (1.0 - shown))
        .child(icon("play", 17.0, ACCENT_INK))
}

// a video's still with its name under it
fn video_card<'a>(ui: &mut Ui, covers: &mut Covers<'_>, song: &'a SongItem, shelf: usize, index: usize) -> El<'a> {
    let me = id_pair("video", shelf, index);
    let press = bounce(ui, me, 1.0, 0.96);
    if ui.clicked(me) {
        covers.picked = Some(song.clone());
    }
    if ui.context_clicked(me) {
        covers.menu = Some(YTItem::Song(song.clone()));
    }
    let still = format!("https://i.ytimg.com/vi/{}/hq720.jpg", song.id);
    let corner = crate::theme::cover_corner(8.0);
    let still = match covers.get(&still, VIDEO_W, VIDEO_H) {
        Some(tex) => image(tex).size(VIDEO_W, VIDEO_H).radius(corner),
        None => div().size(VIDEO_W, VIDEO_H).no_shrink().radius(corner).bg(crate::theme::LIFT),
    };
    col().id(me).w(VIDEO_W).no_shrink().scale(press).child(still).child(words(video_title(&song.title), song.artist_names()))
}

// drops the official music video tag from a title on a card that already looks like a video
fn video_title(title: &str) -> String {
    const TAGS: [&str; 12] = ["official", "video", "mv", "m/v", "lyric", "lyrics", "audio", "visualizer", "visualiser", "4k", "hd", "uhd"];
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest[start..].starts_with('(') { ')' } else { ']' };
        let Some(len) = rest[start..].find(close) else { break };
        let group = &rest[start..=start + len];
        out.push_str(&rest[..start]);
        // whole words only, so a feat. credit in brackets stays
        let lower = group.to_lowercase();
        let tagged = lower.split(|c: char| !(c.is_alphanumeric() || c == '/')).any(|w| TAGS.contains(&w));
        if !tagged {
            out.push_str(group);
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// the paged song list, responsive 1/2/3 visible columns of three compact 48px rows
fn track_grid<'a>(ui: &mut Ui, covers: &mut Covers<'_>, songs: Vec<&'a SongItem>, shelf: usize, frame: &Frame, ranked: bool, scroll_x: f32) -> El<'a> {
    let usable = (frame.width - frame.content_x - frame.gutter).max(240.0);
    let vis_cols = if usable >= 840.0 {
        3.0
    } else if usable >= 560.0 {
        2.0
    } else {
        1.0
    };
    let col_gap = 28.0;
    let column_w = ((usable - col_gap * (vis_cols - 1.0)) / vis_cols).max(220.0);
    let cols = songs.len().div_ceil(GRID_ROWS);
    let (start, end, left, right) = visible_window(scroll_x, frame.width, frame.content_x, column_w, col_gap, cols);
    let mut grid = row()
        .align_start()
        .scroll_x(id_at("shelf", shelf))
        .gap(col_gap)
        .pad(0.0, frame.gutter, 0.0, frame.content_x)
        .child_if(left > 0.0, || div().w(left).h(1.0).no_shrink());
    for c in start..end {
        let from = c * GRID_ROWS;
        let to = (from + GRID_ROWS).min(songs.len());
        let mut rows = col().w(column_w).no_shrink();
        for (r, song) in songs[from..to].iter().enumerate() {
            let idx = from + r;
            let rank = ranked.then_some(idx + 1);
            rows = rows.child(track_row(ui, covers, song, shelf, idx, rank));
        }
        grid = grid.child(rows);
    }
    grid.child_if(right > 0.0, || div().w(right).h(1.0).no_shrink())
}

fn track_row<'a>(ui: &mut Ui, covers: &mut Covers<'_>, song: &'a SongItem, shelf: usize, index: usize, rank: Option<usize>) -> El<'a> {
    let me = id_pair("track", shelf, index);
    let more = id_pair("track-more", shelf, index);
    if ui.clicked(me) {
        covers.picked = Some(song.clone());
    }
    if ui.context_clicked(me) || ui.clicked(more) {
        covers.menu = Some(YTItem::Song(song.clone()));
    }
    let time = song.duration.filter(|&d| d > 0).map(|d| text(format_duration(d), font(14.0, TEXT_SECONDARY)));
    song_row(ui, covers, me, Some(more), song, rank, false, time)
}

// a song in any list: its cover, its name over who sings it, whatever goes on the right and the button for its menu
#[allow(clippy::too_many_arguments)]
pub fn song_row<'a>(ui: &mut Ui, covers: &mut Covers<'_>, me: Id, more: Option<Id>, song: &'a SongItem, rank: Option<usize>, playing: bool, right: Option<El<'a>>) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.985);
    let art = artwork::artwork(covers, artwork::song_art(song), artwork::Shape::Rounded(crate::theme::cover_corner(8.0)), 52.0, 52.0);
    let words = col().grow(1.0).min_w(0.0)
        .child(text_raw(song.title.as_str(), bold(16.0, if playing { ACCENT } else { TEXT }).lines(1)))
        .child(text_raw(song.artist_names(), font(14.5, TEXT_SECONDARY).lines(1)));
    row()
        .id(me)
        .w_full()
        .h(SONG_ROW)
        .gap(15.0)
        .no_shrink()
        .scale(press)
        .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.04 * lit)))
        .child_opt(rank.map(|n| text(n.to_string(), title(18.0, TEXT_SECONDARY)).w(26.0).no_shrink()))
        .child(art)
        .child(words)
        .child_opt(right.map(|r| r.no_shrink()))
        .child_opt(more.map(|more| crate::widgets::icon_button(ui, more, "more", (20.0, 20.0), 40.0, 0.76).margin(0.0, -10.0, 0.0, -9.0)))
}

fn format_duration(secs: i64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase()),
        None => String::new(),
    }
}

// the line under a card's title, worded for each kind of thing
fn subtitle(item: &YTItem) -> String {
    match item {
        YTItem::Song(s) => s.artist_names(),
        YTItem::Album(a) => {
            let names = a.artists.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ");
            if !names.is_empty() {
                names
            } else {
                a.year.map(|y| y.to_string()).unwrap_or_else(|| "Album".into())
            }
        }
        YTItem::Artist(a) => a.subtitle.clone().unwrap_or_else(|| "Artist".into()),
        YTItem::Playlist(p) => p.author.clone().or_else(|| p.song_count_text.clone()).unwrap_or_else(|| "Playlist".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::video_title;

    #[test]
    fn video_tags_come_off_titles() {
        assert_eq!(video_title("Song (Official Music Video)"), "Song");
        assert_eq!(video_title("Song [Lyric Video] (4K)"), "Song");
        assert_eq!(video_title("Song (feat. Hudson) (Official Video)"), "Song (feat. Hudson)");
        assert_eq!(video_title("夜に駆ける (Official Music Video)"), "夜に駆ける");
    }
}
