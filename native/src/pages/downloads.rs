// songs kept on this device: what's coming down now, whole playlists, and everything that plays without internet

use crate::downloads::{offline_song, supported, Download, DownloadPlaylist, Status};
use crate::i18n::tr_str;
use crate::theme::{bold, font, title, ACCENT, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, image, row, text, text_raw, El, Id, Ui};
use crate::widgets::{bounce, hover, icon_button, line, page_top};
use mochy_core::youtube::models::SongItem;
use std::collections::HashMap;

pub(crate) enum Action {
    Play(Vec<SongItem>, usize),
    Dj(Vec<SongItem>),
    Remove { id: String, cancel: bool },
    Retry(SongItem),
    RetryPlaylist(DownloadPlaylist),
    RetryLyrics(Option<String>),
    ImportLyrics(SongItem),
    SaveCovers,
    Ungroup(String),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn view<'a>(ui: &mut Ui, covers: &mut super::Covers<'_>, downloads: &[Download], playlists: &[DownloadPlaylist], frame: &super::shelves::Frame, viewport: (f32, f32)) -> (El<'a>, Option<Action>) {
    let wide = viewport.0 >= 600.0;
    let ready_count = downloads.iter().filter(|track| matches!(track.status, Status::Ready { .. })).count();
    let lead = if downloads.is_empty() && playlists.is_empty() {
        tr_str("Downloaded songs are available here without internet.").to_string()
    } else {
        crate::i18n::tr(format!("{} without internet.", super::local::count_label(ready_count, "song plays here", "songs play here")).into()).into_owned()
    };
    let mut page = col().scroll_y(id("downloads-scroll")).no_scrollbar().w_full().h_full()
        .pad(frame.top, frame.gutter, frame.bottom, frame.content_x)
        .child(page_top(ui, id("tab-back"), Vec::new()))
        .child(text("Downloads", title(if wide { 38.0 } else { 31.0 }, TEXT)))
        .child(text(lead, font(16.0, TEXT_SECONDARY)).margin(6.0, 0.0, 14.0, 0.0));
    let mut action = None;
    let ready = downloads.iter().filter(|track| matches!(track.status, Status::Ready { .. }));
    let missing_lyrics = ready.clone().any(|track| !track.has_lyrics);
    let missing_covers = ready.clone().any(|track| track.cover_file.is_none()) || playlists.iter().any(|playlist| playlist.cover_file.is_none());
    let retry_lyrics = id("downloads-retry-lyrics");
    let save_covers = id("downloads-save-covers");
    if missing_lyrics || missing_covers {
        page = page.child(row().gap(8.0).wrap().margin(4.0, 0.0, 14.0, 0.0)
            .child_if(missing_lyrics, || button(ui, retry_lyrics, "Retry missing lyrics"))
            .child_if(missing_covers, || button(ui, save_covers, "Save missing covers")));
        if missing_lyrics && ui.clicked(retry_lyrics) {
            action = Some(Action::RetryLyrics(None));
        }
        if missing_covers && ui.clicked(save_covers) {
            action = Some(Action::SaveCovers);
        }
    }
    if ready_count > 1 {
        let dj = id("downloads-dj");
        page = page.child(row().no_shrink().margin(4.0, 0.0, 14.0, 0.0).child(crate::widgets::go_with(ui, dj, Some("dj"), "DJ these songs", false).h(46.0)));
        if ui.clicked(dj) {
            action = Some(Action::Dj(downloads.iter().filter_map(offline_song).collect()));
        }
    }
    if !playlists.is_empty() {
        let tracks: HashMap<_, _> = downloads.iter().map(|track| (track.song.id.as_str(), track)).collect();
        for playlist in playlists {
            let (card, clicked) = playlist_view(ui, covers, playlist, &tracks);
            page = page.child(card);
            action = clicked.or(action);
        }
    }
    for (index, download) in downloads.iter().enumerate() {
        let song = &download.song;
        let art_id = id(&format!("download-art-{}", song.id));
        let play = id(&format!("download-play-{}", song.id));
        let remove = id(&format!("download-remove-{}", song.id));
        let retry = id(&format!("download-retry-{}", song.id));
        let retry_lyric = id(&format!("download-retry-lyrics-{}", song.id));
        let import_lyric = id(&format!("download-import-lyrics-{}", song.id));
        let can_import = !crate::system::MOBILE && frame.width >= 640.0;
        let mut details = col().min_w(0.0).grow(1.0)
            .child(text_raw(song.title.clone(), bold(16.0, TEXT).lines(1)))
            .child(text_raw(song.artist_names(), font(14.5, TEXT_SECONDARY).lines(1)));
        let remove_label = match &download.status {
            Status::Downloading { bytes, total } => {
                let progress = if *bytes > 0 && *total == Some(*bytes) {
                    tr_str("Finishing download…").into()
                } else if let Some(total) = total.filter(|total| *total > 0) {
                    let fraction = (*bytes as f64 / total as f64).clamp(0.0, 1.0) as f32;
                    details = details.child(div().w_full().h(2.0).margin(8.0, 0.0, 6.0, 0.0)
                        .bg(LINE).child(div().w_pct(fraction).h_full().bg(ACCENT)));
                    format!("{} · {:.0}% · {} / {}", tr_str("Downloading"), (fraction * 100.0).floor(), size(*bytes), size(total))
                } else {
                    format!("{} · {}", tr_str("Downloading"), size(*bytes))
                };
                details = details.child(text(progress, font(14.0, TEXT_SECONDARY)));
                "Cancel"
            }
            Status::Ready { bytes } => {
                let lyrics = if download.has_lyrics { "Lyrics saved" } else { "Lyrics unavailable offline" };
                details = details.child(text(format!("{} · {} · {}", tr_str("Available offline"), size(*bytes), tr_str(lyrics)), font(14.0, TEXT_SECONDARY)));
                if ui.clicked(play) {
                    let songs: Vec<_> = downloads.iter().filter_map(offline_song).collect();
                    if let Some(index) = songs.iter().position(|item| item.id == song.id) {
                        action = Some(Action::Play(songs, index));
                    }
                }
                if !download.has_lyrics && ui.clicked(retry_lyric) {
                    action = Some(Action::RetryLyrics(Some(song.id.clone())));
                }
                if can_import && ui.clicked(import_lyric) {
                    action = Some(Action::ImportLyrics(song.clone()));
                }
                "Remove"
            }
            Status::Failed(message) => {
                details = details.child(text(tr_str("Download failed"), bold(14.0, TEXT)))
                    .child(text(crate::i18n::tr_exact(message).unwrap_or(message).to_string(), font(14.0, TEXT_SECONDARY)));
                if ui.clicked(retry) {
                    action = Some(Action::Retry(song.clone()));
                }
                "Remove"
            }
        };
        if ui.clicked(remove) {
            action = Some(Action::Remove { id: song.id.clone(), cancel: matches!(download.status, Status::Downloading { .. }) });
        }
        // tapping the row plays it, and only what's left to do gets a button
        let mut actions = row().gap(6.0).no_shrink();
        match download.status {
            Status::Ready { .. } => actions = actions
                .child_if(wide && !download.has_lyrics, || button(ui, retry_lyric, "Find lyrics"))
                .child_if(wide && can_import, || button(ui, import_lyric, "Import lyrics")),
            Status::Failed(_) => actions = actions.child(button(ui, retry, "Try again")),
            Status::Downloading { .. } => {}
        }
        let away = icon_button(ui, remove, if remove_label == "Cancel" { "close" } else { "trash" }, (20.0, 20.0), 44.0, 0.76).margin(0.0, -11.0, 0.0, 0.0);
        let visible = ui.rect(art_id).map_or(index < 8, |rect| rect.bottom() > 0.0 && rect.y < viewport.1);
        let art = cover(covers, if visible { download.cover_file.as_deref() } else { None }, "download", 52.0).id(art_id);
        let lit = hover(ui, play);
        page = page.child(row().id(play).w_full().no_shrink().min_h(76.0).py(8.0).gap(15.0)
            .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(TEXT.with_alpha(0.04 * lit)))
            .child(art).child(details).child(actions.child(away)));
    }
    (page, action)
}

fn playlist_view<'a>(ui: &mut Ui, covers: &mut super::Covers<'_>, playlist: &DownloadPlaylist, tracks: &HashMap<&str, &Download>) -> (El<'a>, Option<Action>) {
    let play = id(&format!("offline-playlist-play-{}", playlist.id));
    let retry = id(&format!("offline-playlist-retry-{}", playlist.id));
    let ungroup = id(&format!("offline-playlist-ungroup-{}", playlist.id));
    let mut ready = 0;
    let mut active = 0;
    let mut supported_count = 0;
    for song in playlist.songs.iter().filter(|song| supported(song)) {
        supported_count += 1;
        match tracks.get(song.id.as_str()).map(|track| &track.status) {
            Some(Status::Ready { .. }) => ready += 1,
            Some(Status::Downloading { .. }) => active += 1,
            _ => {}
        }
    }
    let total = playlist.songs.len();
    let missing = supported_count - ready - active;
    let unavailable = total - supported_count;
    let mut status = format!("{ready}/{total} {}", tr_str("available offline"));
    if active > 0 {
        status.push_str(&format!(" · {active} {}", tr_str("in progress")));
    }
    if unavailable > 0 {
        status.push_str(&format!(" · {unavailable} {}", tr_str("not downloadable")));
    }
    let action = if ready > 0 && ui.clicked(play) {
        let songs = playlist.songs.iter().filter(|song| supported(song))
            .filter_map(|song| offline_song(tracks.get(song.id.as_str())?)).collect();
        Some(Action::Play(songs, 0))
    } else if missing > 0 && ui.clicked(retry) {
        Some(Action::RetryPlaylist(playlist.clone()))
    } else if ui.clicked(ungroup) {
        Some(Action::Ungroup(playlist.id.clone()))
    } else {
        None
    };
    let words = col().min_w(0.0).grow(1.0)
        .child(text_raw(playlist.title.clone(), bold(16.0, TEXT).lines(1)))
        .child(text(status, font(14.0, TEXT_SECONDARY)));
    let card = col().w_full().no_shrink().gap(10.0).py(12.0)
        .child(row().gap(15.0).child(cover(covers, playlist.cover_file.as_deref(), "playlistPlay", 72.0)).child(words))
        .child(row().gap(8.0).wrap()
            .child_if(ready > 0, || button(ui, play, if ready == total { "Play playlist" } else { "Play downloaded songs" }))
            .child_if(missing > 0, || button(ui, retry, "Get the missing songs"))
            .child(button(ui, ungroup, "Ungroup playlist")))
        .child(line().margin(8.0, 0.0, 0.0, 0.0));
    (card, action)
}

fn cover<'a>(covers: &mut super::Covers<'_>, file: Option<&str>, fallback: &'static str, size: f32) -> El<'a> {
    let art = file.and_then(|file| covers.get(file, size, size));
    div().size(size, size).no_shrink().radius(crate::theme::cover_corner(8.0)).clip().center().bg(LIFT)
        .child(match art {
            Some(art) => image(art).size(size, size),
            None => icon(fallback, 20.0, TEXT_SECONDARY),
        })
}

pub(crate) fn button<'a>(ui: &mut Ui, key: Id, label: &'static str) -> El<'a> {
    let (glow, press) = (hover(ui, key), bounce(ui, key, 1.0, 0.95));
    row().id(key).h(42.0).px(18.0).radius(21.0).center().no_shrink().bg(LIFT.with_alpha(LIFT.a + 0.07 * glow)).scale(press).child(text(label, bold(15.0, TEXT)))
}

fn size(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}
