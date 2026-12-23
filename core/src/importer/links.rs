// reads a public playlist, album or song off spotify's and apple music's own web pages

use super::{ImportedPlaylist, ImportedTrack};
use base64::Engine;
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

// the web pages only answer browsers with the data in them
const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36";
// spotify's public player lists this many songs and no more
const SPOTIFY_LIMIT: usize = 100;
const PAGE_LIMIT: usize = 12 * 1024 * 1024;
const SHORT_HOSTS: [&str; 4] = ["spotify.link", "spotify.app.link", "spoti.fi", "apple.co"];

#[derive(Clone, Debug, PartialEq)]
enum Link {
    Spotify { kind: String, id: String },
    // the address without tracking, and the country it was shared from
    Apple { kind: String, id: String, country: Option<String> },
}

impl Link {
    fn page(&self, country: &str) -> String {
        match self {
            Link::Spotify { kind, id } => format!("https://open.spotify.com/embed/{kind}/{id}"),
            Link::Apple { kind, id, .. } => format!("https://music.apple.com/{country}/{kind}/{id}"),
        }
    }

    fn source(&self) -> String {
        match self {
            Link::Spotify { kind, id } => format!("spotify:{kind}:{id}"),
            Link::Apple { kind, id, .. } => format!("apple:{kind}:{id}"),
        }
    }
}

// people often paste "listen to this! https://...", so only the address is taken
fn address(text: &str) -> Option<Url> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("spotify:") {
        return Url::parse(&format!("https://open.spotify.com/{}", rest.replace(':', "/"))).ok();
    }
    static WEB: OnceLock<Regex> = OnceLock::new();
    let found = WEB.get_or_init(|| Regex::new(r"https?://\S+").expect("address pattern")).find(text)?;
    Url::parse(found.as_str().trim_end_matches(['.', ',', ')', '"', '\'', '>', ']'])).ok()
}

fn is_short(url: &Url) -> bool {
    url.host_str().is_some_and(|host| SHORT_HOSTS.contains(&host))
}

fn read(url: &Url) -> Option<Link> {
    let parts: Vec<&str> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
    match url.host_str()? {
        "open.spotify.com" => {
            let at = parts.iter().position(|p| matches!(*p, "playlist" | "album" | "track"))?;
            let id = parts.get(at + 1).filter(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))?;
            Some(Link::Spotify { kind: parts[at].to_string(), id: id.to_string() })
        }
        "music.apple.com" | "geo.music.apple.com" | "beta.music.apple.com" | "classical.music.apple.com" | "itunes.apple.com" => {
            let at = parts.iter().position(|p| matches!(*p, "playlist" | "album" | "song"))?;
            let country = parts[..at].iter().find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic())).map(|c| c.to_lowercase());
            let id = parts.get(at + 1..)?.last().copied().filter(|id| is_apple_id(id))?;
            // a song is shared as its album with the song picked out
            let picked = url.query_pairs().find(|(k, _)| k == "i").map(|(_, v)| v.into_owned()).filter(|v| is_apple_id(v));
            Some(match picked {
                Some(song) if parts[at] == "album" => Link::Apple { kind: "song".into(), id: song, country },
                _ => Link::Apple { kind: parts[at].to_string(), id: id.to_string(), country },
            })
        }
        _ => None,
    }
}

fn is_apple_id(id: &str) -> bool {
    let id = id.strip_prefix("id").unwrap_or(id);
    let numeric = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    numeric || (id.starts_with("pl.") && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')))
}

pub fn is_supported_link(text: &str) -> bool {
    address(text).is_some_and(|url| is_short(&url) || read(&url).is_some())
}

pub async fn fetch(http: &reqwest::Client, text: &str) -> Result<ImportedPlaylist, String> {
    let url = address(text).ok_or("Paste a Spotify or Apple Music link.")?;
    let link = if is_short(&url) { follow(http, url).await? } else { read(&url) }.ok_or("That link isn't a Spotify or Apple Music playlist, album or song.")?;
    let countries: Vec<&str> = match &link {
        Link::Spotify { .. } => vec![""],
        // some playlists only open in the country they were shared from
        Link::Apple { country, .. } => {
            let mut list = vec![country.as_deref().unwrap_or("us")];
            list.extend(["us", "gb"].into_iter().filter(|c| Some(*c) != country.as_deref() && (country.is_some() || *c != "us")));
            list
        }
    };
    let mut trouble = String::new();
    for country in countries {
        let parsed = match page(http, &link.page(country)).await {
            Ok((_, html)) => match &link {
                Link::Spotify { kind, .. } => parse_spotify(&html, kind),
                Link::Apple { kind, .. } => parse_apple(&html, kind),
            },
            Err(e) => Err(e),
        };
        match parsed {
            Ok(playlist) => return Ok(ImportedPlaylist { source: link.source(), ..playlist }),
            Err(e) => trouble = e,
        }
    }
    Err(trouble)
}

// a short link either redirects or answers with a page that names the real address
async fn follow(http: &reqwest::Client, url: Url) -> Result<Option<Link>, String> {
    let (landed, html) = page(http, url.as_str()).await?;
    if let Some(link) = read(&landed) {
        return Ok(Some(link));
    }
    static INSIDE: OnceLock<Regex> = OnceLock::new();
    let inside = INSIDE.get_or_init(|| Regex::new(r#"https://(?:open\.spotify\.com|music\.apple\.com)/[^\s"'<>\\]+"#).expect("link pattern"));
    Ok(inside.find_iter(&html).find_map(|m| read(&Url::parse(m.as_str()).ok()?)))
}

async fn page(http: &reqwest::Client, url: &str) -> Result<(Url, String), String> {
    let offline = "Couldn't open that link. Check your connection and try again.";
    let mut response = http
        .get(url)
        .header("User-Agent", BROWSER)
        .header("Accept-Language", "en")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|_| offline)?;
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 | 404 | 410 => return Err("That playlist is private or doesn't exist anymore.".into()),
        429 => return Err("The service is busy. Wait a minute and try again.".into()),
        _ => return Err("The service didn't answer. Try again in a bit.".into()),
    }
    let landed = response.url().clone();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| offline)? {
        if bytes.len() + chunk.len() > PAGE_LIMIT {
            return Err("That page is too big to read.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((landed, String::from_utf8_lossy(&bytes).into_owned()))
}

// the contents of the page's <script> with this id
fn script<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let mark = html.find(&format!("id=\"{id}\""))?;
    let start = mark + html[mark..].find('>')? + 1;
    Some(html[start..start + html[start..].find("</script>")?].trim())
}

fn words(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(|s| s.replace('\u{a0}', " ").trim().to_string()).filter(|s| !s.is_empty())
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn joined(items: &[Value], key: &str) -> String {
    items.iter().filter_map(|i| words(i, key)).collect::<Vec<_>>().join(", ")
}

fn parse_spotify(html: &str, kind: &str) -> Result<ImportedPlaylist, String> {
    let entity = script(html, "__NEXT_DATA__")
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|v| v.pointer("/props/pageProps/state/data/entity").cloned())
        .or_else(|| {
            let raw = base64::engine::general_purpose::STANDARD.decode(script(html, "initial-state")?).ok()?;
            serde_json::from_slice::<Value>(&raw).ok()?.pointer("/data/entity").cloned()
        })
        .filter(Value::is_object)
        .ok_or("Spotify didn't show the songs. The playlist may be private.")?;
    let name = words(&entity, "name").or_else(|| words(&entity, "title")).unwrap_or_else(|| "Spotify playlist".into());
    let images = entity.pointer("/coverArt/sources").and_then(Value::as_array);
    let cover = images.and_then(|all| all.iter().max_by_key(|i| i.get("width").and_then(Value::as_i64).unwrap_or(0))).and_then(|i| words(i, "url"));
    let tracks: Vec<ImportedTrack> = if kind == "track" {
        let artist = joined(list(&entity, "artists"), "name");
        let artist = if artist.is_empty() { words(&entity, "subtitle").unwrap_or_default() } else { artist };
        vec![ImportedTrack { title: name.clone(), artist, duration_ms: entity.get("duration").and_then(Value::as_i64), ..Default::default() }]
    } else {
        list(&entity, "trackList")
            .iter()
            .filter_map(|t| {
                Some(ImportedTrack {
                    title: words(t, "title")?,
                    artist: words(t, "subtitle").unwrap_or_default(),
                    album: (kind == "album").then(|| name.clone()),
                    duration_ms: t.get("duration").and_then(Value::as_i64),
                    video_id: None,
                })
            })
            .collect()
    };
    if tracks.is_empty() {
        return Err("Spotify didn't list any songs there. The playlist may be private or empty.".into());
    }
    let capped = kind == "playlist" && tracks.len() >= SPOTIFY_LIMIT;
    Ok(ImportedPlaylist { name, cover, tracks, capped, ..Default::default() })
}

fn parse_apple(html: &str, kind: &str) -> Result<ImportedPlaylist, String> {
    let gone = "Apple Music didn't show the songs. The playlist may be private.";
    let root: Value = script(html, "serialized-server-data").and_then(|raw| serde_json::from_str(raw).ok()).ok_or(gone)?;
    let page = root.pointer("/data/0/data").or_else(|| root.pointer("/0/data")).ok_or(gone)?;
    let sections = list(page, "sections");
    let is = |section: &&Value, kinds: &[&str]| section.get("itemKind").and_then(Value::as_str).is_some_and(|k| kinds.contains(&k));
    let header = sections.iter().find(|s| is(s, &["containerDetailHeaderLockup", "songDetailHeaderLockup"])).and_then(|s| list(s, "items").first());
    let name = header.and_then(|h| words(h, "title")).unwrap_or_else(|| "Apple Music playlist".into());
    let owner = header.map(|h| joined(list(h, "subtitleLinks"), "title")).unwrap_or_default();
    let tracks: Vec<ImportedTrack> = sections
        .iter()
        .filter(|s| is(s, &["trackLockup", "songLockup", "musicTrackLockup"]))
        .flat_map(|s| list(s, "items"))
        .filter_map(|t| {
            let artists = joined(list(t, "subtitleLinks"), "title");
            Some(ImportedTrack {
                title: words(t, "title")?,
                // an album's songs leave the artist to the header, while a playlist's header names whoever made the list
                artist: words(t, "artistName").or(Some(artists).filter(|a| !a.is_empty())).or_else(|| (kind != "playlist").then(|| owner.clone())).unwrap_or_default(),
                album: if kind == "album" { Some(name.clone()) } else { list(t, "tertiaryLinks").first().and_then(|a| words(a, "title")) },
                duration_ms: t.get("duration").and_then(Value::as_i64),
                video_id: None,
            })
        })
        .collect();
    if tracks.is_empty() {
        return Err("Apple Music didn't list any songs there. The playlist may be private or empty.".into());
    }
    let cover = header.and_then(|h| h.pointer("/artwork/dictionary/url")).and_then(Value::as_str).map(|u| u.replace("{w}", "600").replace("{h}", "600").replace("{c}", "bb").replace("{f}", "jpg"));
    let declared = header.and_then(|h| h.get("trackCount")).and_then(Value::as_u64).map(|n| n as usize).filter(|n| *n > tracks.len());
    Ok(ImportedPlaylist { name, cover, tracks, declared, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(text: &str) -> Option<Link> {
        read(&address(text)?)
    }

    fn spotify(kind: &str, id: &str) -> Option<Link> {
        Some(Link::Spotify { kind: kind.into(), id: id.into() })
    }

    #[test]
    fn reads_the_links_people_paste() {
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        assert_eq!(link(&format!("https://open.spotify.com/intl-id/playlist/{id}?si=abc")), spotify("playlist", id));
        assert_eq!(link(&format!("Check this out! https://open.spotify.com/track/{id}).")), spotify("track", id));
        assert_eq!(link(&format!("spotify:album:{id}")), spotify("album", id));
        let apple = |kind: &str, id: &str, country: Option<&str>| Some(Link::Apple { kind: kind.into(), id: id.into(), country: country.map(Into::into) });
        assert_eq!(link("https://music.apple.com/in/playlist/road-trip/pl.u-abcDEF123"), apple("playlist", "pl.u-abcDEF123", Some("in")));
        assert_eq!(link("https://music.apple.com/playlist/pl.f4d106fed2bd41149aaacabb233eb5eb"), apple("playlist", "pl.f4d106fed2bd41149aaacabb233eb5eb", None));
        assert_eq!(link("https://geo.music.apple.com/jp/album/test/123?i=456"), apple("song", "456", Some("jp")));
        assert!(is_supported_link("https://spotify.link/abc") && is_supported_link("https://apple.co/3xyz"));
    }

    #[test]
    fn turns_away_everything_else() {
        for text in ["", "hello", "https://example.com/playlist/37i9dQZF1DXcBWIGoYBM5M", "https://open.spotify.com/user/someone", "https://open.spotify.com/playlist/short",
            "https://open.spotify.com.evil.example/playlist/37i9dQZF1DXcBWIGoYBM5M", "https://music.apple.com/us/artist/queen/3296287", "https://music.apple.com/us/album/../x"] {
            assert!(!is_supported_link(text), "{text}");
        }
    }

    #[test]
    fn spotify_playlist_page() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Late Night","subtitle":"Curator",
            "coverArt":{"sources":[{"url":"https://i.scdn.co/sm.jpg","width":300},{"url":"https://i.scdn.co/lg.jpg","width":640}]},
            "trackList":[{"title":"Nightcall","subtitle":"Kavinsky,\u00a0Lovefoxxx","duration":258000},{"subtitle":"no title"}]}}}}}}</script>"#;
        let found = parse_spotify(html, "playlist").unwrap();
        assert_eq!((found.name.as_str(), found.cover.as_deref(), found.capped), ("Late Night", Some("https://i.scdn.co/lg.jpg"), false));
        assert_eq!(found.tracks, [ImportedTrack { title: "Nightcall".into(), artist: "Kavinsky, Lovefoxxx".into(), duration_ms: Some(258_000), ..Default::default() }]);
    }

    #[test]
    fn spotify_says_when_a_long_playlist_was_cut() {
        let tracks: Vec<Value> = (0..100).map(|i| serde_json::json!({ "title": format!("Song {i}"), "subtitle": "Band" })).collect();
        let entity = serde_json::json!({ "props": { "pageProps": { "state": { "data": { "entity": { "name": "Long", "trackList": tracks } } } } } });
        let html = format!("<script id=\"__NEXT_DATA__\">{entity}</script>");
        assert!(parse_spotify(&html, "playlist").unwrap().capped);
        assert!(!parse_spotify(&html, "album").unwrap().capped);
    }

    #[test]
    fn spotify_song_from_the_older_page() {
        let state = base64::engine::general_purpose::STANDARD.encode(r#"{"data":{"entity":{"name":"Solo Track","artists":[{"name":"Daft Punk"}],"duration":200000}}}"#);
        let found = parse_spotify(&format!("<script id=\"initial-state\" type=\"text/plain\">{state}</script>"), "track").unwrap();
        assert_eq!((found.tracks[0].title.as_str(), found.tracks[0].artist.as_str()), ("Solo Track", "Daft Punk"));
    }

    #[test]
    fn apple_playlist_page_that_left_songs_out() {
        let html = r#"<script type="application/json" id="serialized-server-data">{"data":[{"data":{"sections":[
            {"itemKind":"containerDetailHeaderLockup","items":[{"title":"Road Trip","trackCount":3,"subtitleLinks":[{"title":"Some Curator"}],"artwork":{"dictionary":{"url":"https://is1.example/{w}x{h}{c}.{f}"}}}]},
            {"itemKind":"trackLockup","items":[
                {"title":"One","artistName":"A","duration":1000,"tertiaryLinks":[{"title":"LP"}]},
                {"title":"Two","subtitleLinks":[{"title":"B"},{"title":"C"}]},
                {"title":"Three"}]}]}}]}</script>"#;
        let found = parse_apple(html, "playlist").unwrap();
        assert_eq!((found.name.as_str(), found.cover.as_deref(), found.declared), ("Road Trip", Some("https://is1.example/600x600bb.jpg"), None));
        let artists: Vec<_> = found.tracks.iter().map(|t| t.artist.as_str()).collect();
        // whoever made the playlist is never taken for the artist
        assert_eq!(artists, ["A", "B, C", ""]);
        assert_eq!(found.tracks[0].album.as_deref(), Some("LP"));
        assert_eq!(parse_apple(&html.replace("\"trackCount\":3", "\"trackCount\":250"), "playlist").unwrap().declared, Some(250));
        assert_eq!(parse_apple(html, "album").unwrap().tracks[2].artist, "Some Curator");
    }

    // asks the real sites, so it runs on github and says when either changes its pages
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn the_real_sites_still_list_their_songs() {
        let http = reqwest::Client::new();
        for link in ["https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M", "https://music.apple.com/us/playlist/todays-hits/pl.f4d106fed2bd41149aaacabb233eb5eb"] {
            let found = fetch(&http, link).await.unwrap_or_else(|e| panic!("{link}: {e}"));
            println!("{}: {} songs, first {:?}", found.name, found.tracks.len(), found.tracks[0]);
            assert!(found.tracks.len() > 10 && found.tracks.iter().all(|t| !t.title.is_empty() && !t.artist.is_empty()), "{link}");
        }
    }

    #[test]
    fn private_empty_and_broken_pages_say_so() {
        for html in ["", "<html>Page not found</html>", "<script id=\"__NEXT_DATA__\">{oops</script>", "<script id=\"serialized-server-data\">[]</script>"] {
            assert!(parse_spotify(html, "playlist").unwrap_err().contains("private"));
            assert!(parse_apple(html, "playlist").unwrap_err().contains("private"));
        }
    }
}
