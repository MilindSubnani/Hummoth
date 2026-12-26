// search page with live suggestions, instant library hits, spell corrections, filter chips and pagination

use super::artwork::{self, CoverChoice};
use super::library::parse_cover_choice;
use super::shelves::{Frame, SONG_ROW};
use super::Covers;
use crate::backend::SearchOutcome;
use crate::gfx::{Color, Fill, Rect};
use crate::theme::{bold, font, title, ACCENT, ACCENT_INK, LIFT, LINE, SURFACE_HOVER, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, paint, row, sub, text, text_raw, Curve, El, Painter, Ui};
use crate::widgets::{bounce, filter_capsule, go, heading, hover, icon_button, page_top, text_field, word_button, TextFieldOpts};
use mochy_core::library::{LibrarySnapshot, PlaylistSummary};
use mochy_core::local::LocalTrack;
use mochy_core::youtube::models::{MoodSection, PlaylistItem, SearchSuggestions, SongItem, YTItem};
use mochy_core::youtube::search::{fold_phrase, parse_youtube_url, search_words};
use std::collections::{HashMap, HashSet};

pub const FIELD: &str = "search-field";

// a mood's row, the ball in it, and what sits between the groups of them
const MOOD_ROW: f32 = 74.0;
const MOOD_HEAD: f32 = 40.0;
const MOOD_GAP: f32 = 24.0;
const BALL: f32 = 40.0;

fn mood_columns(usable: f32) -> usize {
    if usable >= 560.0 { 4 } else { 2 }
}

// short settle delays so autocomplete feels instant while full search avoids wasted requests
const SETTLE: f32 = 0.28;
const SUGGEST_SETTLE: f32 = 0.14;
const SECTION_PREVIEW_LIMIT: usize = 5;

pub const FILTERS: [(&str, Option<&str>); 6] = [
    ("All", None),
    ("Songs", Some("songs")),
    ("Videos", Some("videos")),
    ("Albums", Some("albums")),
    ("Artists", Some("artists")),
    ("Playlists", Some("playlists")),
];
const FILTER_LABELS: [&str; 6] = ["All", "Songs", "Videos", "Albums", "Artists", "Playlists"];

// a category opened from the genre cards, shown as a page of its playlists
pub struct Category {
    pub title: String,
    pub browse_id: String,
    pub items: Option<Result<Vec<YTItem>, String>>,
}

#[derive(Clone, PartialEq, Eq)]
struct LibraryCacheKey {
    query: String,
    filter: usize,
    hide_explicit: bool,
    counts: (usize, usize, usize, usize, usize),
}

#[derive(Default)]
pub struct SearchPage {
    pub query: String,
    // which query and filter the current results belong to
    pub shown: Option<(String, usize)>,
    pub results: Option<Result<SearchOutcome, String>>,
    pub loading: bool,
    pub loading_more: bool,
    pub filter: usize,
    pub moods: Option<Result<Vec<MoodSection>, String>>,
    pub moods_asked: bool,
    mood_covers: HashMap<(String, Option<String>), Vec<String>>,
    mood_covers_requested: HashSet<(String, Option<String>)>,
    pub category: Option<Category>,
    pub suggestions: Option<(String, SearchSuggestions)>,
    typed_at: f32,
    last_asked: Option<(String, usize)>,
    suggest_asked: String,
    library_hits: Vec<YTItem>,
    library_key: Option<LibraryCacheKey>,
    // timestamps driving soft fade-ins when switching between browse/search and when fresh content lands
    was_searching: bool,
    mode_at: f32,
    results_at: f32,
    results_fresh: bool,
    suggestions_at: f32,
    suggestions_fresh: bool,
    moods_at: f32,
    moods_fresh: bool,
    category_at: f32,
    category_fresh: bool,
}

pub enum SearchAction {
    Search { query: String, filter: Option<&'static str>, submit: bool },
    LoadMore { query: String, filter: &'static str, token: String },
    Suggest(String),
    Moods,
    // names the song playing nearby
    Hear,
    PrefetchMoodCovers { browse_id: String, params: Option<String> },
    OpenCategory { browse_id: String, params: Option<String>, title: String },
    CloseCategory,
    Forget(usize),
}

impl SearchPage {
    pub fn accept(&mut self, query: String, filter: Option<String>, result: Result<SearchOutcome, String>) {
        let index = FILTERS.iter().position(|(_, f)| f.map(str::to_string) == filter).unwrap_or(0);
        if self.query.trim() == query && self.filter == index {
            self.loading = false;
            self.loading_more = false;
            self.shown = Some((query, index));
            self.results = Some(result);
            self.results_fresh = true;
        }
    }

    pub fn accept_more(&mut self, query: String, filter: String, result: Result<(Vec<YTItem>, Option<String>), String>) {
        let index = FILTERS.iter().position(|(_, f)| *f == Some(filter.as_str())).unwrap_or(0);
        if self.query.trim() != query || self.filter != index {
            return;
        }
        self.loading_more = false;
        if let (Ok((more, next)), Some(Ok(found))) = (result, self.results.as_mut()) {
            let mut seen: HashSet<String> = found.items.iter().map(YTItem::id).collect();
            for item in more {
                if seen.insert(item.id()) {
                    found.items.push(item);
                }
            }
            found.continuation = next;
        }
    }

    pub fn accept_suggestions(&mut self, query: String, suggestions: SearchSuggestions) {
        let current = self.query.trim();
        if current.is_empty() {
            return;
        }
        let fresh = current.eq_ignore_ascii_case(&query)
            || current.to_lowercase().starts_with(&query.to_lowercase())
            || query.to_lowercase().starts_with(&current.to_lowercase());
        if fresh {
            self.suggestions = Some((query, suggestions));
            self.suggestions_fresh = true;
        }
    }

    pub fn accept_category(&mut self, browse_id: String, result: Result<Vec<YTItem>, String>) {
        if let Some(c) = self.category.as_mut().filter(|c| c.browse_id == browse_id) {
            c.items = Some(result);
            self.category_fresh = true;
        }
    }

    pub fn accept_mood_covers(&mut self, browse_id: String, params: Option<String>, covers: Vec<String>) {
        self.mood_covers.insert((browse_id, params), covers);
    }

    fn prefetch_visible_moods(&mut self, ui: &Ui, frame: &Frame, has_history: bool, actions: &mut Vec<SearchAction>) {
        let Some(Ok(sections)) = &self.moods else { return; };
        let usable = (frame.width - frame.content_x - frame.gutter).max(240.0);
        let cols = mood_columns(usable);
        let scroll_y = ui.scroll_offset(id("search"));
        let view_h = ui.rect(id("search")).map_or(720.0, |r| r.h);
        let vis_top = scroll_y - 120.0;
        let vis_bot = scroll_y + view_h + 260.0;
        let mut y = frame.top + 140.0 + if has_history { 90.0 } else { 0.0 };
        for (sec_idx, section) in sections.iter().take(3).enumerate() {
            if sec_idx > 0 {
                y += MOOD_GAP;
            }
            y += MOOD_HEAD;
            for chunk in section.items.chunks(cols) {
                let row_top = y;
                let row_bot = y + MOOD_ROW;
                if row_bot >= vis_top && row_top <= vis_bot {
                    for item in chunk {
                        if item.browse_id.is_empty() {
                            continue;
                        }
                        let key = (item.browse_id.clone(), item.params.clone());
                        if !self.mood_covers.contains_key(&key) && self.mood_covers_requested.insert(key.clone()) {
                            actions.push(SearchAction::PrefetchMoodCovers { browse_id: key.0, params: key.1 });
                        }
                    }
                }
                y += MOOD_ROW;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn view<'a>(
        &'a mut self,
        ui: &mut Ui,
        covers: &mut Covers<'_>,
        frame: &Frame,
        history: &'a [String],
        library: Option<&LibrarySnapshot>,
        local_tracks: &[LocalTrack],
        hide_explicit: bool,
    ) -> (El<'a>, Vec<SearchAction>) {
        let mut actions = Vec::new();
        if !self.moods_asked {
            self.moods_asked = true;
            actions.push(SearchAction::Moods);
        }
        let now = ui.time();
        if self.moods.is_some() && !self.moods_fresh {
            self.moods_fresh = true;
            self.moods_at = now;
        }
        if self.category.is_some() {
            if self.category_fresh || self.category_at <= 0.0 {
                self.category_fresh = false;
                self.category_at = now;
            }
            if ui.clicked(id("search-category-back")) {
                self.category_at = 0.0;
                actions.push(SearchAction::CloseCategory);
            }
            let this: &'a Self = self;
            return (this.category_view(ui, covers, frame), actions);
        }
        self.category_at = 0.0;

        let (field, changed, submitted) = text_field(
            ui,
            id(FIELD),
            &mut self.query,
            TextFieldOpts {
                placeholder: "Songs, artists or a YouTube link",
                max_len: 160,
                icon: Some("search"),
                clearable: true,
                ..TextFieldOpts::default()
            },
        );
        if changed {
            self.typed_at = now;
        }
        let hear = id("search-hear");
        if ui.clicked(hear) {
            actions.push(SearchAction::Hear);
        }
        let listen = icon_button(ui, hear, "mic", (22.0, 22.0), 44.0, 1.0);

        let mut forced_submit = submitted;
        self.handle_interactive_clicks(ui, history, now, &mut forced_submit, &mut actions);

        let query = self.query.trim().to_string();
        let searching = !query.is_empty();
        if searching != self.was_searching {
            self.was_searching = searching;
            self.mode_at = now;
        }
        if self.results_fresh {
            self.results_fresh = false;
            self.results_at = now;
        }
        if self.suggestions_fresh {
            self.suggestions_fresh = false;
            self.suggestions_at = now;
        }
        if query.is_empty() {
            self.shown = None;
            self.results = None;
            self.loading = false;
            self.loading_more = false;
            self.last_asked = None;
            self.suggestions = None;
            self.suggest_asked.clear();
            self.library_hits.clear();
            self.library_key = None;
        } else {
            self.refresh_library_hits(&query, library, local_tracks, hide_explicit);
            let is_url = parse_youtube_url(&query).is_some();
            if !is_url && query.chars().count() >= 2 && self.suggest_asked != query {
                if now - self.typed_at > SUGGEST_SETTLE {
                    self.suggest_asked = query.clone();
                    actions.push(SearchAction::Suggest(query.clone()));
                } else {
                    ui.keep_moving();
                }
            }
            let wanted = (query.clone(), self.filter);
            let settled = is_url || now - self.typed_at > SETTLE;
            let already_sent = self.loading && self.last_asked.as_ref() == Some(&wanted);
            if (forced_submit || settled) && self.shown.as_ref() != Some(&wanted) && !already_sent {
                self.loading = true;
                self.loading_more = false;
                self.last_asked = Some(wanted);
                actions.push(SearchAction::Search {
                    query: query.clone(),
                    filter: FILTERS[self.filter].1,
                    submit: forced_submit,
                });
            } else if !settled && self.shown.as_ref() != Some(&wanted) {
                ui.keep_moving();
            }
        }

        if query.is_empty() && self.category.is_none() {
            self.prefetch_visible_moods(ui, frame, !history.is_empty(), &mut actions);
        }

        let this: &'a Self = self;
        let usable = (frame.width - frame.content_x - frame.gutter).max(240.0);
        let wide = frame.width >= 600.0;
        let head = text("Search", title(if wide { 38.0 } else { 31.0 }, TEXT));
        let bar = row().w_full().gap(8.0).child(div().grow(1.0).min_w(0.0).child(field)).child(listen);
        let mut body = col().w_full().gap(18.0).child(head).child(bar);
        let mode_fade = fade_progress(ui, this.mode_at, 0.22);
        if query.is_empty() {
            let cats_fade = fade_progress(ui, this.moods_at, 0.26) * mode_fade;
            if !history.is_empty() {
                body = body.child(history_chips(ui, history).opacity(mode_fade));
            }
            body = body.child(this.categories(ui, covers, usable, &mut actions).opacity(cats_fade).offset(0.0, 6.0 * (1.0 - cats_fade)));
        } else {
            let sug_fade = fade_progress(ui, this.suggestions_at.max(this.mode_at), 0.22) * mode_fade;
            if let Some(chips) = suggestion_chips(ui, &this.suggestions) {
                body = body.child(chips.opacity(sug_fade));
            }
            body = body
                .child(filter_capsule(ui, "search-chip", &FILTER_LABELS, this.filter).opacity(mode_fade))
                .child(this.results_view(ui, covers, usable, &query, mode_fade));
        }
        let page = col().scroll_y(id("search")).no_scrollbar().w_full().h_full().pad(frame.top, frame.gutter, frame.bottom, frame.content_x).child(body);
        (page, actions)
    }

    // processes clicks on history, suggestions, spell corrections, chips, see all and load more before layout borrows self
    fn handle_interactive_clicks(&mut self, ui: &mut Ui, history: &[String], now: f32, forced_submit: &mut bool, actions: &mut Vec<SearchAction>) {
        for (i, item) in history.iter().enumerate() {
            if ui.clicked(id_at("search-history", i)) {
                self.query = item.clone();
                self.typed_at = now - SETTLE;
                self.suggest_asked = item.trim().to_string();
                *forced_submit = true;
                ui.blur();
            }
            if ui.clicked(id_at("search-forget", i)) {
                actions.push(SearchAction::Forget(i));
            }
        }

        if let Some((_, sug)) = &self.suggestions {
            let picked = sug.queries.iter().take(6).enumerate().find_map(|(i, q)| ui.clicked(id_at("search-suggest", i)).then(|| q.clone()));
            if let Some(q) = picked {
                self.query = q.clone();
                self.typed_at = now - SETTLE;
                self.suggest_asked = q.trim().to_string();
                *forced_submit = true;
                ui.blur();
            }
        }

        if ui.clicked(id("search-correction")) {
            let corrected = self.results.as_ref().and_then(|r| r.as_ref().ok()).and_then(|found| {
                found.corrected_query.clone().or_else(|| found.did_you_mean.clone())
            });
            if let Some(next_q) = corrected {
                self.query = next_q.clone();
                self.typed_at = now - SETTLE;
                self.suggest_asked = next_q.trim().to_string();
                *forced_submit = true;
                ui.blur();
            }
        }

        for i in 0..FILTERS.len() {
            let via_chip = ui.clicked(id_at("search-chip", i));
            let via_see_all = i > 0 && ui.clicked(id_at("search-see-all", i));
            if (via_chip || via_see_all) && self.filter != i {
                self.filter = i;
                self.loading_more = false;
                self.typed_at = now - SETTLE;
            }
        }

        if self.filter > 0 && !self.loading_more && ui.clicked(id("search-load-more")) {
            if let (Some(Ok(found)), Some(filter_key)) = (&self.results, FILTERS[self.filter].1) {
                if let Some(token) = found.continuation.clone() {
                    let q = self.query.trim().to_string();
                    if !q.is_empty() {
                        self.loading_more = true;
                        actions.push(SearchAction::LoadMore { query: q, filter: filter_key, token });
                    }
                }
            }
        }
    }

    fn refresh_library_hits(&mut self, query: &str, library: Option<&LibrarySnapshot>, local_tracks: &[LocalTrack], hide_explicit: bool) {
        let counts = match library {
            Some(snap) => (snap.liked_ids.len(), snap.recent_songs.len(), snap.playlists.len(), snap.device_playlists.len(), local_tracks.len()),
            None if !local_tracks.is_empty() => (0, 0, 0, 0, local_tracks.len()),
            None => {
                self.library_hits.clear();
                self.library_key = None;
                return;
            }
        };
        let key = LibraryCacheKey {
            query: query.to_string(),
            filter: self.filter,
            hide_explicit,
            counts,
        };
        if self.library_key.as_ref() == Some(&key) {
            return;
        }
        self.library_hits = match_library(library, local_tracks, query, self.filter, hide_explicit);
        self.library_key = Some(key);
    }

    fn results_view<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, width: f32, query: &str, mode_fade: f32) -> El<'a> {
        let mut list = col().w(width);
        let loading_dim = ui.flag(id("search-loading-dim"), self.loading, 0.22);
        let arrive = fade_progress(ui, self.results_at, 0.24);
        let top_id = self
            .results
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|f| f.top.as_ref())
            .map(YTItem::id);

        match &self.results {
            None => {
                if !self.library_hits.is_empty() {
                    list = list.child(self.library_block(ui, covers, None));
                }
                if let Some((_, sug)) = &self.suggestions {
                    if !sug.items.is_empty() {
                        list = list.child(heading("Instant matches").margin(18.0, 0.0, 4.0, 0.0));
                        for (i, item) in sug.items.iter().take(5).enumerate() {
                            list = list.child(result_row(ui, covers, item, id_at("search-instant", i), id_at("search-instant-more", i)));
                        }
                    }
                }
                let pulse = 0.55 + 0.35 * (ui.time() * 3.2).sin().abs();
                ui.keep_moving();
                return list
                    .child(text("Searching...", font(15.5, TEXT_SECONDARY)).opacity(pulse).margin(8.0, 0.0, 0.0, 2.0))
                    .opacity(mode_fade)
                    .offset(0.0, 6.0 * (1.0 - mode_fade));
            }
            Some(Err(message)) => {
                if !self.library_hits.is_empty() {
                    list = list.child(self.library_block(ui, covers, None));
                }
                let alpha = mode_fade * arrive;
                return list
                    .child(text(crate::i18n::tr(message.clone().into()), font(15.5, TEXT_SECONDARY)).margin(8.0, 0.0, 0.0, 2.0))
                    .opacity(alpha)
                    .offset(0.0, 6.0 * (1.0 - alpha));
            }
            Some(Ok(found)) => {
                if let Some(banner) = correction_banner(ui, query, found) {
                    list = list.child(banner.margin(0.0, 0.0, 8.0, 2.0));
                }
                let mut index = 0usize;
                let mut skip_section = None;
                let songs_idx = (self.filter == 0 && width >= 760.0)
                    .then(|| found.sections.iter().position(|s| s.title == "Songs" && !s.items.is_empty()))
                    .flatten();
                if let (Some(top), Some(si)) = (&found.top, songs_idx) {
                    skip_section = Some(si);
                    let songs_sec = &found.sections[si];
                    let left = col()
                        .grow(38.0)
                        .w(0.0)
                        .min_w(250.0)
                        .child(row().h(44.0).child(heading("Top result")))
                        .child(top_card(ui, covers, top));
                    let mut right = col()
                        .grow(62.0)
                        .w(0.0)
                        .min_w(0.0)
                        .child(section_header(ui, &songs_sec.title, songs_sec.items.len() > 4));
                    for item in songs_sec.items.iter().take(4) {
                        right = right.child(result_row(ui, covers, item, id_at("search-row", index), id_at("search-more", index)));
                        index += 1;
                    }
                    list = list.child(row().w_full().gap(28.0).align_start().margin(0.0, 0.0, 10.0, 0.0).child(left).child(right));
                } else if let Some(top) = &found.top {
                    list = list.child(top_card(ui, covers, top).margin(0.0, 0.0, 10.0, 0.0));
                }
                if !self.library_hits.is_empty() {
                    let lib_block = self.library_block(ui, covers, top_id.as_deref());
                    list = list.child(lib_block);
                }
                for (si, section) in found.sections.iter().enumerate() {
                    if skip_section == Some(si) || section.items.is_empty() {
                        continue;
                    }
                    list = list.child(section_header(ui, &section.title, section.items.len() > SECTION_PREVIEW_LIMIT));
                    for item in section.items.iter().take(SECTION_PREVIEW_LIMIT) {
                        list = list.child(result_row(ui, covers, item, id_at("search-row", index), id_at("search-more", index)));
                        index += 1;
                    }
                }
                for item in &found.items {
                    list = list.child(result_row(ui, covers, item, id_at("search-row", index), id_at("search-more", index)));
                    index += 1;
                }
                if self.filter > 0 && found.continuation.is_some() {
                    list = list.child(load_more_button(ui, self.loading_more).margin(12.0, 0.0, 0.0, 0.0));
                }
                if index == 0 && found.top.is_none() && self.library_hits.is_empty() {
                    list = list.child(text("Nothing came up. Try other words.", font(15.5, TEXT_SECONDARY)));
                }
            }
        }
        let appear = mode_fade * arrive;
        list.opacity(appear * (1.0 - 0.42 * loading_dim)).offset(0.0, 6.0 * (1.0 - appear))
    }

    fn library_block<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, skip_id: Option<&str>) -> El<'a> {
        let mut items = self
            .library_hits
            .iter()
            .filter(|item| skip_id != Some(item.id().as_str()))
            .peekable();
        if items.peek().is_none() {
            return col();
        }
        let mut block = col().w_full().child(heading("From your library").margin(16.0, 0.0, 4.0, 0.0));
        for (i, item) in items.enumerate() {
            block = block.child(result_row(ui, covers, item, id_at("search-lib", i), id_at("search-lib-more", i)));
        }
        block.margin(0.0, 0.0, 8.0, 0.0)
    }

    // moods and genres, each a ball of its own colour with the first of its covers in it once that's here
    fn categories<'a>(&self, ui: &mut Ui, covers: &mut Covers<'_>, usable: f32, actions: &mut Vec<SearchAction>) -> El<'a> {
        let Some(Ok(sections)) = &self.moods else {
            let line = if matches!(self.moods, Some(Err(_))) { "Couldn't load the categories." } else { "" };
            return col().child(text(line, font(15.5, TEXT_SECONDARY)));
        };
        let cols = mood_columns(usable);
        let mut grid = col().w_full().gap(MOOD_GAP);
        let mut n = 0usize;
        for section in sections.iter().take(3) {
            let mut rows = col().w_full().child(row().h(MOOD_HEAD).child(heading(crate::i18n::tr(section.title.clone().into()).into_owned())));
            for chunk in section.items.chunks(cols) {
                let mut r = row().w_full().gap(24.0);
                for item in chunk {
                    let me = id_at("search-mood", n);
                    n += 1;
                    let raw = item.stripe_color.map(|c| Color::hex((c & 0xff_ffff) as u32)).unwrap_or(SURFACE_HOVER);
                    if ui.clicked(me) {
                        actions.push(SearchAction::OpenCategory { browse_id: item.browse_id.clone(), params: item.params.clone(), title: item.title.clone() });
                    }
                    let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.97));
                    let url = self.mood_covers.get(&(item.browse_id.clone(), item.params.clone())).and_then(|v| v.first());
                    let picture = url.and_then(|u| covers.get(u, BALL, BALL));
                    let shown = ui.flag(sub(me, 12), picture.is_some(), 0.3);
                    let ball = paint(move |p: &mut Painter<'_>, r: Rect| {
                        let half = r.w * 0.5;
                        let dark = Color::rgba(raw.r * 0.45, raw.g * 0.45, raw.b * 0.45, 1.0);
                        p.scene.fill(r, half, Fill::Radial { center: (r.x + half * 0.7, r.y + half * 0.6), radius: (half * 1.5, half * 1.5), inner: raw, outer: dark, eased: true });
                        if let Some(tex) = picture {
                            let inner = Rect::new(r.x + 3.0, r.y + 3.0, r.w - 6.0, r.h - 6.0);
                            p.scene.image(tex, inner, half - 3.0, shown);
                        }
                    });
                    let name = text(crate::i18n::tr(item.title.clone().into()), bold(16.5, TEXT).lines(2)).grow(1.0).min_w(0.0);
                    r = r.child(
                        row().id(me).grow(1.0).w(0.0).min_w(0.0).h(MOOD_ROW).gap(14.0).scale(press)
                            .child(div().absolute(Some(3.0), Some(-8.0), Some(3.0), Some(-8.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.05 * lit)))
                            .child(ball.size(BALL, BALL).no_shrink())
                            .child(name)
                            .child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE)),
                    );
                }
                r = r.children((chunk.len()..cols).map(|_| div().grow(1.0).w(0.0)));
                rows = rows.child(r);
            }
            grid = grid.child(rows);
        }
        grid
    }

    // a category page of playlists under a soft wash of its colour
    fn category_view<'a>(&'a self, ui: &mut Ui, covers: &mut Covers<'_>, frame: &Frame) -> El<'a> {
        let Some(cat) = &self.category else { return col() };
        let top = page_top(ui, id("search-category-back"), Vec::new());
        let name = text(crate::i18n::tr(cat.title.clone().into()), title(if frame.width >= 600.0 { 38.0 } else { 31.0 }, TEXT).lines(2));
        let mut body = col().w_full().child(top).child(name.margin(0.0, 0.0, 20.0, 0.0));
        match &cat.items {
            None => body = body.child(text("Opening...", font(15.5, TEXT_SECONDARY))),
            Some(Err(message)) => body = body.child(text(crate::i18n::tr(message.clone().into()), font(15.5, TEXT_SECONDARY))),
            Some(Ok(items)) => {
                let usable = (frame.width - frame.content_x - frame.gutter).max(200.0);
                let per_row = ((usable + 16.0) / (148.0 + 16.0)).floor().max(2.0) as usize;
                let card_w = (usable - 16.0 * (per_row as f32 - 1.0)) / per_row as f32;
                let mut grid = col().w_full().gap(14.0);
                for (r, chunk) in items.chunks(per_row).enumerate() {
                    let mut line = row().w_full().gap(16.0).align_start();
                    for (k, item) in chunk.iter().enumerate() {
                        line = line.child(grid_card(ui, covers, item, r * per_row + k, card_w));
                    }
                    grid = grid.child(line);
                }
                body = body.child(grid);
            }
        }
        let cat_fade = fade_progress(ui, self.category_at, 0.24);
        col()
            .scroll_y(id("search-category"))
            .no_scrollbar()
            .w_full()
            .h_full()
            .child(col().w_full().pad(frame.top, frame.gutter, frame.bottom, frame.content_x).child(body).opacity(cat_fade).offset(0.0, 6.0 * (1.0 - cat_fade)))
    }
}

// smooth 0..1 fade-in progress driven from a start timestamp, keeping frames ticking until settled
fn fade_progress(ui: &mut Ui, since: f32, dur: f32) -> f32 {
    if since <= 0.0 || dur <= 0.0 {
        return 1.0;
    }
    let u = ((ui.time() - since) / dur).clamp(0.0, 1.0);
    if u < 1.0 {
        ui.keep_moving();
    }
    Curve::FastOutSlowIn.at(u)
}

fn section_filter_index(title: &str) -> Option<usize> {
    match title {
        "Songs" => Some(1),
        "Videos" => Some(2),
        "Albums" => Some(3),
        "Artists" => Some(4),
        "Playlists" => Some(5),
        _ => None,
    }
}

fn section_header<'a>(ui: &mut Ui, title: &str, has_more: bool) -> El<'a> {
    let chip = section_filter_index(title);
    let mut header = row().w_full().h(44.0).no_shrink().margin(10.0, 0.0, 0.0, 0.0).child(heading(crate::i18n::tr(title.to_string().into()).into_owned()).grow(1.0).min_w(0.0));
    if let Some(at) = chip {
        header = header.child(word_button(ui, id_at("search-see-all", at), if has_more { "See all" } else { "More" }, false));
    }
    header
}

fn correction_banner<'a>(ui: &mut Ui, query: &str, found: &SearchOutcome) -> Option<El<'a>> {
    let (prefix, target) = if let Some(c) = found.corrected_query.as_deref().filter(|c| !c.eq_ignore_ascii_case(query)) {
        ("Showing results for", c)
    } else if let Some(d) = found.did_you_mean.as_deref().filter(|d| !d.eq_ignore_ascii_case(query)) {
        ("Did you mean", d)
    } else {
        return None;
    };
    Some(row().gap(8.0).child(text(prefix, font(15.5, TEXT_SECONDARY))).child(word_button(ui, id("search-correction"), target.to_string(), true)))
}

fn load_more_button<'a>(ui: &mut Ui, loading: bool) -> El<'a> {
    row().w_full().child(go(ui, id("search-load-more"), if loading { "Loading more..." } else { "Load more" }, false).opacity(if loading { 0.6 } else { 1.0 }))
}

fn suggestion_chips<'a>(ui: &mut Ui, suggestions: &'a Option<(String, SearchSuggestions)>) -> Option<El<'a>> {
    let (_, sug) = suggestions.as_ref()?;
    if sug.queries.is_empty() {
        return None;
    }
    let mut words = row().w_full().wrap().gap(20.0);
    for (i, q) in sug.queries.iter().take(6).enumerate() {
        words = words.child(word_button(ui, id_at("search-suggest", i), q.clone(), false));
    }
    Some(words)
}

fn history_chips<'a>(ui: &mut Ui, history: &'a [String]) -> El<'a> {
    let mut wrap = row().w_full().wrap().gap(18.0);
    for (i, item) in history.iter().enumerate().take(12) {
        let word = word_button(ui, id_at("search-history", i), item.clone(), false);
        let forget = icon_button(ui, id_at("search-forget", i), "close", (11.0, 11.0), 32.0, 0.6);
        wrap = wrap.child(row().no_shrink().child(word).child(forget));
    }
    col().w_full().child(heading("Recent searches")).child(wrap)
}

// the best answer, larger than the rest and with a button to play it
fn top_card<'a>(ui: &mut Ui, covers: &mut Covers<'_>, item: &'a YTItem) -> El<'a> {
    let me = id("search-top");
    let play = sub(me, 4);
    let press = bounce(ui, me, 1.0, 0.985);
    if ui.clicked(me) || ui.clicked(play) {
        covers.activate(item);
    }
    if ui.context_clicked(me) {
        covers.menu = Some(item.clone());
    }
    let art = artwork::artwork(covers, artwork::item_art(item), artwork::shape(item, crate::theme::cover_corner(8.0)), 104.0, 104.0);
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(item_kind(item), font(14.5, TEXT_SECONDARY)))
        .child(text_raw(item_title(item), title(23.0, TEXT).lines(2)).margin(3.0, 0.0, 4.0, 0.0))
        .child(row().gap(6.0).child_if(item_explicit(item), explicit_badge).child(text_raw(item_top_subtitle(item), font(14.5, TEXT_SECONDARY).lines(2)).min_w(0.0)));
    let plays = !matches!(item, YTItem::Artist(_));
    let lit = hover(ui, play);
    row().id(me).w_full().py(8.0).gap(18.0).scale(press).child(art).child(words).child_if(plays, || {
        row().id(play).size(52.0, 52.0).radius(26.0).center().no_shrink().bg(ACCENT).scale(1.0 + 0.05 * lit).child(icon("play", 21.0, ACCENT_INK))
    })
}

fn result_row<'a>(ui: &mut Ui, covers: &mut Covers<'_>, item: &'a YTItem, me: crate::ui::Id, more: crate::ui::Id) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.985);
    if ui.clicked(me) {
        covers.activate(item);
    }
    if ui.context_clicked(me) || ui.clicked(more) {
        covers.menu = Some(item.clone());
    }
    let art = artwork::artwork(covers, artwork::item_art(item), artwork::shape(item, crate::theme::cover_corner(8.0)), 52.0, 52.0);
    let under = row().gap(6.0).child_if(item_explicit(item), explicit_badge).child(text_raw(item_subtitle(item), font(14.5, TEXT_SECONDARY).lines(1)).grow(1.0).min_w(0.0));
    row()
        .id(me)
        .w_full()
        .h(SONG_ROW)
        .gap(15.0)
        .no_shrink()
        .scale(press)
        .child(div().absolute(Some(2.0), Some(-10.0), Some(2.0), Some(-10.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.04 * lit)))
        .child(art)
        .child(col().grow(1.0).min_w(0.0).child(text_raw(item_title(item), bold(16.0, TEXT).lines(1))).child(under))
        .child_opt(item_duration(item).map(|d| text(d, font(14.0, TEXT_SECONDARY)).no_shrink()))
        .child(icon_button(ui, more, "more", (20.0, 20.0), 40.0, 0.76).margin(0.0, -10.0, 0.0, -9.0))
}

fn explicit_badge<'a>() -> El<'a> {
    row().size(17.0, 17.0).radius(4.0).center().no_shrink().bg(LIFT).child(text("E", bold(12.0, TEXT_SECONDARY)))
}

// a cover in a category's grid with its name under it
fn grid_card<'a>(ui: &mut Ui, covers: &mut Covers<'_>, item: &'a YTItem, index: usize, w: f32) -> El<'a> {
    let me = id_at("search-grid", index);
    let press = bounce(ui, me, 1.0, 0.97);
    if ui.clicked(me) {
        covers.activate(item);
    }
    let art = artwork::artwork(covers, artwork::item_art(item), artwork::shape(item, crate::theme::cover_corner(8.0)), w, w);
    col().id(me).w(w).no_shrink().scale(press).child(art).child(super::shelves::words(item_title(item), item_subtitle(item)))
}

fn item_kind(item: &YTItem) -> &'static str {
    match item {
        YTItem::Song(s) if s.is_video() => "Video",
        YTItem::Song(_) => "Song",
        YTItem::Album(_) => "Album",
        YTItem::Artist(_) => "Artist",
        YTItem::Playlist(_) => "Playlist",
    }
}

fn item_explicit(item: &YTItem) -> bool {
    match item {
        YTItem::Song(s) => s.explicit,
        YTItem::Album(a) => a.explicit,
        _ => false,
    }
}

fn item_duration(item: &YTItem) -> Option<String> {
    match item {
        YTItem::Song(s) => s.duration.filter(|&d| d > 0).map(format_duration),
        _ => None,
    }
}

fn format_duration(secs: i64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn item_title(item: &YTItem) -> String {
    match item {
        YTItem::Song(s) => s.title.clone(),
        YTItem::Album(a) => a.title.clone(),
        YTItem::Artist(a) => a.title.clone(),
        YTItem::Playlist(p) => p.title.clone(),
    }
}

fn item_top_subtitle(item: &YTItem) -> String {
    match item {
        YTItem::Song(s) => {
            let mut parts = Vec::new();
            let names = s.artist_names();
            if !names.is_empty() {
                parts.push(names);
            }
            if let Some(album) = &s.album {
                if !album.name.is_empty() && !album.name.eq_ignore_ascii_case(&s.title) {
                    parts.push(album.name.clone());
                }
            }
            if let Some(dur) = s.duration.filter(|&d| d > 0) {
                parts.push(format_duration(dur));
            }
            parts.join(" · ")
        }
        YTItem::Artist(a) => strip_leading_kind(a.subtitle.as_deref().unwrap_or(""), "Artist"),
        other => item_subtitle(other),
    }
}

fn strip_leading_kind(sub: &str, kind: &str) -> String {
    for sep in [" · ", " • ", " - "] {
        let prefix = format!("{kind}{sep}");
        if let Some(rest) = sub.strip_prefix(&prefix) {
            return rest.to_string();
        }
    }
    if sub.eq_ignore_ascii_case(kind) {
        String::new()
    } else {
        sub.to_string()
    }
}

fn item_subtitle(item: &YTItem) -> String {
    match item {
        YTItem::Song(s) => {
            let names = s.artist_names();
            let album = s.album.as_ref().map(|a| a.name.as_str()).filter(|a| !a.is_empty() && !a.eq_ignore_ascii_case(&s.title));
            match (!names.is_empty(), album) {
                (true, Some(alb)) => format!("{names} · {alb}"),
                (true, None) => names,
                (false, Some(alb)) => alb.to_string(),
                (false, None) if s.is_video() => crate::i18n::tr_str("Video").into(),
                (false, None) => crate::i18n::tr_str("Song").into(),
            }
        }
        YTItem::Album(a) => {
            let names = a.artists.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ");
            match a.year {
                Some(y) if !names.is_empty() => format!("{names} · {y}"),
                Some(y) => y.to_string(),
                None => names,
            }
        }
        YTItem::Artist(a) => a.subtitle.clone().unwrap_or_else(|| crate::i18n::tr_str("Artist").into()),
        YTItem::Playlist(p) => match (&p.author, &p.song_count_text) {
            (Some(a), Some(c)) if !a.is_empty() && !c.is_empty() => format!("{a} · {}", crate::i18n::tr(c.as_str().into())),
            (Some(a), _) if !a.is_empty() => a.clone(),
            (_, Some(c)) if !c.is_empty() => crate::i18n::tr(c.as_str().into()).into_owned(),
            _ => crate::i18n::tr_str("Playlist").into(),
        },
    }
}

// instant accent folded search across liked songs, listening history, playlists and local audio
fn match_library(snap: Option<&LibrarySnapshot>, local_tracks: &[LocalTrack], query: &str, filter: usize, hide_explicit: bool) -> Vec<YTItem> {
    if parse_youtube_url(query).is_some() {
        return Vec::new();
    }
    let q_phrase = fold_phrase(query);
    let q_words = search_words(query);
    if q_phrase.is_empty() || q_words.is_empty() {
        return Vec::new();
    }

    let want_songs = matches!(filter, 0 | 1 | 2);
    let want_playlists = matches!(filter, 0 | 5);
    let mut scored: Vec<(i32, YTItem)> = Vec::new();

    if want_songs {
        let mut seen: HashSet<String> = HashSet::new();
        if let Some(snap) = snap {
            let liked: HashSet<&str> = snap.liked_ids.iter().map(String::as_str).collect();
            let pool = snap
                .liked_songs
                .iter()
                .chain(snap.recent_songs.iter())
                .chain(snap.forgotten_favorites.iter())
                .chain(snap.gacha_pool.iter());
            for song in pool {
                if !seen.insert(song.id.clone()) {
                    continue;
                }
                if hide_explicit && song.explicit {
                    continue;
                }
                if filter == 1 && song.is_video() {
                    continue;
                }
                if filter == 2 && !song.is_video() {
                    continue;
                }
                if let Some(score) = score_library_song(song, &q_phrase, &q_words, liked.contains(song.id.as_str())) {
                    scored.push((score, YTItem::Song(song.clone())));
                }
            }
        }
        if filter != 2 {
            for track in local_tracks {
                if !seen.insert(track.id.clone()) {
                    continue;
                }
                let song = track.song();
                if let Some(score) = score_library_song(&song, &q_phrase, &q_words, false) {
                    scored.push((score + 10, YTItem::Song(song)));
                }
            }
        }
    }

    if want_playlists {
        if let Some(snap) = snap {
            for pl in snap.playlists.iter().chain(snap.device_playlists.iter()) {
                if let Some(score) = score_library_playlist(pl, &q_phrase, &q_words) {
                    scored.push((score, playlist_summary_to_item(pl)));
                }
            }
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(4).map(|(_, item)| item).collect()
}

fn words_match(haystack: &str, words: &[String]) -> bool {
    let tokens: Vec<&str> = haystack.split_whitespace().collect();
    words.iter().all(|w| {
        tokens.iter().any(|t| t.starts_with(w.as_str())) || (words.len() == 1 && w.chars().count() >= 3 && haystack.contains(w.as_str()))
    })
}

fn score_library_song(song: &SongItem, q_phrase: &str, q_words: &[String], is_liked: bool) -> Option<i32> {
    let title_p = fold_phrase(&song.title);
    let artist_p = fold_phrase(&song.artist_names());
    let album_p = song.album.as_ref().map(|a| fold_phrase(&a.name)).unwrap_or_default();
    let haystack = format!("{title_p} {artist_p} {album_p}");
    if !words_match(&haystack, q_words) {
        return None;
    }
    let mut score = 40;
    if title_p == q_phrase {
        score += 200;
    } else if title_p.starts_with(q_phrase) {
        score += 120;
    } else if title_p.contains(q_phrase) {
        score += 80;
    }
    if artist_p == q_phrase || artist_p.starts_with(q_phrase) {
        score += 70;
    } else if !artist_p.is_empty() && artist_p.contains(q_phrase) {
        score += 35;
    }
    if is_liked {
        score += 30;
    }
    Some(score)
}

fn score_library_playlist(pl: &PlaylistSummary, q_phrase: &str, q_words: &[String]) -> Option<i32> {
    let name_p = fold_phrase(&pl.name);
    let desc_p = pl.description.as_deref().map(fold_phrase).unwrap_or_default();
    let haystack = format!("{name_p} {desc_p}");
    if !words_match(&haystack, q_words) {
        return None;
    }
    let mut score = 30;
    if name_p == q_phrase {
        score += 200;
    } else if name_p.starts_with(q_phrase) {
        score += 120;
    } else if name_p.contains(q_phrase) {
        score += 80;
    }
    if pl.is_pinned {
        score += 25;
    }
    Some(score)
}

fn playlist_summary_to_item(pl: &PlaylistSummary) -> YTItem {
    let picked_cover = pl.cover.as_deref().and_then(|c| match parse_cover_choice(Some(c)) {
        Some(CoverChoice::Picked(path)) => Some(path),
        _ => None,
    });
    let count = pl.song_ids.len();
    let count_text = crate::i18n::tr((if count == 1 { "1 song".to_string() } else { format!("{count} songs") }).into()).into_owned();
    YTItem::Playlist(PlaylistItem {
        id: pl.id.clone(),
        title: pl.name.clone(),
        author: pl.device_name.clone().or_else(|| Some(crate::i18n::tr_str("Your playlist").into())),
        song_count_text: Some(count_text),
        thumbnail: picked_cover.or_else(|| pl.covers.first().cloned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochy_core::library::MonthRecap;
    use mochy_core::youtube::models::{AlbumRef, ArtistRef};

    fn sample_song(id: &str, title: &str, artist: &str, explicit: bool) -> SongItem {
        SongItem {
            id: id.into(),
            title: title.into(),
            artists: vec![ArtistRef { name: artist.into(), id: None }],
            album: Some(AlbumRef { name: "After Hours".into(), id: "MPREb_1".into() }),
            duration: Some(200),
            thumbnail: String::new(),
            explicit,
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            source: None,
        }
    }

    fn sample_snapshot() -> LibrarySnapshot {
        LibrarySnapshot {
            liked_ids: vec!["s1".into(), "s2".into()],
            liked_songs: vec![
                sample_song("s1", "Crazy In Love", "Beyoncé", false),
                sample_song("s2", "Explicit Track", "The Weeknd", true),
            ],
            recent_songs: vec![sample_song("s3", "Blinding Lights", "The Weeknd", false)],
            playlists: vec![PlaylistSummary {
                id: "pl1".into(),
                name: "Late Night Drive".into(),
                created_at: 0,
                song_ids: vec!["s1".into(), "s3".into()],
                is_pinned: true,
                covers: vec![],
                cover: Some("gt".into()),
                description: Some("synthwave and pop".into()),
                device_name: None,
                device_id: None,
                in_my_playlists: false,
            }],
            on_repeat: None,
            forgotten_favorites: vec![],
            gacha_pool: vec![],
            recap: MonthRecap { month_label: String::new(), plays: 0, minutes: 0, top_songs: vec![], top_artists: vec![] },
            device_playlists: vec![],
            lyrics_offsets: std::collections::HashMap::new(),
        }
    }

    #[test]
    fn match_library_finds_accented_songs_playlists_and_hides_explicit() {
        let snap = sample_snapshot();
        let hits = match_library(Some(&snap), &[], "beyonce", 0, false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title(), "Crazy In Love");

        let explicit_hidden = match_library(Some(&snap), &[], "weeknd", 0, true);
        assert_eq!(explicit_hidden.len(), 1);
        assert_eq!(explicit_hidden[0].title(), "Blinding Lights");

        let pl_hits = match_library(Some(&snap), &[], "late night", 5, false);
        assert_eq!(pl_hits.len(), 1);
        assert_eq!(pl_hits[0].title(), "Late Night Drive");

        assert!(match_library(Some(&snap), &[], "beyonce", 4, false).is_empty());

        let local = vec![LocalTrack {
            offline: false,
            id: "pc01".into(),
            path: "/music/nujabes.flac".into(),
            title: "Aruarian Dance".into(),
            artist: "Nujabes".into(),
            album: "Samurai Champloo".into(),
            duration: 250,
            track: Some(1),
            mime: "audio/flac".into(),
            format: "FLAC".into(),
            bytes: 20_000_000,
            modified: 0,
            sample_rate: Some(44100),
            bit_depth: Some(16),
            has_art: false,
        }];
        let local_hits = match_library(Some(&snap), &local, "aruarian", 0, false);
        assert_eq!(local_hits.len(), 1);
        assert_eq!(local_hits[0].title(), "Aruarian Dance");
    }

    #[test]
    fn accept_more_dedups_items_and_updates_token() {
        let mut page = SearchPage::default();
        page.query = "weeknd".into();
        page.filter = 1;
        page.loading_more = true;
        page.results = Some(Ok(SearchOutcome {
            items: vec![YTItem::Song(sample_song("s1", "Blinding Lights", "The Weeknd", false))],
            continuation: Some("tok1".into()),
            ..SearchOutcome::default()
        }));
        page.accept_more(
            "weeknd".into(),
            "songs".into(),
            Ok((
                vec![
                    YTItem::Song(sample_song("s1", "Blinding Lights", "The Weeknd", false)),
                    YTItem::Song(sample_song("s2", "Starboy", "The Weeknd", false)),
                ],
                Some("tok2".into()),
            )),
        );
        assert!(!page.loading_more);
        let outcome = page.results.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(outcome.items.len(), 2);
        assert_eq!(outcome.continuation.as_deref(), Some("tok2"));
    }

    #[test]
    fn section_filter_index_maps_all_known_sections() {
        assert_eq!(section_filter_index("Songs"), Some(1));
        assert_eq!(section_filter_index("Videos"), Some(2));
        assert_eq!(section_filter_index("Albums"), Some(3));
        assert_eq!(section_filter_index("Artists"), Some(4));
        assert_eq!(section_filter_index("Playlists"), Some(5));
        assert_eq!(section_filter_index("Other"), None);
    }
}
