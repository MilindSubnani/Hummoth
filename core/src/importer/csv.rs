// playlist csv files from exportify, tunemymusic and the phone's own export, with columns found by name so their order doesn't matter

use super::{ImportedPlaylist, ImportedTrack};

pub fn parse_csv(text: &str, file_name: &str) -> Vec<ImportedPlaylist> {
    let mut rows = rows(text).into_iter().filter(|row| row.iter().any(|cell| !cell.trim().is_empty()));
    let Some(header) = rows.next() else { return Vec::new() };
    let header: Vec<String> = header.iter().map(|name| normalize_header(name)).collect();
    let column = |names: &[&str]| names.iter().find_map(|name| header.iter().position(|h| h == name));
    let Some(title_at) = column(&["track name", "track", "title", "song", "song name", "name"]) else { return Vec::new() };
    let artist_at = column(&["artist name", "artist name(s)", "artist", "artists", "artist names"]);
    let album_at = column(&["album", "album name", "album title"]);
    let playlist_at = column(&["playlist name", "playlist"]);
    let type_at = column(&["type"]);
    let ms_at = column(&["duration (ms)", "duration ms", "track duration (ms)"]);
    let clock_at = column(&["duration", "length", "time"]);
    let video_at = column(&["video id", "youtube id", "videoid"]);

    let mut playlists: Vec<ImportedPlaylist> = Vec::new();
    for row in rows {
        let cell = |at: Option<usize>| at.and_then(|i| row.get(i)).map(|c| c.trim()).filter(|c| !c.is_empty()).map(str::to_string);
        let kind = cell(type_at).map(|k| k.to_lowercase());
        let liked = matches!(kind.as_deref(), Some("favorite" | "favorites" | "liked" | "liked songs"));
        // tunemymusic also lists the albums and artists people follow, and only songs can come over
        if !liked && !matches!(kind.as_deref(), None | Some("playlist" | "track" | "song")) {
            continue;
        }
        let Some(title) = cell(Some(title_at)) else { continue };
        let name = if liked { "Liked songs".to_string() } else { cell(playlist_at).unwrap_or_else(|| file_name.to_string()) };
        let track = ImportedTrack {
            title,
            artist: cell(artist_at).unwrap_or_default(),
            album: cell(album_at),
            duration_ms: cell(ms_at).and_then(|ms| ms.parse().ok()).or_else(|| cell(clock_at).and_then(|c| clock_ms(&c))).filter(|ms| *ms > 0),
            video_id: cell(video_at).filter(|id| id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')),
        };
        match playlists.iter_mut().find(|p| p.liked == liked && p.name == name) {
            Some(playlist) => playlist.tracks.push(track),
            None => playlists.push(ImportedPlaylist { source: format!("file:{}{name}", if liked { "liked:" } else { "" }), name, liked, tracks: vec![track], ..Default::default() }),
        }
    }
    playlists
}

fn normalize_header(name: &str) -> String {
    name.trim_start_matches('\u{feff}').to_lowercase().replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

// "3:25", "1:02:03" or plain seconds
fn clock_ms(text: &str) -> Option<i64> {
    let parts: Vec<i64> = text.split(':').map(|p| p.trim().parse().ok().filter(|n| (0..=86_400).contains(n))).collect::<Option<_>>()?;
    let seconds = match parts[..] {
        [s] => s,
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    Some(seconds * 1000)
}

fn rows(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    // excel in some countries saves csv with semicolons, so whichever the header uses more is the separator
    let head = text.lines().next().unwrap_or("");
    let separator = if head.matches(';').count() > head.matches(',').count() { ';' } else { ',' };
    let (mut rows, mut row, mut field, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            _ if quoted => field.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ if c == separator => row.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunemymusic_liked_songs_and_playlists() {
        let csv = "\u{feff}Track name,Artist name,Album,Playlist name,Type,ISRC\r\n\
            Blinding Lights,The Weeknd,After Hours,,Favorite,USUG11904206\r\n\
            \"Hello, World\",\"Artist A, Artist B\",Album X,Road Trip,Playlist,\r\n\
            Song Two,Artist C,,Road Trip,Playlist,\r\n\
            Some Album,Artist D,,,Album,\r\n\
            No Artist,,,Road Trip,Playlist,\r\n";
        let found = parse_csv(csv, "export");
        assert_eq!(found.len(), 2);
        assert!(found[0].liked && found[0].tracks.len() == 1 && found[0].tracks[0].title == "Blinding Lights");
        assert_eq!(found[1].name, "Road Trip");
        let titles: Vec<_> = found[1].tracks.iter().map(|t| t.title.as_str()).collect();
        // a song without an artist stays, so it shows up as not found instead of vanishing
        assert_eq!(titles, ["Hello, World", "Song Two", "No Artist"]);
        assert_eq!(found[1].tracks[0].artist, "Artist A, Artist B");
        assert_eq!(found[1].tracks[1].album, None);
    }

    #[test]
    fn exportify_uses_the_file_name_and_keeps_every_song() {
        let mut csv = "\"Track URI\",\"Track Name\",\"Artist Name(s)\",\"Album Name\",\"Duration (ms)\"\n".to_string();
        for i in 0..750 {
            csv += &format!("\"spotify:track:{i}\",\"Song {i}\",\"Band\",\"LP\",\"201000\"\n");
        }
        let found = parse_csv(&csv, "My Exportify");
        assert_eq!((found.len(), found[0].name.as_str(), found[0].tracks.len()), (1, "My Exportify", 750));
        assert_eq!(found[0].tracks[749].duration_ms, Some(201_000));
    }

    #[test]
    fn semicolons_clocks_quotes_and_line_breaks() {
        let tracks = parse_csv("Title;Artist;Duration\nSong;Band;3:25\nOther;Band;1:02:03\nOdd;Band;soon\n", "Excel").remove(0).tracks;
        assert_eq!(tracks.iter().map(|t| t.duration_ms).collect::<Vec<_>>(), [Some(205_000), Some(3_723_000), None]);
        let tracks = parse_csv("Title,Artist,Video ID\n\"Say \"\"Hi\"\"\",\"日本\nバンド\",dQw4w9WgXcQ\nBad id,Band,nope", "x").remove(0).tracks;
        assert_eq!((tracks[0].title.as_str(), tracks[0].artist.as_str()), ("Say \"Hi\"", "日本\nバンド"));
        assert_eq!((tracks[0].video_id.as_deref(), tracks[1].video_id.as_deref()), (Some("dQw4w9WgXcQ"), None));
    }

    #[test]
    fn files_that_are_not_playlists_give_nothing() {
        for text in ["", "\n\n", "just,some,words\n1,2,3", "Title\n"] {
            assert!(parse_csv(text, "x").is_empty(), "{text:?}");
        }
    }
}
