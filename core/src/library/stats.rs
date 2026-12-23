// listening stats for a week, a month, a year or all time, counted from the plays the library keeps

use super::{Library, LibrarySong, PlayEvent};
use crate::youtube::models::SongItem;
use chrono::{DateTime, Datelike, Duration, Local, Months, NaiveDate, TimeZone, Timelike};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Week,
    Month,
    Year,
    All,
}

#[derive(Clone, Debug)]
pub struct Top {
    pub name: String,
    pub cover: String,
    pub plays: usize,
    pub minutes: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    // "December 2026", "2026", "14 - 20 December" or nothing for all time
    pub label: String,
    pub plays: usize,
    pub minutes: f64,
    // the same length of time just before this one, none for all time
    pub before: Option<f64>,
    pub songs: usize,
    pub artists: usize,
    // heard here for the first time ever
    pub new_songs: usize,
    pub new_artists: usize,
    pub top_songs: Vec<(SongItem, usize, f64)>,
    pub top_artists: Vec<Top>,
    pub top_albums: Vec<Top>,
    // minutes from monday to sunday, and by the hour of the day
    pub weekdays: [f64; 7],
    pub hours: [f64; 24],
    // minutes over the span, a bar a day, or a month for a year and longer
    pub bars: Vec<(String, f64)>,
    pub active_days: usize,
    pub streak: usize,
    pub busiest: Option<(String, f64)>,
    // the song played most in a single day
    pub on_loop: Option<(SongItem, String, usize)>,
    pub first: Option<SongItem>,
    // how much of the library's history reaches further back, so the page knows whether to offer a step back
    pub has_earlier: bool,
}

fn midnight(day: NaiveDate) -> i64 {
    // a midnight a clock change skips is the hour after it
    let at = |h| day.and_hms_opt(h, 0, 0).and_then(|t| Local.from_local_datetime(&t).earliest());
    at(0).or_else(|| at(1)).map_or(0, |t| t.timestamp_millis())
}

// where a span starts and ends, back being how many of them ago
pub fn bounds(span: Span, back: u32, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    match span {
        Span::Week => {
            let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()) + 7 * i64::from(back));
            (monday, monday + Duration::days(7))
        }
        Span::Month => {
            let first = today.with_day(1).unwrap_or(today);
            let from = first.checked_sub_months(Months::new(back)).unwrap_or(first);
            (from, from.checked_add_months(Months::new(1)).unwrap_or(from))
        }
        Span::Year => {
            let year = today.year() - back as i32;
            (NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or(today), NaiveDate::from_ymd_opt(year + 1, 1, 1).unwrap_or(today))
        }
        Span::All => (NaiveDate::MIN, today + Duration::days(1)),
    }
}

fn label(span: Span, from: NaiveDate, to: NaiveDate) -> String {
    let last = to.pred_opt().unwrap_or(to);
    match span {
        Span::Week if from.month() == last.month() => format!("{} - {}", from.format("%-d"), last.format("%-d %B")),
        Span::Week => format!("{} - {}", from.format("%-d %b"), last.format("%-d %b")),
        Span::Month => from.format("%B %Y").to_string(),
        Span::Year => from.format("%Y").to_string(),
        Span::All => String::new(),
    }
}

// what was really heard where some device said, the song's length where nobody did
fn heard(event: &PlayEvent, song: &LibrarySong) -> f64 {
    let ms = if event.play_time > 0 { event.play_time } else { song.item.duration.unwrap_or(200).max(0) * 1000 };
    ms as f64 / 60_000.0
}

fn ranked(counted: HashMap<String, Top>, keep: usize) -> Vec<Top> {
    let mut all: Vec<Top> = counted.into_values().collect();
    all.sort_by(|a, b| b.minutes.total_cmp(&a.minutes).then_with(|| a.name.cmp(&b.name)));
    all.truncate(keep);
    all
}

pub fn count(events: &[PlayEvent], songs: &HashMap<String, LibrarySong>, span: Span, back: u32, today: NaiveDate) -> Stats {
    let (from, to) = bounds(span, back, today);
    let (start, end) = (if span == Span::All { i64::MIN } else { midnight(from) }, midnight(to));
    let before = (span != Span::All).then(|| midnight(bounds(span, back + 1, today).0));
    let mut out = Stats { label: label(span, from, to), before: before.map(|_| 0.0), ..Stats::default() };

    let mut by_song: HashMap<&str, (usize, f64)> = HashMap::new();
    let (mut artists, mut albums) = (HashMap::new(), HashMap::new());
    let (mut known_songs, mut known_artists) = (HashSet::new(), HashSet::new());
    let mut days: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut loops: HashMap<(NaiveDate, &str), usize> = HashMap::new();
    // events are kept in the order they happened
    for event in events {
        let Some(song) = songs.get(&event.song_id) else { continue };
        let artist = song.item.artists.first().map(|a| a.name.as_str()).unwrap_or_default();
        if event.played_at < start {
            known_songs.insert(event.song_id.as_str());
            known_artists.insert(artist);
            out.has_earlier = true;
            if before.is_some_and(|before| event.played_at >= before) {
                *out.before.get_or_insert(0.0) += heard(event, song);
            }
            continue;
        }
        if event.played_at >= end {
            continue;
        }
        let Some(at) = DateTime::from_timestamp_millis(event.played_at).map(|t| t.with_timezone(&Local)) else { continue };
        let minutes = heard(event, song);
        out.first.get_or_insert_with(|| song.item.clone());
        out.plays += 1;
        out.minutes += minutes;
        out.weekdays[at.weekday().num_days_from_monday() as usize] += minutes;
        out.hours[at.hour() as usize] += minutes;
        *days.entry(at.date_naive()).or_default() += minutes;
        *loops.entry((at.date_naive(), &event.song_id)).or_default() += 1;
        let entry = by_song.entry(&event.song_id).or_default();
        *entry = (entry.0 + 1, entry.1 + minutes);
        out.new_songs += usize::from(known_songs.insert(&event.song_id));
        if !artist.is_empty() {
            out.new_artists += usize::from(known_artists.insert(artist));
        }
        let add = |to: &mut HashMap<String, Top>, name: &str| {
            let top = to.entry(name.to_string()).or_insert_with(|| Top { name: name.into(), cover: song.item.thumbnail.clone(), plays: 0, minutes: 0.0 });
            top.plays += 1;
            top.minutes += minutes;
        };
        for artist in song.item.artists.iter().take(2).filter(|a| !a.name.is_empty()) {
            add(&mut artists, &artist.name);
        }
        if let Some(album) = song.item.album.as_ref().filter(|a| !a.name.is_empty()) {
            add(&mut albums, &album.name);
        }
    }

    out.songs = by_song.len();
    out.artists = artists.len();
    let mut ranked_songs: Vec<(&str, (usize, f64))> = by_song.into_iter().collect();
    ranked_songs.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(b.1 .1.total_cmp(&a.1 .1)).then(a.0.cmp(b.0)));
    out.top_songs = ranked_songs.into_iter().take(20).filter_map(|(id, (plays, minutes))| Some((songs.get(id)?.item.clone(), plays, minutes))).collect();
    out.top_artists = ranked(artists, 20);
    out.top_albums = ranked(albums, 20);

    out.active_days = days.len();
    let mut run = 0;
    let mut last: Option<NaiveDate> = None;
    for day in days.keys() {
        run = if last.is_some_and(|l| l.succ_opt() == Some(*day)) { run + 1 } else { 1 };
        out.streak = out.streak.max(run);
        last = Some(*day);
    }
    let said = |day: &NaiveDate| day.format("%-d %B").to_string();
    out.busiest = days.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(day, minutes)| (said(day), *minutes));
    out.on_loop = loops
        .into_iter()
        .filter(|(_, plays)| *plays >= 3)
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .and_then(|((day, id), plays)| Some((songs.get(id)?.item.clone(), said(&day), plays)));
    out.bars = bars(&days, span, from, to);
    out
}

fn bars(days: &BTreeMap<NaiveDate, f64>, span: Span, from: NaiveDate, to: NaiveDate) -> Vec<(String, f64)> {
    if matches!(span, Span::Week | Span::Month) {
        return from.iter_days().take_while(|d| *d < to).map(|d| (d.format(if span == Span::Week { "%a" } else { "%-d" }).to_string(), days.get(&d).copied().unwrap_or(0.0))).collect();
    }
    let month = |d: &NaiveDate| (d.year(), d.month());
    let mut minutes: BTreeMap<(i32, u32), f64> = BTreeMap::new();
    for (day, m) in days {
        *minutes.entry(month(day)).or_default() += m;
    }
    let (Some(first), Some(last)) = (days.keys().next(), days.keys().last()) else { return Vec::new() };
    let first = if span == Span::Year { from } else { first.with_day(1).unwrap_or(*first) };
    let last = if span == Span::Year { to.pred_opt().unwrap_or(to) } else { *last };
    (0..)
        .map_while(|n| first.checked_add_months(Months::new(n)).filter(|m| *m <= last))
        .map(|m| (m.format(if span == Span::Year { "%b" } else { "%b %y" }).to_string(), minutes.get(&month(&m)).copied().unwrap_or(0.0)))
        .collect()
}

impl Library {
    pub async fn stats(&self, span: Span, back: u32) -> Stats {
        let store = self.data.read().await;
        count(&store.events, &store.songs, span, back, Local::now().date_naive())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::youtube::models::{AlbumRef, ArtistRef};

    fn song(id: &str, artist: &str) -> (String, LibrarySong) {
        let artist = ArtistRef { name: artist.into(), id: None };
        let album = AlbumRef { name: format!("{} album", artist.name), id: String::new() };
        let item = SongItem { artists: vec![artist], album: Some(album), duration: Some(180), ..serde_json::from_value(serde_json::json!({ "id": id, "title": id, "artists": [], "thumbnail": "", "explicit": false })).unwrap() };
        (id.into(), LibrarySong { id: id.into(), item, liked_at: None, last_played_at: None, play_count: 0, listened_ms: 0 })
    }

    fn play(id: &str, day: &str, hour: u32, play_time: i64) -> PlayEvent {
        let day: NaiveDate = day.parse().unwrap();
        PlayEvent { song_id: id.into(), played_at: midnight(day) + i64::from(hour) * 3_600_000 + 60_000, play_time }
    }

    #[test]
    fn a_month_is_counted_apart_from_the_one_before() {
        let songs = HashMap::from([song("a", "Ann"), song("b", "Ben"), song("c", "Ann")]);
        let events = [
            play("a", "2026-11-20", 9, 0),
            play("a", "2026-12-07", 9, 60_000),
            play("b", "2026-12-07", 22, 0),
            play("b", "2026-12-08", 22, 0),
            play("b", "2026-12-08", 23, 0),
            play("b", "2026-12-08", 23, 0),
            play("c", "2026-12-10", 8, 0),
            play("gone", "2026-12-10", 8, 0),
        ];
        let today = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let s = count(&events, &songs, Span::Month, 0, today);
        assert_eq!((s.label.as_str(), s.plays, s.songs, s.artists), ("December 2026", 6, 3, 2));
        assert_eq!((s.minutes, s.before), (16.0, Some(3.0)));
        assert_eq!((s.new_songs, s.new_artists), (2, 1));
        assert_eq!(s.top_songs.iter().map(|t| (t.0.id.as_str(), t.1)).collect::<Vec<_>>()[0], ("b", 4));
        assert_eq!(s.top_artists[0].name, "Ben");
        assert_eq!((s.streak, s.active_days, s.bars.len()), (2, 3, 31));
        assert_eq!(s.weekdays[0], 4.0);
        assert_eq!(s.hours[23], 6.0);
        assert_eq!(s.on_loop.map(|(song, day, n)| (song.id, day, n)), Some(("b".into(), "8 December".into(), 3)));
        assert!(s.has_earlier);
        let year = count(&events, &songs, Span::Year, 0, today);
        assert_eq!((year.bars.len(), year.plays, year.has_earlier), (12, 7, false));
        let all = count(&events, &songs, Span::All, 0, today);
        assert_eq!((all.bars.len(), all.plays, all.before), (2, 7, None));
        assert_eq!(count(&[], &songs, Span::All, 0, today).plays, 0);
    }

    #[test]
    fn spans_step_back_over_year_ends() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(bounds(Span::Month, 1, today), (day("2025-12-01"), day("2026-01-01")));
        assert_eq!(bounds(Span::Week, 0, today), (day("2025-12-29"), day("2026-01-05")));
        assert_eq!(bounds(Span::Year, 2, today), (day("2024-01-01"), day("2025-01-01")));
    }
}
