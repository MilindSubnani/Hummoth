// add a module by link or archive, switch it on or off, configure or remove it

use super::settings::{action_pill, back_button, page_title};
use super::Shell;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, id_pair, row, text, El, Ui};
use crate::widgets::{list_row, named, text_field, toggle_switch, word_button, TextFieldOpts};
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
                    return col().w_full()
                        .child(back_button(ui, back))
                        .child(super::module_editor::render(shell, ui, &module));
                }
                shell.modules.editor = None;
            }
            if let Some(page) = module.theme.as_ref().and_then(|theme| theme["pages"].as_array())
                .and_then(|pages| pages.iter().find(|page| page["id"] == page_id)) {
                let back = id("module-page-back");
                if !ui.clicked(back) {
                    return col().w_full()
                        .child(back_button(ui, back))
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
    let (field, _, submitted) = text_field(ui, id("mod-link"), &mut shell.modules.link, TextFieldOpts { placeholder: "https://", max_len: 300, ..TextFieldOpts::default() });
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
    let adder = row().w_full().gap(10.0).align_end().child(named("Paste an add-on link", field).w(0.0).grow(1.0)).child(action_pill(ui, add, label, false, ready));
    let from_file = list_row(ui, zip_btn, Some("folder"), "Add one from a .zip file", None, None);

    let mut page = col().w_full().child(page_title("Add-ons"));
    let modules = shell.modules.list.clone();
    for (i, m) in modules.iter().enumerate() {
        page = page.child(module_row(shell, ui, m, i));
    }
    if modules.is_empty() {
        page = page.child(text("Add-ons change how the player looks or bring lyrics and songs from more places. Other people make them, so only add ones you trust.", font(16.0, TEXT_SECONDARY)));
    }
    page.child(adder).child(div().h(10.0)).child(from_file).child(catalog(shell, ui))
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
    let mut group = col().w_full().child(list_row(ui, open, Some("box"), if state.catalog_open { "Close the public list" } else { "See the public list" }, None, None));
    if !state.catalog_open {
        return group;
    }
    let quiet = |words: std::borrow::Cow<'a, str>| text(words, font(15.5, TEXT_SECONDARY)).margin(12.0, 0.0, 0.0, 0.0);
    if state.catalog_loading {
        return group.child(quiet("Loading module catalog…".into()));
    }
    match state.catalog.as_ref() {
        Some(Ok(entries)) if !entries.is_empty() => {
            for (index, entry) in entries.iter().enumerate() {
                let add = id_at("module-catalog-add", index);
                if !state.adding && ui.clicked(add) {
                    state.adding = true;
                    shell.backend.module_add(entry.url.clone());
                }
                let about = [entry.author.clone().unwrap_or_default(), entry.description.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". ");
                let button = action_pill(ui, add, if state.adding { "Adding..." } else { "Add" }, false, !state.adding);
                group = group.child(list_row(ui, id_at("module-catalog-row", index), None, entry.name.clone(), Some(about.into()), Some(button)));
            }
        }
        Some(Ok(_)) => group = group.child(quiet("The public catalog has no modules right now.".into())),
        Some(Err(error)) => group = group.child(quiet(crate::i18n::tr(error.clone().into()).into_owned().into())),
        None => {}
    }
    group.child(row().margin(14.0, 0.0, 0.0, 0.0).child(action_pill(ui, refresh, "Refresh", false, false)))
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
    let does: Vec<&str> = [(m.plays_songs(), "Songs"), (m.has_lyrics(), "Lyrics"), (m.resources.iter().any(|r| r == "metadata"), "Song info"), (m.has_shader(), "Shader"), (m.theme.is_some(), "Theme")]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, label)| crate::i18n::tr_str(label))
        .collect();
    let about = format!("{} · v{}", does.join(", "), m.version);
    let switch = toggle_switch(ui, toggle, m.enabled).id(toggle);
    let head = list_row(ui, me, Some("box"), m.name.clone(), Some(about.into()), Some(switch));
    let open = shell.modules.open.as_deref() == Some(m.id.as_str());
    if !open {
        return head;
    }
    let remove = id_at("mod-remove", i);
    if ui.clicked(remove) {
        shell.backend.module_remove(m.id.clone());
        shell.modules.open = None;
    }
    let mut details = col().w_full().gap(12.0).pad(12.0, 0.0, 22.0, 39.0);
    if !m.description.is_empty() {
        details = details.child(text(m.description.clone(), font(15.5, TEXT_SECONDARY)));
    }
    let who = m.author.clone().map(|a| format!("By {a} · {}", m.base)).unwrap_or_else(|| m.base.clone());
    details = details.child(text(crate::i18n::tr((who).into()), font(14.0, TEXT_SECONDARY).lines(1)));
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
    let title = text(s.label.clone(), bold(15.5, TEXT));
    match s.kind.as_str() {
        "select" => {
            let mut chips = row().gap(18.0).wrap();
            for (o, option) in s.options.iter().enumerate() {
                let me = id_pair("mod-opt", i * 64 + k, o);
                if ui.clicked(me) && *option != value {
                    save(shell, option.clone());
                }
                chips = chips.child(word_button(ui, me, option.clone(), *option == value));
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
            col().child(title).child(field).child(text("Press return to save", font(14.0, TEXT_SECONDARY)).margin(6.0, 0.0, 0.0, 0.0))
        }
    }
}
