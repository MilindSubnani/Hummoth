use super::settings::action_pill;
use super::Shell;
use crate::gfx::{Color, Rect};
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, row, text, El, Ui};
use mochy_core::modules::Module;
use serde_json::Value;

pub(super) const PAGE: &str = "desktop-layout-editor";
const KEY: &str = "desktopLayout";
const PREVIEW: [(f32, f32, f32, f32); 3] = [
    (0.08, 0.13, 0.32, 0.50),
    (0.08, 0.69, 0.38, 0.18),
    (0.53, 0.19, 0.38, 0.62),
];
const LABELS: [(&str, &str); 3] = [("Cover", "album"), ("Playback controls", "play"), ("Lyrics", "lyrics")];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Self { dx: 0.0, dy: 0.0, scale: 1.0 }
    }
}

impl Placement {
    pub fn apply(self, rect: Rect, width: f32, height: f32) -> Rect {
        let dw = rect.w * (self.scale - 1.0);
        let dh = rect.h * (self.scale - 1.0);
        Rect::new(rect.x + width * self.dx - dw * 0.5, rect.y + height * self.dy - dh * 0.5, rect.w + dw, rect.h + dh)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Layout(pub [Placement; 3]);

impl Layout {
    pub fn read(module: &Module) -> Self {
        let Some(value) = module.values.get(KEY).and_then(|raw| serde_json::from_str::<Value>(raw).ok()) else {
            return Self::default();
        };
        let mut layout = Self::default();
        for (index, placement) in layout.0.iter_mut().enumerate() {
            let item = &value[index];
            *placement = Placement {
                dx: super::module_theme::number(&item[0]).unwrap_or(0.0).clamp(-0.45, 0.45),
                dy: super::module_theme::number(&item[1]).unwrap_or(0.0).clamp(-0.45, 0.45),
                scale: super::module_theme::number(&item[2]).unwrap_or(1.0).clamp(0.6, 1.4),
            };
        }
        layout
    }

    fn save(self, module: &mut Module) {
        if self == Self::default() {
            module.values.remove(KEY);
        } else {
            let parts = self.0.map(|p| [p.dx, p.dy, p.scale]);
            module.values.insert(KEY.to_owned(), serde_json::json!(parts).to_string());
        }
    }
}

pub(super) struct Editor {
    pub module_id: String,
    layout: Layout,
    selected: usize,
    drag_base: Option<(usize, bool, Placement)>,
}

impl Editor {
    pub fn new(module: &Module) -> Self {
        Self { module_id: module.id.clone(), layout: Layout::read(module), selected: 0, drag_base: None }
    }
}

pub(super) fn render<'a>(shell: &mut Shell, ui: &mut Ui, module: &Module) -> El<'a> {
    let mut editor = shell.modules.editor.take().filter(|editor| editor.module_id == module.id)
        .unwrap_or_else(|| Editor::new(module));
    let reset = id("theme-layout-reset");
    let save = id("theme-layout-save");
    let surface = id("theme-layout-preview");
    let metrics = ui.rect(surface).unwrap_or(Rect::new(0.0, 0.0, 500.0, 300.0));
    let (width, height) = (metrics.w.max(1.0), metrics.h.max(1.0));
    for index in 0..PREVIEW.len() {
        let block = id_at("theme-layout-block", index);
        let handle = id_at("theme-layout-resize", index);
        let gesture = [block, handle].into_iter().enumerate().find_map(|(kind, key)| {
            ui.gesture_origin(key).zip(ui.input.pointer).map(|(origin, pointer)| (kind == 1, key, origin, pointer))
        });
        if let Some((resize, key, (x, y), (new_x, new_y))) = gesture {
            let base = match editor.drag_base {
                Some((i, resizing, base)) if i == index && resize == resizing => base,
                _ => editor.layout.0[index],
            };
            editor.drag_base = (!ui.released_from(key)).then_some((index, resize, base));
            editor.selected = index;
            let (dx, dy) = ((new_x - x) / width, (new_y - y) / height);
            let (_, _, w, h) = PREVIEW[index];
            editor.layout.0[index] = if resize {
                let scale = base.scale + 0.65 * (dx / w + dy / h);
                Placement { scale: scale.clamp(0.6, 1.4), ..base }
            } else {
                Placement { dx: (base.dx + dx).clamp(-0.45, 0.45), dy: (base.dy + dy).clamp(-0.45, 0.45), ..base }
            };
        }
    }
    if !ui.input.down {
        editor.drag_base = None;
    }
    if ui.clicked(reset) {
        editor.layout = Layout::default();
    }
    let dirty = editor.layout != Layout::read(module);
    if ui.clicked(save) && dirty {
        let mut updated = module.clone();
        editor.layout.save(&mut updated);
        shell.backend.module_save(updated);
    }
    let mut preview = div().id(surface).w_full().h(300.0).radius(16.0).clip().bg(Color::hex(0x101015));
    for (index, (x, y, w, h)) in PREVIEW.into_iter().enumerate() {
        let bounds = editor.layout.0[index].apply(Rect::new(x * width, y * height, w * width, h * height), width, height);
        let (label, symbol) = LABELS[index];
        let selected = index == editor.selected;
        let tint = if selected { Color::hex(0xafb9f5) } else { Color::WHITE.with_alpha(0.36) };
        preview = preview.child(col().id(id_at("theme-layout-block", index))
            .absolute(Some(bounds.y), None, None, Some(bounds.x))
            .size(bounds.w, bounds.h).radius(11.0).stroke(1.0, tint).bg(Color::hex(0x212634))
            .center().gap(6.0)
            .child(icon(symbol, 17.0, tint))
            .child(text(label, bold(11.0, TEXT).lines(1)))
            .child(div().id(id_at("theme-layout-resize", index)).absolute(None, Some(0.0), Some(0.0), None)
                .size(18.0, 18.0).radius(4.0).bg(tint)));
    }
    shell.modules.editor = Some(editor);
    col().w_full().gap(12.0)
        .child(text("Player layout", bold(25.0, TEXT)))
        .child(text("Drag a block to move it. Drag its lower-right handle to resize it.", font(13.0, TEXT_SECONDARY)))
        .child(preview)
        .child(row().gap(8.0).child(action_pill(ui, reset, "Reset layout", false, false))
            .child(action_pill(ui, save, "Save layout", false, dirty)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_round_trips_and_offsets_scale_with_the_window() {
        let mut module: Module = serde_json::from_value(serde_json::json!({
            "id":"zip.test", "base":"zip", "name":"Test", "description":"",
            "version":"1", "resources":[], "enabled":true, "addedAt":0
        })).unwrap();
        assert_eq!(Layout::read(&module), Layout::default());
        let mut layout = Layout::default();
        layout.0[1] = Placement { dx: 0.125, dy: -0.125, scale: 1.25 };
        layout.save(&mut module);
        let loaded = Layout::read(&module);
        assert_eq!(loaded, layout);
        assert_eq!(loaded.0[1].apply(Rect::new(200.0, 160.0, 80.0, 40.0), 800.0, 480.0),
            Rect::new(290.0, 95.0, 100.0, 50.0));
        Layout::default().save(&mut module);
        assert!(!module.values.contains_key(KEY));
    }
}
