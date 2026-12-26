// about a song: who made it and its story on one side, how its sound gets here on the other, in the shared sheet

use super::settings_prefs::{pref_str, set_pref};
use super::settings::action_pill;
use super::sheet::{head, Page};
use super::{moth, Shell};
use crate::audio::AudioStats;
use crate::backend::{format_bytes, CollectionId, StreamMeta};
use crate::gfx::{Align, Rect};
use crate::pages::{Covers, Opened};
use crate::theme::{bold, font, title, ACCENT, LINE, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, image, paint, row, text, text_raw, El, Id, Painter, Ui};
use crate::widgets::{heading, hover, line, list_row, word_button};
use mochy_core::song_about::{AboutSource, SongAbout};
use mochy_core::youtube::models::SongItem;
use serde_json::json;

// caches the latest song about payload so reopening the menu shows it right away
#[derive(Default)]
pub(crate) struct SongAboutCache {
    song_id: Option<String>,
    about: Option<SongAbout>,
}

impl SongAboutCache {
    pub fn prepare(&mut self, song: &SongItem) {
        if self.song_id.as_deref() != Some(song.id.as_str()) {
            self.song_id = Some(song.id.clone());
            self.about = Some(SongAbout::initial(song));
        }
    }

    pub fn accept(&mut self, song_id: &str, about: SongAbout) {
        if self.song_id.as_deref() == Some(song_id) {
            self.about = Some(about);
        }
    }

    pub fn get(&self, song: &SongItem) -> SongAbout {
        if self.song_id.as_deref() == Some(song.id.as_str()) {
            if let Some(about) = &self.about {
                return about.clone();
            }
        }
        SongAbout::initial(song)
    }
}

fn picked_source(shell: &Shell) -> AboutSource {
    AboutSource::from_id(pref_str(&shell.settings, &["nowPlaying", "aboutSongSource"], "genius"))
}

fn set_picked_source(shell: &mut Shell, source: AboutSource) {
    set_pref(&mut shell.settings, &["nowPlaying", "aboutSongSource"], json!(source.id()));
    shell.backend.update_settings(shell.settings.clone());
}

pub(super) fn clicks(shell: &mut Shell, ui: &Ui, page: Page, song: &SongItem) {
    if ui.clicked(id("sheet-back")) {
        shell.sheet.step_back();
        return;
    }
    if ui.clicked(id("sd-song")) {
        shell.sheet.set_page(Page::SongDetails);
        return;
    }
    if ui.clicked(id("sd-sound")) {
        shell.sheet.set_page(Page::StreamInfo);
        return;
    }
    let about = shell.song_about.get(song);
    if page == Page::AboutSource {
        for (i, src) in AboutSource::ALL.into_iter().enumerate() {
            if ui.clicked(id_at("sd-src-opt", i)) {
                set_picked_source(shell, src);
                shell.sheet.set_page(Page::SongDetails);
                return;
            }
        }
        return;
    }
    if page != Page::SongDetails {
        return;
    }
    if ui.clicked(id("sd-album-row")) {
        if let Some(album) = song.album.clone() {
            shell.sheet.close();
            shell.full_open = false;
            shell.open(Opened { id: CollectionId::Album(album.id), title: album.name, cover: Some(song.thumbnail.clone()) }, ui.clicked_rect());
        }
        return;
    }
    for (i, (aid, name, _)) in credited(song, &about).into_iter().enumerate() {
        if ui.clicked(id_at("sd-artist", i)) {
            shell.sheet.close();
            shell.full_open = false;
            shell.open_artist(aid, name, ui.clicked_rect());
            return;
        }
    }
    let source = picked_source(shell);
    if ui.clicked(id("sd-source")) {
        shell.sheet.set_page(Page::AboutSource);
    } else if ui.clicked(id("sd-about-switch")) {
        if let Some(other) = about.first_other_with_text(source) {
            set_picked_source(shell, other);
        }
    } else if ui.clicked(id("sd-about-credit")) {
        if let Some(url) = about.url_for(source) {
            let _ = mochy_core::integrations::open_in_browser(url);
        }
    } else if let Some(link) = about.links.iter().enumerate().find(|(i, _)| ui.clicked(id_at("sd-store", *i))).map(|(_, l)| l) {
        let _ = mochy_core::integrations::open_in_browser(&link.url);
    }
}

// everyone who has a page to open: who the song is by, then whoever else made it
fn credited(song: &SongItem, about: &SongAbout) -> Vec<(String, String, Option<String>)> {
    let mut all: Vec<(String, String, Option<String>)> = Vec::new();
    let named = song.artists.iter().map(|a| (a.id.clone(), a.name.clone(), None)).chain(about.artists.iter().map(|a| (a.id.clone(), a.name.clone(), a.image_url.clone())));
    for (aid, name, picture) in named {
        let Some(aid) = aid.filter(|i| !i.is_empty()) else { continue };
        match all.iter_mut().find(|(had, known, _)| *had == aid || known.eq_ignore_ascii_case(&name)) {
            Some(had) => had.2 = had.2.take().or(picture),
            None => all.push((aid, name, picture)),
        }
    }
    all
}

pub(super) fn build<'a>(shell: &mut Shell, ui: &mut Ui, page: Page, song: &SongItem, scale: f32) -> (Vec<El<'a>>, f32) {
    let about = shell.song_about.get(song);
    let source = picked_source(shell);
    if page == Page::AboutSource {
        return (sources(ui, &about, source), 380.0);
    }
    let sound = page == Page::StreamInfo;
    let cards = sound.then(|| sound_cards(shell, song));
    let mut covers = shell.covers(scale);
    let art = covers.get(&song.thumbnail, 120.0, 120.0);
    let record = paint(move |p: &mut Painter<'_>, r: Rect| {
        moth::disc(p.scene, &[art.map(|a| (a, 1.0))], (r.x + r.w * 0.5, r.y + 62.0), 58.0, 0.0);
    });
    let centred = |words: String, style: crate::gfx::TextStyle| text_raw(words, style.align(Align::Center)).w_full();
    let mut body = vec![
        head(ui, "About this song"),
        record.w_full().h(134.0).no_shrink(),
        centred(song.title.clone(), title(24.0, TEXT)),
        centred(song.artist_names(), font(16.0, TEXT_SECONDARY)).margin(-4.0, 0.0, 4.0, 0.0),
        row().gap(20.0).no_shrink().child(word_button(ui, id("sd-song"), "The song", !sound)).child(word_button(ui, id("sd-sound"), "The sound", sound)),
    ];
    match cards {
        Some(cards) => body.extend(cards),
        None => the_song(ui, &mut covers, song, &about, source, &mut body),
    }
    (body, 640.0)
}

// one thing about it, its name on the left and what it is on the right
fn fact<'a>(name: String, value: impl crate::ui::IntoText<'a>) -> El<'a> {
    col().w_full().no_shrink().child(
        row().w_full().min_h(52.0).gap(18.0).py(10.0)
            .child(text(crate::i18n::tr(name.into()).into_owned(), bold(16.0, TEXT)).no_shrink())
            .child(text(value, font(16.0, TEXT_SECONDARY).align(Align::Right)).grow(1.0).min_w(0.0)),
    ).child(line())
}

fn waiting<'a>(w: f32) -> El<'a> {
    div().size(w, 11.0).radius(5.5).bg(LINE)
}

fn the_song<'a>(ui: &mut Ui, covers: &mut Covers<'_>, song: &SongItem, about: &SongAbout, source: AboutSource, body: &mut Vec<El<'a>>) {
    let round = |covers: &mut Covers<'_>, url: Option<&str>, corner: f32, glyph: &'static str| match url.filter(|u| !u.is_empty()).and_then(|u| covers.get(u, 88.0, 88.0)) {
        Some(picture) => image(picture).size(44.0, 44.0).radius(corner).no_shrink(),
        None => row().size(44.0, 44.0).radius(corner).center().no_shrink().bg(LINE).child(icon(glyph, 20.0, TEXT)),
    };
    let mut list = col().w_full().no_shrink();
    for (i, (_, name, picture)) in credited(song, about).into_iter().enumerate() {
        let face = round(covers, picture.as_deref(), 22.0, "artist");
        list = list.child(opens(ui, id_at("sd-artist", i), face, name, "Artist"));
    }
    if let Some(album) = &song.album {
        let face = round(covers, Some(&song.thumbnail), 8.0, "album");
        list = list.child(opens(ui, id("sd-album-row"), face, album.name.clone(), "Album"));
    }
    let length = about.length_secs.map(|s| format!("{}:{:02}", s / 60, s % 60));
    let facts = [("Released", &about.released), ("Genre", &about.genre), ("Written by", &about.written_by), ("Produced by", &about.produced_by), ("Label", &about.label), ("Length", &length)];
    for (name, value) in facts {
        if let Some(value) = value {
            list = list.child(fact(name.into(), value.clone()));
        } else if !about.facts_done() && matches!(name, "Released" | "Genre") {
            list = list.child(col().w_full().no_shrink().child(row().w_full().h(52.0).justify_between().child(text(name, bold(16.0, TEXT))).child(waiting(90.0))).child(line()));
        }
    }
    body.push(list);

    body.push(row().w_full().justify_between().no_shrink().margin(16.0, 0.0, 0.0, 0.0).child(heading("The story")).child(word_button(ui, id("sd-source"), source.label(), false)));
    if !about.done_for(source) {
        body.push(col().gap(10.0).no_shrink().child(waiting(300.0)).child(waiting(240.0)).child(waiting(270.0)));
    } else if let Some(words) = about.text_for(source) {
        body.push(text(words.to_string(), font(16.0, TEXT_SECONDARY).line_height(1.45)).no_shrink());
        let credit = id("sd-about-credit");
        let lit = if about.url_for(source).is_some() { hover(ui, credit) } else { 0.0 };
        body.push(text(crate::i18n::tr(format!("From {}", source.label()).into()).into_owned(), font(14.5, TEXT_TERTIARY.lerp(TEXT, lit))).id(credit).no_shrink());
    } else {
        body.push(text(crate::i18n::tr(format!("{} doesn't have anything about this song yet.", source.label()).into()).into_owned(), font(16.0, TEXT_SECONDARY)).no_shrink());
        if let Some(other) = about.first_other_with_text(source) {
            body.push(row().no_shrink().child(action_pill(ui, id("sd-about-switch"), crate::i18n::tr(format!("Read it on {}", other.label()).into()).into_owned(), false, false)));
        }
    }

    if !about.links.is_empty() {
        body.push(heading("Also on").margin(16.0, 0.0, 0.0, 0.0));
        let mut stores = row().w_full().wrap().gap(10.0).no_shrink();
        for (i, link) in about.links.iter().enumerate() {
            stores = stores.child(action_pill(ui, id_at("sd-store", i), link.kind.label(), false, false));
        }
        body.push(stores);
    }
}

// someone or something with a page of its own
fn opens<'a>(ui: &mut Ui, me: Id, face: El<'a>, name: String, what: &'static str) -> El<'a> {
    let lit = hover(ui, me);
    let words = col().grow(1.0).min_w(0.0).child(text_raw(name, bold(16.0, TEXT).lines(1))).child(text(what, font(14.0, TEXT_SECONDARY)));
    col().id(me).w_full().no_shrink().child(row().w_full().h(68.0).gap(14.0).child(face).child(words).child(icon("chevron", 16.0, TEXT_SECONDARY.lerp(TEXT, lit)))).child(line())
}

fn sources<'a>(ui: &mut Ui, about: &SongAbout, selected: AboutSource) -> Vec<El<'a>> {
    let mut body = vec![head(ui, "Read it from")];
    for (i, src) in AboutSource::ALL.into_iter().enumerate() {
        let first = about.text_for(src).and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()));
        let note = match first {
            Some(words) if words.chars().count() > 70 => words.chars().take(68).chain(['…']).collect::<String>().into(),
            Some(words) => words.to_string().into(),
            None if !about.done_for(src) => crate::i18n::tr_str("Looking...").into(),
            None => crate::i18n::tr_str("Nothing about this song yet").into(),
        };
        let check = (src == selected).then(|| icon("check", 20.0, ACCENT));
        body.push(list_row(ui, id_at("sd-src-opt", i), None, src.label(), Some(note), check));
    }
    body
}

// where the sound comes from and everything done to it, a steered phone's own words when it plays there
fn sound_cards<'a>(shell: &Shell, song: &SongItem) -> Vec<El<'a>> {
    let playing = shell.current.as_ref().is_some_and(|c| c.id == song.id);
    let (from, cards) = if shell.steered().is_some() {
        let Some((phone, stream)) = steered_stream(shell, song) else { return silent() };
        let provider = stream.get("provider").and_then(|v| v.as_str()).unwrap_or("its own player");
        let words = |v: &serde_json::Value| v.as_str().map(str::to_string);
        let cards = stream.get("cards").and_then(|c| c.as_array()).into_iter().flatten().map(|card| {
            let lines = card.get("lines").and_then(|l| l.as_array()).into_iter().flatten().filter_map(|line| Some((words(line.get(0)?)?, words(line.get(1)?)?))).collect();
            (card.get("title").and_then(words).unwrap_or_default(), lines)
        });
        (format!("{provider}, {phone}"), cards.collect::<Vec<(String, Vec<(String, String)>)>>())
    } else {
        let Some(meta) = shell.stream_meta.as_ref().filter(|_| playing) else { return silent() };
        let from = meta.device.as_ref().map_or_else(|| meta.provider.clone(), |device| format!("{}, {device}", meta.provider));
        let cards = build_stat_cards(song, Some(meta), shell.player.stats().as_ref(), shell.settings.normalize_volume);
        (from, cards.into_iter().map(|(title, lines)| (title, lines.into_iter().map(|(l, v)| (l.to_string(), v)).collect())).collect())
    };
    let mut body = vec![fact("Comes from".into(), from)];
    for (name, lines) in cards {
        let mut card = col().w_full().no_shrink().margin(16.0, 0.0, 0.0, 0.0).child(heading(crate::i18n::tr(name.trim_start_matches('.').to_string().into()).into_owned()));
        for (label, value) in lines {
            card = card.child(fact(label, crate::i18n::tr(value.into()).into_owned()));
        }
        body.push(card);
    }
    body
}

fn silent<'a>() -> Vec<El<'a>> {
    vec![text("Play this song to see how it sounds.", font(16.0, TEXT_SECONDARY)).margin(8.0, 0.0, 20.0, 0.0)]
}

fn steered_stream(shell: &Shell, song: &SongItem) -> Option<(String, serde_json::Value)> {
    let remote = shell.steered()?;
    let stream = remote.stream.as_ref().filter(|s| s.get("songId").and_then(|v| v.as_str()) == Some(song.id.as_str()))?;
    Some((remote.name.clone(), stream.clone()))
}

// the stream info for the song playing here as plain cards, so a steering phone shows the same thing this computer's sheet does
pub(super) fn stream_wire(shell: &Shell) -> Option<serde_json::Value> {
    let song = shell.current.as_ref()?;
    let meta = shell.stream_meta.as_ref()?;
    let stats = shell.player.stats();
    let cards: Vec<serde_json::Value> = build_stat_cards(song, Some(meta), stats.as_ref(), shell.settings.normalize_volume)
        .into_iter()
        .map(|(title, lines)| json!({ "title": title, "lines": lines.into_iter().map(|(label, value)| json!([label, value])).collect::<Vec<_>>() }))
        .collect();
    Some(json!({ "songId": song.id, "provider": meta.provider, "from": meta.device, "cards": cards }))
}

fn build_stat_cards(song: &SongItem, meta: Option<&StreamMeta>, stats: Option<&AudioStats>, normalize: bool) -> Vec<(String, Vec<(&'static str, String)>)> {
    let mut out = Vec::new();
    let codec = meta
        .map(|m| m.codec.clone())
        .filter(|c| !c.is_empty())
        .or_else(|| stats.and_then(|s| s.decoded.codec.clone()))
        .unwrap_or_else(|| "Format".into());
    let fmt_title = format_title(&codec);

    let mut fmt_lines = Vec::new();
    if let Some(bits) = stats.and_then(|s| s.decoded.bit_depth) {
        fmt_lines.push(("Bit depth", format!("{bits}-bit")));
    }
    if let Some(sr) = stats.and_then(|s| s.decoded.sample_rate).or_else(|| meta.and_then(|m| m.sample_rate).and_then(|r| u32::try_from(r).ok())) {
        fmt_lines.push(("Sample rate", khz(sr)));
    }
    if let Some(br) = meta.and_then(|m| m.bitrate).filter(|&b| b > 0) {
        fmt_lines.push(("Bitrate", format!("{} kbps", (br + 500) / 1000)));
    }
    if let Some(ch) = stats.and_then(|s| s.decoded.channels) {
        fmt_lines.push(("Channels", channel_name(ch)));
    }
    if let Some(c) = meta.and_then(|m| m.mime.as_deref()).and_then(container_name) {
        fmt_lines.push(("Container", c.to_string()));
    }
    fmt_lines.push(("Media ID", meta.map(|m| m.media_id.clone()).unwrap_or_else(|| song.id.clone())));
    if let Some(st) = stats {
        fmt_lines.push(("Volume", format!("{}%", (st.volume * 100.0).round() as i32)));
    }
    if let Some(db) = meta.and_then(|m| m.loudness_db) {
        fmt_lines.push(("Loudness", format!("{db:+.1} dB")));
    }
    if let Some(bytes) = meta.and_then(|m| m.file_size).filter(|&b| b > 0) {
        fmt_lines.push(("File size", format_bytes(bytes)));
    }
    out.push((fmt_title, fmt_lines));

    if let Some(st) = stats {
        let mut dec = vec![("Decoder", "Symphonia".to_string()), ("Runs on", "CPU (pure Rust)".to_string())];
        if let Some(c) = &st.decoded.codec {
            dec.push(("Codec", c.clone()));
        }
        dec.push(("Output", "32-bit float PCM".into()));
        if let Some(r) = st.decoded.sample_rate {
            dec.push(("Decoded rate", khz(r)));
        }
        if let Some(ch) = st.decoded.channels {
            dec.push(("Channels", channel_name(ch)));
        }
        out.push(("Decoder".into(), dec));

        let mut rs = Vec::new();
        if let (Some(from), Some(to)) = (st.decoded.resampled_from, st.decoded.resampled_to) {
            rs.push(("Type", "Rubato FFT".into()));
            rs.push(("Rate", format!("{} -> {}", khz(from), khz(to))));
            rs.push(("Cutoff", format!("~{}", khz(from.min(to) / 2))));
        } else {
            let rate = st.decoded.sample_rate.unwrap_or(st.output_rate);
            rs.push(("Type", "None".into()));
            rs.push(("Rate", format!("{} (in & out)", khz(rate))));
            rs.push(("Quality", "Untouched".into()));
        }
        out.push(("Resampler".into(), rs));

        let mut chain = Vec::new();
        if let Some(bands) = st.eq_bands {
            chain.push(crate::i18n::tr((format!("Equalizer ({bands} bands)")).into()).into_owned());
        }
        if st.crossfade_secs > 0.05 {
            chain.push(crate::i18n::tr((format!("Crossfade ({:.0}s)", st.crossfade_secs)).into()).into_owned());
        }
        let dsp = vec![
            ("PCM format", "32-bit float".into()),
            ("Sample rate", khz(st.output_rate)),
            ("Effects", if chain.is_empty() { "None".into() } else { chain.join(", ") }),
            ("Normalization", if normalize { "On".into() } else { "Off".into() }),
        ];
        out.push(("DSP".into(), dsp));

        let mut out_lines = Vec::new();
        if let Some(dev) = &st.output_device {
            out_lines.push(("Device", dev.clone()));
        }
        out_lines.push(("Stream", crate::i18n::tr((format!("32-bit float · {} · {}", khz(st.output_rate), channel_name(st.output_channels))).into()).into_owned()));
        out_lines.push(("Buffer", "~500 ms".into()));
        out.push(("Output".into(), out_lines));
    }
    out
}

fn format_title(codec: &str) -> String {
    let upper = codec.to_uppercase();
    match upper.as_str() {
        "FLAC" => ".Flac".into(),
        "OPUS" => ".Opus".into(),
        "VORBIS" => ".Vorbis".into(),
        "ALAC" => ".Alac".into(),
        other if other == "FORMAT" => "Format".into(),
        other => format!(".{other}"),
    }
}

fn khz(rate: u32) -> String {
    if rate % 1000 == 0 {
        format!("{} kHz", rate / 1000)
    } else if rate % 100 == 0 {
        format!("{:.1} kHz", rate as f64 / 1000.0)
    } else {
        format!("{:.2} kHz", rate as f64 / 1000.0)
    }
}

fn channel_name(ch: usize) -> String {
    match ch {
        1 => "Mono".into(),
        2 => "Stereo".into(),
        6 => "5.1 Surround".into(),
        8 => "7.1 Surround".into(),
        n => format!("{n} channels"),
    }
}

fn container_name(mime: &str) -> Option<&'static str> {
    let base = mime.split(';').next().unwrap_or(mime).trim().to_lowercase();
    match base.as_str() {
        "audio/mp4" | "video/mp4" => Some("MP4"),
        "audio/webm" | "video/webm" => Some("WebM"),
        "audio/flac" => Some("FLAC"),
        "audio/ogg" => Some("Ogg"),
        "audio/mpeg" => Some("MP3"),
        "audio/wav" | "audio/x-wav" => Some("WAV"),
        _ => None,
    }
}
