use super::module_theme::number;
use super::settings::action_pill;
use super::{Shell, Tab};
use crate::backend::CollectionId;
use crate::gfx::{Color, Rect, Scene, TextSystem};
use crate::pages::Opened;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, image, row, sub, text_raw, El, Id, Ui};
use mochy_core::modules::Module;
use serde_json::Value;

pub(super) fn settings<'a>(shell: &mut Shell, ui: &mut Ui, module: &Module, page: &Value) -> El<'a> {
    let mut body = col().w_full().gap(12.0);
    for (key, size) in [("title", 28.0), ("subtitle", 16.0)] {
        if let Some(label) = page[key].as_str() {
            body = body.child(text_raw(label.to_owned(), bold(size, TEXT)));
        }
    }
    let mut budget = 512;
    body.child(blocks(shell, ui, Some(module), page, id(page["id"].as_str().unwrap_or("theme-page")), &mut budget))
}

pub(super) fn home(shell: &mut Shell, ui: &mut Ui, scene: &mut Scene, text: &mut TextSystem, rect: Rect, left: f32, right: f32) -> bool {
    let Some(page) = shell.theme.manifest()["pages"].as_array().and_then(|pages| pages.iter().find(|page| {
        shell.theme.visible(page) && page["replaces"].as_array().is_some_and(|routes| routes.iter().any(|route| route == "home"))
    })).cloned() else { return false };
    let key = id(page["id"].as_str().unwrap_or("theme-home"));
    let mut budget = 512;
    let body = col().w_full().h_full().scroll_y(key)
        .pad(88.0, right, 36.0, left)
        .child(blocks(shell, ui, None, &page, key, &mut budget));
    ui.render(scene, text, body, rect);
    true
}

fn blocks<'a>(shell: &mut Shell, ui: &mut Ui, module: Option<&Module>, group: &Value, key: Id, budget: &mut usize) -> El<'a> {
    let gap = number(&group["gap"]).unwrap_or(10.0).clamp(0.0, 40.0);
    let mut body = if group["type"] == "row" { row().wrap() } else { col() }.w_full().gap(gap);
    let Some(children) = group["blocks"].as_array() else { return body };
    for (index, block) in children.iter().enumerate() {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        if !shell.theme.visible(block) && !route_image_fallback(shell, children, index) {
            continue;
        }
        if let Some(el) = element(shell, ui, module, block, sub(key, index as u64 + 1), budget) {
            body = body.child(el);
        }
    }
    body
}

fn route_image_fallback(shell: &Shell, siblings: &[Value], index: usize) -> bool {
    let block = &siblings[index];
    let Some(route) = block["route"].as_str() else { return false };
    if !block["when"].as_str().is_some_and(|condition| condition.starts_with("Accent=")) {
        return false;
    }
    let same_route = |candidate: &Value| candidate["route"] == route;
    !siblings[..index].iter().any(same_route)
        && !siblings.iter().any(|candidate| same_route(candidate) && shell.theme.visible(candidate))
}

fn element<'a>(shell: &mut Shell, ui: &mut Ui, module: Option<&Module>, block: &Value, key: Id, budget: &mut usize) -> Option<El<'a>> {
    let kind = block["type"].as_str()?;
    let resolve = |value: &Value| value.as_str().and_then(|color| shell.theme.color(color, Color::WHITE));
    let color = resolve(&block["color"]);
    let radius = number(&block["corner"]).unwrap_or(16.0).clamp(0.0, 40.0);
    let el = match kind {
        "heading" | "text" => {
            let value = block["text"].as_str()?.to_owned();
            let size = number(&block["size"]).unwrap_or(if kind == "heading" { 21.0 } else { 14.0 }).clamp(10.0, 42.0);
            let ink = color.unwrap_or(if kind == "heading" { TEXT } else { TEXT_SECONDARY });
            let style = if kind == "heading" || block["bold"] == true { bold(size, ink) } else { font(size, ink) };
            text_raw(value, style)
        }
        "space" => div().h(number(&block["size"]).unwrap_or(8.0).clamp(0.0, 70.0)),
        "card" | "box" | "row" | "column" | "stack" => {
            let fill = color.unwrap_or(Color::TRANSPARENT);
            let stroke = resolve(&block["strokeColor"]).unwrap_or(Color::TRANSPARENT);
            let pad = number(&block["padding"]).unwrap_or(0.0).clamp(0.0, 40.0);
            let width = number(&block["stroke"]).unwrap_or(0.0).clamp(0.0, 6.0);
            let body = blocks(shell, ui, module, block, key, budget);
            body.id(key).w_full().radius(radius).pad(pad, pad, pad, pad).bg(fill).stroke(width, stroke)
        }
        "setting" => {
            let module = module?;
            let (index, setting) = module.settings.iter().enumerate().find(|(_, setting)| block["key"] == setting.key)?;
            super::settings_modules::setting_row(shell, ui, module, setting, 4096, index)
        }
        "styles" => player_styles(shell, ui, module?, key),
        "image" => {
            let path = shell.theme.image_path(block["image"].as_str()?)?;
            let h = number(&block["height"]).unwrap_or(140.0).clamp(16.0, 420.0);
            let w = number(&block["width"]).unwrap_or(680.0).clamp(24.0, 900.0);
            let Some((asset, aspect)) = shell.images.get_fit(&shell.backend, path, w, h, 1.0) else {
                return Some(div().h(h));
            };
            row().w_full().justify_center().child(image(asset).h(h).w((h * aspect).min(w)).max_w(w).radius(radius))
        }
        "songs" | "albums" | "artists" | "playlists" => library_block(shell, ui, block, key, kind),
        "player" => preview(shell, ui, key),
        "actionButton" if block["route"] == "now_playing_settings" => {
            if ui.clicked(key) {
                shell.open_settings(Some("nowplaying"), None);
            }
            action_pill(ui, key, block["text"].as_str()?.to_owned(), false, false)
        }
        _ => return None,
    };
    if ui.clicked(key) {
        if let Some(target) = block["page"].as_str() {
            if let Some(module_id) = shell.theme.module_id() {
                shell.modules.theme_page = Some((module_id.to_owned(), target.to_owned()));
                shell.open_settings(Some("modules"), None);
            }
        } else if let Some(route) = block["route"].as_str() {
            match route {
                "library" | "library/playlists" | "liked" => shell.tab = Tab::Library,
                "library/local/artists" => shell.tab = Tab::Local,
                // History and most-played entries are already displayed on this page.
                _ => {}
            }
        }
    }
    Some(el)
}

fn player_styles<'a>(shell: &mut Shell, ui: &mut Ui, module: &Module, key: Id) -> El<'a> {
    let player = &module.theme.as_ref().unwrap_or(&Value::Null)["player"];
    let mut buttons = row().wrap().gap(8.0);
    for (index, variant) in std::iter::once(player).chain(player["variants"].as_array().into_iter().flatten()).enumerate() {
        let Some(name) = variant["name"].as_str() else { continue };
        let Some(variant_id) = variant["id"].as_str() else { continue };
        let me = sub(key, index as u64 + 1);
        let selected = module.values.get("playerVariant").map_or(index == 0, |value| value == variant_id);
        if ui.clicked(me) && !selected {
            let mut updated = module.clone();
            updated.values.insert("playerVariant".to_owned(), variant_id.to_owned());
            shell.backend.module_save(updated);
        }
        buttons = buttons.child(action_pill(ui, me, name.to_owned(), false, selected));
    }
    buttons
}

fn preview<'a>(shell: &mut Shell, ui: &mut Ui, key: Id) -> El<'a> {
    let cover_url = shell.current.as_ref().map(|song| shell.backend.downloads.song_cover(song)).unwrap_or_default();
    let art = shell.images.get(&shell.backend, &cover_url, 72.0, 72.0, 1.0)
        .map(|asset| image(asset).size(72.0, 72.0).radius(14.0))
        .unwrap_or_else(|| row().size(72.0, 72.0).center().child(icon("music", 27.0, TEXT_SECONDARY)));
    if ui.clicked(key) && shell.current.is_some() {
        shell.toggle_play();
    }
    let title = shell.current.as_ref().map(|song| song.title.as_str()).unwrap_or("Nothing playing");
    let control = action_pill(ui, key, if shell.playing() { "Pause" } else { "Play" }, false, shell.current.is_some());
    let progress = if shell.duration() > 0.0 { (shell.position() / shell.duration()).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let accent = super::module_theme::accent(shell, &cover_url);
    let line = row().w_full().h(4.0).radius(2.0).bg(Color::WHITE.with_alpha(0.15))
        .child(div().w_pct(progress).h(4.0).radius(2.0).bg(accent));
    row().w_full().gap(12.0).align_center().radius(16.0).px(14.0).py(12.0).bg(Color::WHITE.with_alpha(0.09))
        .child(art).child(col().grow(1.0).min_w(0.0).gap(10.0).child(text_raw(title.to_owned(), bold(16.0, TEXT).lines(1))).child(line))
        .child_if(shell.current.is_some(), || control)
}

fn library_block<'a>(shell: &mut Shell, ui: &mut Ui, block: &Value, key: Id, kind: &str) -> El<'a> {
    let limit = number(&block["limit"]).unwrap_or(8.0).clamp(1.0, 30.0) as usize;
    let mut entries = Vec::new();
    if let Some(snap) = shell.library.snapshot() {
        match kind {
            "songs" => {
                let songs: Vec<_> = match block["source"].as_str() {
                    Some("liked") => snap.liked_songs.iter().take(limit).cloned().collect(),
                    Some("top") => snap.recap.top_songs.iter().take(limit).map(|entry| entry.song.clone()).collect(),
                    _ => snap.recent_songs.iter().take(limit).cloned().collect(),
                };
                entries.extend(songs.into_iter().map(|song| (song.title.clone(), Link::Song(song))));
            }
            "albums" => {
                let mut seen = std::collections::HashSet::new();
                entries.extend(snap.liked_songs.iter().chain(&snap.recent_songs).filter_map(|song| {
                    let album = song.album.as_ref()?;
                    let id = album.id.clone();
                    seen.insert(id.clone()).then(|| (album.name.clone(), Link::Collection(CollectionId::Album(id))))
                }).take(limit));
            }
            "artists" => {
                let mut seen = std::collections::HashSet::new();
                entries.extend(snap.liked_songs.iter().chain(&snap.recent_songs).flat_map(|song| &song.artists)
                    .filter(|artist| seen.insert(artist.name.clone())).take(limit)
                    .map(|artist| (artist.name.clone(), Link::Search)));
            }
            "playlists" => entries.extend(snap.playlists.iter().take(limit)
                .map(|p| (p.name.clone(), Link::Collection(CollectionId::Playlist(p.id.clone()))))),
            _ => {}
        }
    }
    let horizontal = block["layout"] == "row";
    let mut list = if horizontal { row().wrap() } else { col() }.w_full().gap(7.0);
    if entries.is_empty() {
        let label = block["empty"].as_str().unwrap_or("Nothing here yet");
        return list.child(text_raw(label.to_owned(), font(15.0, TEXT_SECONDARY)));
    }
    for (index, (label, link)) in entries.into_iter().enumerate() {
        let me = sub(key, index as u64 + 1);
        if ui.clicked(me) {
            match link {
                Link::Song(song) => shell.pick(song),
                Link::Collection(id) => shell.open(Opened { id, title: label.clone(), cover: None }, None),
                Link::Search => shell.snapshot_search(&label),
            }
        }
        list = list.child(action_pill(ui, me, label, false, false));
    }
    list
}

enum Link {
    Song(mochy_core::youtube::models::SongItem),
    Collection(CollectionId),
    Search,
}
