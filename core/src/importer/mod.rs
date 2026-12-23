// brings playlists over from spotify, apple music and csv files, without signing in anywhere (the phone's LinkImporter.kt, CsvImport.kt and TrackMatcher.kt)

mod csv;
mod links;
mod matcher;

pub use csv::parse_csv;
pub use links::{fetch, is_supported_link};
pub use matcher::{candidates, find};

use serde::{Deserialize, Serialize};

// one song as the other service names it, before it's found on youtube music
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTrack {
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    // a mochy csv knows the exact song already
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_id: Option<String>,
}

impl ImportedTrack {
    // the same song in a later copy of the playlist gets the same key, so an update only brings what's new
    pub fn key(&self) -> String {
        format!("{}|{}", matcher::normalize_text(&self.title), matcher::normalize_text(&self.artist))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedPlaylist {
    pub name: String,
    pub cover: Option<String>,
    // where it came from, which is how importing the same one again is noticed
    pub source: String,
    // the songs people liked rather than a playlist
    pub liked: bool,
    pub tracks: Vec<ImportedTrack>,
    // how many songs the service says there are, when that's more than it gave out
    pub declared: Option<usize>,
    pub capped: bool,
}
