// finds the youtube music song for one from another service, scored on title, artist, length and album (the phone's TrackMatcher.kt)

use super::ImportedTrack;
use crate::youtube::innertube::InnerTube;
use crate::youtube::models::{ArtistRef, SongItem, YTItem};
use regex::{Regex, RegexBuilder};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

const SONG_ACCEPT: f64 = 0.62;
const VIDEO_ACCEPT: f64 = 0.7;
const LAST_RESORT: f64 = 0.5;
const MIN_TITLE: f64 = 0.45;
const VERSION_PENALTY: f64 = 0.3;
// within this many seconds of the source's length, a result is taken to be the same recording
const CLOSE_SECONDS: f64 = 3.0;

const VERSIONS: [&str; 26] = [
    "remix", "live", "instrumental", "inst", "acoustic", "karaoke", "cover", "sped up", "slowed", "nightcore", "reverb", "8d", "stage", "dance practice", "practice",
    "performance", "fancam", "concert", "rehearsal", "reaction", "1 hour", "hour", "loop", "extended", "japanese", "korean",
];
const LANGUAGES: [&str; 2] = ["english", "chinese"];
const LIVE_ALBUMS: [&str; 6] = ["live", "tour", "concert", "unplugged", "session", "sessions"];

fn pattern(cell: &'static OnceLock<Regex>, text: &str) -> &'static Regex {
    cell.get_or_init(|| RegexBuilder::new(text).case_insensitive(true).build().expect("import pattern"))
}

pub fn normalize_text(text: &str) -> String {
    static MARKS: OnceLock<Regex> = OnceLock::new();
    static OTHER: OnceLock<Regex> = OnceLock::new();
    let folded: String = text.to_lowercase().nfkd().collect();
    let folded = pattern(&MARKS, r"\p{M}+").replace_all(&folded, "");
    pattern(&OTHER, r"[^\p{L}\p{N}]+").replace_all(&folded, " ").trim().to_string()
}

// a title without the parts services add to it, like "(feat. ...)" and "- Remastered 2009"
fn clean_title(title: &str) -> String {
    static NOISE: OnceLock<Regex> = OnceLock::new();
    static SUFFIX: OnceLock<Regex> = OnceLock::new();
    static FEAT: OnceLock<Regex> = OnceLock::new();
    static SPACES: OnceLock<Regex> = OnceLock::new();
    let noise = pattern(
        &NOISE,
        r"[(\[][^)\]]*\b(feat|ft|with|remaster|remastered|version|edit|mono|stereo|deluxe|explicit|clean|bonus|from|official|audio|video|lyrics?|visuali[sz]er|hd|hq|4k)\b[^)\]]*[)\]]",
    );
    let suffix = pattern(&SUFFIX, r"\s[-–—]\s.*(remaster|version|edit|mono|stereo|mix\b|from |live at|bonus).*$");
    let cleaned = noise.replace_all(title, " ");
    let cleaned = suffix.replace(&cleaned, "");
    let cleaned = pattern(&FEAT, r"\s(feat\.?|ft\.?|featuring)\s.*$").replace(&cleaned, "");
    let cleaned = pattern(&SPACES, r"\s+").replace_all(&cleaned, " ").trim().to_string();
    if cleaned.is_empty() { title.trim().to_string() } else { cleaned }
}

fn normalize_title(title: &str) -> String {
    normalize_text(&clean_title(title))
}

fn split_artists(artist: &str) -> Vec<String> {
    static SPLIT: OnceLock<Regex> = OnceLock::new();
    let artist = artist.replace('\u{a0}', " ");
    pattern(&SPLIT, r"\s*(,|&|;|/|\sx\s|\sand\s|\sfeat\.?\s|\sft\.?\s|\sfeaturing\s|\swith\s)\s*")
        .split(&artist)
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect()
}

// the better of shared words and letters changed, so both reordered words and scripts without spaces score fairly
fn similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let (words_a, words_b): (HashSet<&str>, HashSet<&str>) = (a.split(' ').collect(), b.split(' ').collect());
    let shared = words_a.intersection(&words_b).count();
    let jaccard = shared as f64 / (words_a.len() + words_b.len() - shared) as f64;
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().filter(|c| *c != ' ').collect(), b.chars().filter(|c| *c != ' ').collect());
    let edit = 1.0 - levenshtein(&a, &b) as f64 / a.len().max(b.len()) as f64;
    // one title inside the other ("song" and "song pt 1") is close without being the same
    let inside = |long: &[char], short: &[char]| short.len() >= 3 && long.len() >= short.len() && long.windows(short.len()).any(|w| w == short);
    let contained = if inside(&a, &b) || inside(&b, &a) { 0.8 } else { 0.0 };
    jaccard.max(edit).max(contained)
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.len() > 200 || b.len() > 200 {
        return a.len().max(b.len());
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            current.push((current[j] + 1).min(previous[j + 1] + 1).min(previous[j] + usize::from(x != y)));
        }
        previous = current;
    }
    previous[b.len()]
}

fn length_gap(track: &ImportedTrack, song: &SongItem) -> Option<f64> {
    let (source, found) = (track.duration_ms.filter(|ms| *ms > 0)?, song.duration.filter(|s| *s > 0)?);
    Some((source as f64 / 1000.0 - found as f64).abs())
}

pub(super) fn score(track: &ImportedTrack, song: &SongItem) -> f64 {
    let (wanted, found) = (normalize_title(&track.title), normalize_title(&song.title));
    let mut title = similarity(&wanted, &found);
    let artists: Vec<String> = split_artists(&track.artist).iter().map(|a| normalize_text(a)).filter(|a| !a.is_empty()).collect();
    let found_artists: Vec<String> = song.artists.iter().map(|a| normalize_text(&a.name)).filter(|a| !a.is_empty()).collect();
    let mut artist = if artists.is_empty() { 0.5 } else { artists.iter().flat_map(|a| found_artists.iter().map(move |f| similarity(a, f))).fold(0.0, f64::max) };
    // videos are often titled "artist - title (official video)"
    if artist < 0.6 && artists.iter().any(|a| found.contains(a.as_str())) {
        artist = 0.8;
        let without = artists.iter().fold(found.clone(), |rest, a| rest.replace(a.as_str(), " "));
        title = title.max(similarity(&wanted, &without.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    if title < MIN_TITLE {
        return 0.0;
    }
    let length = match length_gap(track, song) {
        None => 0.5,
        Some(gap) if gap <= CLOSE_SECONDS => 1.0,
        Some(gap) if gap <= 8.0 => 0.6,
        Some(gap) if gap <= 20.0 => 0.1,
        Some(gap) if gap <= 60.0 => -0.3,
        Some(_) => -1.0,
    };
    // a remix or live take nobody asked for is another song; whole words on the raw titles, since cleaning drops live markers and "live" is inside "alive"
    let (raw_wanted, raw_found) = (format!(" {} ", normalize_text(&track.title)), format!(" {} ", normalize_text(&song.title)));
    let versions = VERSIONS.iter().chain(&LANGUAGES).filter(|word| raw_wanted.contains(&format!(" {word} ")) != raw_found.contains(&format!(" {word} "))).count();
    let stranger = if !artists.is_empty() && !found_artists.is_empty() && artist < 0.2 { 0.45 } else { 0.0 };
    // the artist's own audio is the album version, and a fan's upload often isn't
    let upload = match song.music_video_type.as_deref() {
        Some("MUSIC_VIDEO_TYPE_ATV") => 0.05,
        Some("MUSIC_VIDEO_TYPE_UGC") => -0.08,
        None if song.album.is_some() => 0.05,
        _ => 0.0,
    };
    title * 0.5 + artist * 0.25 + length * 0.25 + album_score(track, song) + upload - versions as f64 * VERSION_PENALTY - stranger
}

// a small lift for the same album, and a penalty for a live one the song wasn't on, since those often title their songs plainly
fn album_score(track: &ImportedTrack, song: &SongItem) -> f64 {
    let Some(album) = song.album.as_ref().filter(|a| !a.name.trim().is_empty()) else { return 0.0 };
    let (wanted, found) = (normalize_text(track.album.as_deref().unwrap_or("")), normalize_text(&album.name));
    let has = |text: &str, word: &str| text.split(' ').any(|w| w == word);
    if LIVE_ALBUMS.iter().any(|word| has(&found, word) && !has(&wanted, word)) {
        -VERSION_PENALTY
    } else if similarity(&wanted, &found) >= 0.8 {
        0.05
    } else {
        0.0
    }
}

// the best at or above accept, looking first at ones of about the same length, since live, sped-up and extended takes run differently
pub(super) fn pick<'a>(track: &ImportedTrack, songs: &'a [SongItem], accept: f64) -> Option<&'a SongItem> {
    let best = |close: bool| {
        songs
            .iter()
            .filter(|s| !close || length_gap(track, s).is_some_and(|gap| gap <= CLOSE_SECONDS))
            .map(|s| (s, score(track, s)))
            .filter(|(_, score)| *score >= accept)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s)
    };
    best(true).or_else(|| best(false))
}

async fn search(tube: &InnerTube, query: &str, filter: &str) -> Result<Vec<SongItem>, String> {
    let mut trouble = String::new();
    for attempt in 0..3u64 {
        match tube.search(query, filter).await {
            Ok(found) => {
                let songs = found.items.into_iter().filter_map(|item| if let YTItem::Song(song) = item { Some(song) } else { None });
                return Ok(songs.take(10).collect());
            }
            Err(e) => trouble = e,
        }
        tokio::time::sleep(Duration::from_millis(600 * (attempt + 1))).await;
    }
    Err(trouble)
}

fn query(track: &ImportedTrack) -> String {
    format!("{} {}", clean_title(&track.title), split_artists(&track.artist).first().map(String::as_str).unwrap_or("")).trim().to_string()
}

// the song this most likely is, none when nothing fits, and an error only when youtube music couldn't be asked
pub async fn find(tube: &InnerTube, track: &ImportedTrack) -> Result<Option<SongItem>, String> {
    if let Some(id) = &track.video_id {
        return Ok(Some(SongItem {
            id: id.clone(),
            title: track.title.clone(),
            artists: split_artists(&track.artist).into_iter().map(|name| ArtistRef { name, id: None }).collect(),
            album: None,
            duration: track.duration_ms.map(|ms| ms / 1000),
            thumbnail: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
            explicit: false,
            music_video_type: None,
            source: None,
        }));
    }
    // a title alone is a guess, so people pick those themselves
    if split_artists(&track.artist).is_empty() {
        return Ok(None);
    }
    let first = query(track);
    let mut songs = search(tube, &first, "songs").await?;
    if let Some(song) = pick(track, &songs, SONG_ACCEPT) {
        return Ok(Some(song.clone()));
    }
    // the plain title, or the album, when a cleaned one found nothing
    let raw = format!("{} {}", track.title, split_artists(&track.artist)[0]);
    let second = if raw.to_lowercase() != first.to_lowercase() { Some(raw) } else { track.album.as_ref().map(|album| format!("{} {album}", clean_title(&track.title))) };
    if let Some(second) = second {
        let more = search(tube, &second, "songs").await?;
        if let Some(song) = pick(track, &more, SONG_ACCEPT) {
            return Ok(Some(song.clone()));
        }
        songs.extend(more);
    }
    // some songs are only on youtube as videos
    let videos = search(tube, &first, "videos").await?;
    Ok(pick(track, &videos, VIDEO_ACCEPT).or_else(|| pick(track, &songs, LAST_RESORT)).cloned())
}

// what a search turns up for a song that wasn't found, best first, for people to pick from
pub async fn candidates(tube: &InnerTube, track: &ImportedTrack) -> Result<Vec<SongItem>, String> {
    let words = query(track);
    let (songs, videos) = tokio::join!(search(tube, &words, "songs"), search(tube, &words, "videos"));
    let mut seen = HashSet::new();
    let mut found: Vec<SongItem> = match (songs, videos) {
        (Err(e), Err(_)) => return Err(e),
        (songs, videos) => songs.into_iter().chain(videos).flatten().filter(|s| seen.insert(s.id.clone())).collect(),
    };
    found.sort_by(|a, b| score(track, b).total_cmp(&score(track, a)));
    found.truncate(6);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, title: &str, artist: &str, seconds: i64) -> SongItem {
        SongItem {
            id: id.into(),
            title: title.into(),
            artists: vec![ArtistRef { name: artist.into(), id: None }],
            album: None,
            duration: Some(seconds),
            thumbnail: String::new(),
            explicit: false,
            music_video_type: None,
            source: None,
        }
    }

    fn track(title: &str, artist: &str, seconds: i64) -> ImportedTrack {
        ImportedTrack { title: title.into(), artist: artist.into(), duration_ms: Some(seconds * 1000), ..Default::default() }
    }

    #[test]
    fn title_noise_is_stripped() {
        for (raw, clean) in [("Yesterday - Remastered 2009", "yesterday"), ("Solar Eclipse (feat. Don Toliver)", "solar eclipse"), ("Song [Official Music Video]", "song"), ("Song feat. Someone", "song"), ("Song (Remix)", "song remix")] {
            assert_eq!(normalize_title(raw), clean);
        }
        assert_eq!(normalize_text("Café"), "cafe");
    }

    #[test]
    fn artists_split_on_common_separators() {
        assert_eq!(split_artists("Pitbull, Sensato"), ["Pitbull", "Sensato"]);
        assert_eq!(split_artists("Drake & Don Toliver"), ["Drake", "Don Toliver"]);
        assert_eq!(split_artists("A feat. B, C"), ["A", "B", "C"]);
    }

    #[test]
    fn similarity_handles_scripts_without_spaces() {
        assert_eq!(similarity("夜に駆ける", "夜に駆ける"), 1.0);
        assert!(similarity("夜に駆ける", "夜に駆けるyoasobi") >= 0.8);
        assert!(similarity("blinding lights", "lights blinding") >= 0.99);
        assert!(similarity("blinding lights", "save your tears") < 0.4);
    }

    #[test]
    fn the_same_title_by_someone_else_is_turned_down() {
        let wanted = track("Lost Umbrella", "INABAKUMORI", 200);
        let (wrong, right) = (song("wrong", "Lost Umbrella", "hrstnk", 200), song("right", "Lost Umbrella", "INABAKUMORI", 200));
        assert!(score(&wanted, &wrong) < 0.5 && score(&wanted, &right) >= 0.8);
        assert!(pick(&wanted, std::slice::from_ref(&wrong), SONG_ACCEPT).is_none());
        assert_eq!(pick(&wanted, &[wrong, right], SONG_ACCEPT).unwrap().id, "right");
    }

    #[test]
    fn live_and_remix_versions_lose_unless_asked_for() {
        let versions = [song("live", "Song (Live)", "Band", 241), song("remix", "Song (Remix)", "Band", 200), song("studio", "Song", "Band", 203)];
        assert_eq!(pick(&track("Song", "Band", 201), &versions, SONG_ACCEPT).unwrap().id, "studio");
        assert_eq!(pick(&track("Song - Live", "Band", 240), &versions, SONG_ACCEPT).unwrap().id, "live");
        assert_eq!(pick(&track("Song (Remix)", "Band", 200), &versions, SONG_ACCEPT).unwrap().id, "remix");
        // "alive" isn't a live version
        assert_eq!(pick(&track("Alive", "Band", 200), &[song("a", "Alive", "Band", 200)], SONG_ACCEPT).unwrap().id, "a");
    }

    #[test]
    fn hindi_titles_match_themselves() {
        assert_eq!(pick(&track("तुम ही हो", "Arijit Singh", 262), &[song("other", "चन्ना मेरेया", "Arijit Singh", 262), song("tum", "तुम ही हो", "Arijit Singh", 261)], SONG_ACCEPT).unwrap().id, "tum");
    }
}
