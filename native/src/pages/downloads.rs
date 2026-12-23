use crate::downloads::{offline_song, supported, Download, DownloadPlaylist, Status};
use crate::gfx::Color;
use crate::i18n::tr_str;
use crate::theme::{bold, font, ACCENT, SURFACE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, image, row, text, El, Id, Ui};
use crate::widgets::hover;
use mochy_core::youtube::models::SongItem;
use std::collections::HashMap;

pub(crate) enum Action {
    Play(Vec<SongItem>, usize),
    Remove { id: String, cancel: bool },
    Retry(SongItem),
    RetryPlaylist(DownloadPlaylist),
    RetryLyrics(Option<String>),
    ImportLyrics(SongItem),
    SaveCovers,
    Ungroup(String),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn view<'a>(ui: &mut Ui, covers: &mut super::Covers<'_>, downloads: &[Download], playlists: &[DownloadPlaylist], left: f32, right: f32, viewport: (f32, f32)) -> (El<'a>, Option<Action>) {
    let mut page = col().scroll_y(id("downloads-scroll")).w_full().h_full()
        .pad(96.0, right, 128.0, left).gap(12.0)
        .child(text("Downloads", bold(44.0, TEXT).tracking(-0.05)));
    if downloads.is_empty() && playlists.is_empty() {
        page = page.child(text("Downloaded songs are available here without internet.", font(14.0, TEXT_SECONDARY)));
    }
    let mut action = None;
    let ready = downloads.iter().filter(|track| matches!(track.status, Status::Ready { .. }));
    let missing_lyrics = ready.clone().any(|track| !track.has_lyrics);
    let missing_covers = ready.clone().any(|track| track.cover_file.is_none()) || playlists.iter().any(|playlist| playlist.cover_file.is_none());
    let retry_lyrics = id("downloads-retry-lyrics");
    let save_covers = id("downloads-save-covers");
    if missing_lyrics || missing_covers {
        page = page.child(row().gap(8.0).wrap()
            .child_if(missing_lyrics, || button(ui, retry_lyrics, "Retry missing lyrics"))
            .child_if(missing_covers, || button(ui, save_covers, "Save missing covers")));
        if missing_lyrics && ui.clicked(retry_lyrics) {
            action = Some(Action::RetryLyrics(None));
        }
        if missing_covers && ui.clicked(save_covers) {
            action = Some(Action::SaveCovers);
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
        let can_import = !crate::system::MOBILE && left + right + 590.0 <= viewport.0;
        let mut details = col().min_w(0.0).grow(1.0).gap(5.0)
            .child(text(song.title.clone(), bold(15.0, TEXT).lines(1)))
            .child(text(song.artist_names(), font(12.0, TEXT_SECONDARY).lines(1)));
        let remove_label = match &download.status {
            Status::Downloading { bytes, total } => {
                let progress = if *bytes > 0 && *total == Some(*bytes) {
                    tr_str("Finishing download…").into()
                } else if let Some(total) = total.filter(|total| *total > 0) {
                    let fraction = (*bytes as f64 / total as f64).clamp(0.0, 1.0) as f32;
                    details = details.child(div().w_full().h(4.0).radius(2.0).clip()
                        .bg(Color::WHITE.with_alpha(0.15)).child(div().w_pct(fraction).h_full().bg(ACCENT)));
                    format!("{} · {:.0}% · {} / {}", tr_str("Downloading"), (fraction * 100.0).floor(), size(*bytes), size(total))
                } else {
                    format!("{} · {}", tr_str("Downloading"), size(*bytes))
                };
                details = details.child(text(progress, font(12.0, TEXT_SECONDARY)));
                "Cancel"
            }
            Status::Ready { bytes } => {
                let lyrics = if download.has_lyrics { "Lyrics saved" } else { "Lyrics unavailable offline" };
                details = details.child(text(format!("{} · {} · {}", tr_str("Available offline"), size(*bytes), tr_str(lyrics)), font(12.0, TEXT_SECONDARY)));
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
                details = details.child(text(tr_str("Download failed"), bold(12.0, TEXT)))
                    .child(text(crate::i18n::tr_exact(message).unwrap_or(message).to_string(), font(12.0, TEXT_SECONDARY)));
                if ui.clicked(retry) {
                    action = Some(Action::Retry(song.clone()));
                }
                "Remove"
            }
        };
        if ui.clicked(remove) {
            action = Some(Action::Remove { id: song.id.clone(), cancel: matches!(download.status, Status::Downloading { .. }) });
        }
        let mut actions = row().align_center().gap(8.0).no_shrink();
        match download.status {
            Status::Ready { .. } => actions = actions.child(button(ui, play, "Play"))
                .child_if(!download.has_lyrics, || button(ui, retry_lyric, "Retry lyrics"))
                .child_if(can_import, || button(ui, import_lyric, "Import lyrics")),
            Status::Failed(_) => actions = actions.child(button(ui, retry, "Try again")),
            Status::Downloading { .. } => {}
        }
        let visible = ui.rect(art_id).map_or(index < 8, |rect| rect.bottom() > 0.0 && rect.y < viewport.1);
        let art = cover(covers, if visible { download.cover_file.as_deref() } else { None }, "download", 44.0).id(art_id);
        page = page.child(row().w_full().align_center().gap(12.0).px(14.0).py(12.0)
            .radius(14.0).bg(SURFACE)
            .child(art).child(details)
            .child(actions.child(button(ui, remove, remove_label))));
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
    let title = col().min_w(0.0).grow(1.0).gap(5.0)
        .child(text(playlist.title.clone(), bold(15.0, TEXT).lines(1)))
        .child(text(status, font(12.0, TEXT_SECONDARY)));
    let card = col().w_full().gap(10.0).px(14.0).py(12.0).radius(14.0).bg(SURFACE)
        .child(row().align_center().gap(12.0).child(cover(covers, playlist.cover_file.as_deref(), "playlistPlay", 56.0)).child(title))
        .child(row().gap(8.0).wrap()
            .child_if(ready > 0, || button(ui, play, if ready == total { "Play playlist" } else { "Play downloaded songs" }))
            .child_if(missing > 0, || button(ui, retry, "Retry missing songs"))
            .child(button(ui, ungroup, "Ungroup playlist")));
    (card, action)
}

fn cover<'a>(covers: &mut super::Covers<'_>, file: Option<&str>, fallback: &'static str, size: f32) -> El<'a> {
    let art = file.and_then(|file| covers.get(file, size, size));
    div().size(size, size).no_shrink().radius(crate::theme::cover_corner(8.0)).clip().center().bg(Color::WHITE.with_alpha(0.06))
        .child(match art {
            Some(art) => image(art).size(size, size),
            None => icon(fallback, 20.0, TEXT_SECONDARY),
        })
}

pub(crate) fn button<'a>(ui: &mut Ui, key: Id, label: &'static str) -> El<'a> {
    let glow = hover(ui, key);
    row().id(key).center().px(12.0).py(8.0).radius(9.0).no_shrink()
        .bg(Color::WHITE.with_alpha(0.08 + 0.10 * glow)).child(text(label, bold(12.0, TEXT)))
}

fn size(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}
