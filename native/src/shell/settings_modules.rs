// add a module by link or archive, switch it on or off, configure or remove it

use super::settings::{action_pill, card_group, page_title, row_divider, section_title};
use super::Shell;
use crate::gfx::Color;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY, TEXT_TERTIARY};
use crate::ui::{col, div, icon, id, id_at, id_pair, row, text, text_raw, El, Ui};
use crate::widgets::{hover, text_field, toggle_switch, TextFieldOpts};
use mochy_core::modules::{CatalogEntry, Module};

#[derive(Default)]
pub(crate) struct ModulesUi {
    pub list: Vec<Module>,
    pub asked: bool,
    link: String,
    pub adding: bool,
    catalog_open: bool,
    catalog_loading: bool,
    catalog: Option<Result<Vec<CatalogEntry>, String>>,
    // the module whose page is open in the list, and the text fields' values while they're typed
    open: Option<String>,
    drafts: std::collections::HashMap<(String, String), String>,
    pub(super) theme_page: Option<(String, String)>,
    pub(super) editor: Option<super::module_editor::Editor>,
}

impl ModulesUi {
    pub fn accept_catalog(&mut self, result: Result<Vec<CatalogEntry>, String>) {
        self.catalog_loading = false;
        self.catalog = Some(result);
    }
}

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    if let Some((module_id, page_id)) = shell.modules.theme_page.clone() {
        if let Some(module) = shell.modules.list.iter().find(|module| module.id == module_id && module.enabled).cloned() {
            if page_id == super::module_editor::PAGE {
                let back = id("module-page-back");
                if !ui.clicked(back) {
                    return col().w_full().gap(12.0)
                        .child(row().child(action_pill(ui, back, "Modules", false, false)))
                        .child(super::module_editor::render(shell, ui, &module));
                }
                shell.modules.editor = None;
            }
            if let Some(page) = module.theme.as_ref().and_then(|theme| theme["pages"].as_array())
                .and_then(|pages| pages.iter().find(|page| page["id"] == page_id)) {
                let back = id("module-page-back");
                if !ui.clicked(back) {
                    return col().w_full().gap(12.0)
                        .child(row().child(action_pill(ui, back, "Modules", false, false)))
                        .child(super::module_pages::settings(shell, ui, &module, page));
                }
            }
        }
        shell.modules.theme_page = None;
    }
    if !shell.modules.asked {
        shell.modules.asked = true;
        shell.backend.modules();
    }
    let add = id("mod-add");
    let zip_btn = id("mod-zip");
    let (field, _, submitted) = text_field(ui, id("mod-link"), &mut shell.modules.link, TextFieldOpts { placeholder: "Paste a module URL or .zip link", max_len: 300, icon: Some("link"), ..TextFieldOpts::default() });
    let ready = !shell.modules.link.trim().is_empty() && !shell.modules.adding;
    if (ui.clicked(add) || submitted) && ready {
        shell.modules.adding = true;
        shell.backend.module_add(shell.modules.link.trim().to_string());
        shell.modules.link.clear();
    }
    if ui.clicked(zip_btn) && !shell.modules.adding {
        shell.modules.adding = true;
        shell.backend.module_pick_file();
    }
    let label = if shell.modules.adding { "Adding..." } else { "Add" };
    let adder = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0).child(
        row()
            .gap(10.0)
            .child(div().grow(1.0).min_w(0.0).child(field))
            .child(action_pill(ui, add, label, false, ready))
            .child(action_pill(ui, zip_btn, "Import .zip", false, false).no_shrink()),
    );

    let mut page = col().w_full().child(page_title("Modules")).child(adder)
        .child(catalog(shell, ui));
    let modules = shell.modules.list.clone();
    if modules.is_empty() {
        return page.child(text("beta unstable", font(12.5, TEXT_TERTIARY).line_height(1.4)).margin(12.0, 0.0, 0.0, 8.0));
    }
    page = page.child(section_title("Added"));
    let mut group = card_group();
    for (i, m) in modules.iter().enumerate() {
        if i > 0 {
            group = group.child(row_divider());
        }
        group = group.child(module_row(shell, ui, m, i));
    }
    page.child(group)
}

fn catalog<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let open = id("module-catalog-open");
    let refresh = id("module-catalog-refresh");
    let state = &mut shell.modules;
    if ui.clicked(open) {
        state.catalog_open = !state.catalog_open;
    }
    if state.catalog_open && !state.catalog_loading && (state.catalog.is_none() || ui.clicked(refresh)) {
        state.catalog_loading = true;
        shell.backend.module_catalog();
    }
    let mut group = card_group().pad(14.0, 14.0, 14.0, 14.0).gap(10.0)
        .child(row().gap(8.0).wrap()
            .child(action_pill(ui, open, if state.catalog_open { "Close catalog" } else { "Browse catalog" }, false, true))
            .child_if(state.catalog_open && !state.catalog_loading, || action_pill(ui, refresh, "Refresh", false, false)));
    if state.catalog_open {
        group = group.child(text("Public module catalog", bold(15.0, TEXT)));
        if state.catalog_loading {
            group = group.child(text("Loading module catalog…", font(13.0, TEXT_SECONDARY)));
        } else {
            match state.catalog.as_ref() {
                Some(Ok(entries)) if !entries.is_empty() => {
                    for (index, entry) in entries.iter().enumerate() {
                        let add = id_at("module-catalog-add", index);
                        if !state.adding && ui.clicked(add) {
                            state.adding = true;
                            shell.backend.module_add(entry.url.clone());
                        }
                        let mut details = col().min_w(0.0).grow(1.0).gap(4.0)
                            .child(text_raw(entry.name.clone(), bold(14.0, TEXT)));
                        if let Some(author) = entry.author.as_ref().filter(|name| !name.is_empty()) {
                            details = details.child(text_raw(author.clone(), font(12.0, TEXT_TERTIARY)));
                        }
                        if !entry.description.is_empty() {
                            details = details.child(text_raw(entry.description.clone(), font(13.0, TEXT_SECONDARY)));
                        }
                        group = group.child(row_divider()).child(row().w_full().gap(10.0).align_center()
                            .child(details).child(action_pill(ui, add, if state.adding { "Adding..." } else { "Add" }, false, !state.adding)));
                    }
                }
                Some(Ok(_)) => group = group.child(text("The public catalog has no modules right now.", font(13.0, TEXT_SECONDARY))),
                Some(Err(error)) => group = group.child(text(crate::i18n::tr((error.clone()).into()), font(13.0, TEXT_SECONDARY))),
                None => {}
            }
        }
    }
    col().w_full().margin(12.0, 0.0, 0.0, 0.0).child(group)
}

fn module_row<'a>(shell: &mut Shell, ui: &mut Ui, m: &Module, i: usize) -> El<'a> {
    let me = id_at("mod-row", i);
    let toggle = id_at("mod-on", i);
    if ui.clicked(toggle) {
        let mut next = m.clone();
        next.enabled = !next.enabled;
        shell.backend.module_save(next);
    } else if ui.clicked(me) {
        shell.modules.open = if shell.modules.open.as_deref() == Some(m.id.as_str()) { None } else { Some(m.id.clone()) };
    }
    let lit = hover(ui, me);
    let letter: String = m.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let badge = row().size(40.0, 40.0).radius(12.0).center().no_shrink().bg(Color::WHITE).child(text(letter, bold(17.0, Color::BLACK)));
    let mut chips = row().gap(6.0);
    for (on, label) in [(m.plays_songs(), "Songs"), (m.has_lyrics(), "Lyrics"), (m.resources.iter().any(|r| r == "metadata"), "Song info"), (m.has_shader(), "Shader"), (m.theme.is_some(), "Theme")] {
        if on {
            chips = chips.child(row().px(8.0).py(2.0).radius(999.0).bg(Color::WHITE.with_alpha(0.1)).child(text(label, bold(11.0, TEXT_SECONDARY))));
        }
    }
    let head = row()
        .id(me)
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(14.0)
        .radius(20.0)
        .align_center()
        .bg(Color::WHITE.with_alpha(0.04 * lit))
        .child(badge)
        .child(col().grow(1.0).min_w(0.0).gap(5.0).child(row().gap(8.0).align_center().child(text(m.name.clone(), bold(14.5, TEXT).lines(1))).child(text(format!("v{}", m.version), font(12.0, TEXT_TERTIARY)))).child(chips))
        .child(div().id(toggle).child(toggle_switch(ui, toggle, m.enabled)));
    let open = shell.modules.open.as_deref() == Some(m.id.as_str());
    if !open {
        return head;
    }
    let remove = id_at("mod-remove", i);
    if ui.clicked(remove) {
        shell.backend.module_remove(m.id.clone());
        shell.modules.open = None;
    }
    let mut details = col().w_full().gap(10.0).pad(0.0, 16.0, 14.0, 68.0);
    if !m.description.is_empty() {
        details = details.child(text(m.description.clone(), font(13.0, TEXT_SECONDARY).line_height(1.4)));
    }
    let who = m.author.clone().map(|a| format!("By {a} · {}", m.base)).unwrap_or_else(|| m.base.clone());
    details = details.child(text(crate::i18n::tr((who).into()), font(12.0, TEXT_TERTIARY).lines(1)));
    if m.enabled {
        if m.theme.is_some() {
            let edit = id_at("mod-layout-editor", i);
            if ui.clicked(edit) {
                shell.modules.editor = Some(super::module_editor::Editor::new(m));
                shell.modules.theme_page = Some((m.id.clone(), super::module_editor::PAGE.to_owned()));
            }
            details = details.child(row().child(action_pill(ui, edit, "Edit player layout", false, false)));
        }
        let pages = m.theme.as_ref().and_then(|theme| theme["pages"].as_array());
        for (index, page) in pages.into_iter().flatten().enumerate().filter(|(_, page)| page["inSettings"] == true) {
            let (Some(page_id), Some(title)) = (page["id"].as_str(), page["title"].as_str()) else { continue };
            let open_page = id_pair("mod-theme-page", i, index);
            if ui.clicked(open_page) {
                shell.modules.theme_page = Some((m.id.clone(), page_id.to_owned()));
            }
            details = details.child(row().child(action_pill(ui, open_page, title.to_owned(), false, false)));
        }
    }
    for (k, setting) in m.settings.iter().enumerate() {
        details = details.child(setting_row(shell, ui, m, setting, i, k));
    }
    details = details.child(row().child(action_pill(ui, remove, "Remove", true, false)));
    col().w_full().child(head).child(details)
}

// one of a module's options, a row of choices, a switch or a line to type in
pub(super) fn setting_row<'a>(shell: &mut Shell, ui: &mut Ui, m: &Module, s: &mochy_core::modules::Setting, i: usize, k: usize) -> El<'a> {
    let value = m.values.get(&s.key).cloned().unwrap_or_else(|| s.default.clone());
    let save = |shell: &mut Shell, v: String| {
        let mut next = m.clone();
        next.values.insert(s.key.clone(), v);
        shell.backend.module_save(next);
    };
    let title = text(s.label.clone(), bold(13.0, TEXT));
    match s.kind.as_str() {
        "select" => {
            let mut chips = row().gap(6.0).wrap();
            for (o, option) in s.options.iter().enumerate() {
                let me = id_pair("mod-opt", i * 64 + k, o);
                if ui.clicked(me) && *option != value {
                    save(shell, option.clone());
                }
                let on = *option == value;
                let lit = hover(ui, me);
                chips = chips.child(row().id(me).px(12.0).py(6.0).radius(999.0).bg(if on { Color::WHITE } else { Color::WHITE.with_alpha(0.08 + 0.06 * lit) }).child(text(option.clone(), bold(12.0, if on { Color::BLACK } else { TEXT }))));
            }
            col().gap(6.0).child(title).child(chips)
        }
        "toggle" => {
            let me = id_pair("mod-flag", i, k);
            let on = value == "true";
            if ui.clicked(me) {
                save(shell, (!on).to_string());
            }
            row().id(me).w_full().align_center().justify_between().child(title).child(toggle_switch(ui, me, on))
        }
        _ => {
            let key = (m.id.clone(), s.key.clone());
            let draft = shell.modules.drafts.entry(key.clone()).or_insert_with(|| value.clone());
            let (field, _, submitted) = text_field(ui, id_pair("mod-text", i, k), draft, TextFieldOpts { placeholder: "", max_len: 200, ..TextFieldOpts::default() });
            if submitted {
                let v = draft.clone();
                save(shell, v);
            }
            col().gap(6.0).child(title).child(field).child(row().gap(4.0).child(icon("check", 11.0, TEXT_TERTIARY)).child(text("Press return to save", font(11.5, TEXT_TERTIARY))))
        }
    }
}
