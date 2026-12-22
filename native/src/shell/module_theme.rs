use super::{module_motion, settings_prefs, Shell, Tab};
use crate::gfx::{Backdrop, Color, Fill, Gpu, Rect, Renderer, RuntimeShader, Scene, ShaderEffect};
use crate::ui::{div, paint, El, Ui};
use mochy_core::modules::Module;
use serde_json::Value;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Theme {
    module: Option<Module>,
    shaders: HashMap<String, Rc<RuntimeShader>>,
    images: HashMap<String, String>,
    fonts: Vec<std::path::PathBuf>,
    app_font: bool,
    animated: bool,
    time: f32,
    opened_at: f32,
    played_at: f32,
    song: Option<String>,
    full: bool,
    playing: bool,
    liked: bool,
    liked_at: f32,
    layout: super::module_editor::Layout,
}

impl Theme {
    pub fn sync(&mut self, list: &[Module], gpu: &Gpu, renderer: &mut Renderer) {
        let active = list.iter().rev().find(|m| m.enabled && m.theme.is_some());
        if self.module.as_ref().and_then(|m| m.dir.as_ref()) != active.and_then(|m| m.dir.as_ref()) {
            self.shaders.clear();
            self.images.clear();
            self.fonts.clear();
            self.app_font = false;
            self.animated = false;
            if let Some(module) = active {
                for name in module.theme_shaders() {
                    let Some(path) = module.theme_asset(name) else { continue };
                    let Ok(source) = std::fs::read_to_string(path) else { continue };
                    let straight_alpha = module.theme.as_ref().and_then(|theme| seek_node(&theme["player"]))
                        .is_some_and(|node| node["shader"] == name && node["premultipliedAlpha"].as_bool() != Some(true));
                    match renderer.shader_with_alpha(gpu, &source, straight_alpha) {
                        Ok(shader) => { self.shaders.insert(name.to_string(), shader); }
                        Err(error) => crate::diag::log(&format!("Theme effect {name}: {error}")),
                    }
                }
                if let Some(theme) = &module.theme {
                    theme_images(theme, module, &mut self.images);
                    self.animated = has_motion(theme);
                    // Older desktop imports serialized the visual sections but omitted the font.
                    let old_manifest = theme.get("font").is_none().then(|| {
                        let bytes = std::fs::read(module.theme_asset("manifest.json")?).ok()?;
                        serde_json::from_slice::<Value>(&bytes).ok()
                    }).flatten();
                    let font = theme.get("font").or_else(|| old_manifest.as_ref()?.get("font"));
                    if let Some(font) = font {
                        self.app_font = font["scope"] == "app";
                        self.fonts = ["regular", "bold"].into_iter()
                            .filter_map(|key| module.theme_asset(font[key].as_str()?)).collect();
                    }
                }
            }
        }
        if self.module.as_ref() != active {
            self.layout = active.map_or_else(Default::default, super::module_editor::Layout::read);
            self.module = active.cloned();
        }
    }

    pub(super) fn placement(&self, part: usize) -> super::module_editor::Placement {
        self.layout.0[part]
    }

    pub fn apply_fonts(&self, text: &mut crate::gfx::TextSystem, in_player: bool) {
        text.set_module_fonts(&self.fonts, (self.app_font || in_player) && !self.fonts.is_empty());
    }

    pub(super) fn image_path(&self, name: &str) -> Option<&str> {
        self.images.get(name).map(String::as_str)
    }

    pub(super) fn module_id(&self) -> Option<&str> {
        self.module.as_ref().map(|m| m.id.as_str())
    }

    pub fn active(&self) -> bool {
        self.module.is_some()
    }

    pub fn has_effects(&self) -> bool {
        !self.shaders.is_empty()
    }

    pub fn has_animation(&self) -> bool {
        self.animated || self.has_effects()
    }

    pub fn nav_draggable(&self) -> bool {
        self.manifest()["bar"]["drag"] == true
    }

    pub fn declares_action(&self, action: &str) -> bool {
        [&self.manifest()["mini"], self.player_manifest(), &self.player_manifest()["lyricsPage"]]
            .into_iter().any(|node| module_motion::find(node, &|block| block["action"] == action && self.visible(block)).is_some())
    }

    pub fn player_menu(&self) -> impl Iterator<Item = &Value> {
        self.player_manifest()["menu"].as_array().into_iter().flatten()
    }

    pub fn related_search(&self) -> Option<&str> {
        self.manifest()["actions"].as_array()?.iter().find_map(|item| item["search"].as_str()).filter(|s| s.len() <= 256)
    }

    pub fn nav_pose(&self, ui: &mut Ui, key: crate::ui::Id, selected: bool, enabled: bool) -> module_motion::Pose {
        if !enabled {
            return module_motion::Pose::default();
        }
        #[derive(Default)]
        struct NavMotion { selected: bool, selected_at: Option<f32>, pressed_at: Option<f32> }
        let bar = &self.manifest()["bar"];
        let time = ui.time();
        let pressed = ui.input.pressed && ui.pressed(key);
        let state = ui.memory::<NavMotion>(key);
        if selected && !state.selected { state.selected_at = Some(time); }
        state.selected = selected;
        if pressed { state.pressed_at = Some(time); }
        let edges = [(state.selected_at, &bar["select"]), (state.pressed_at, &bar["press"])];
        let keys = &bar["keyframes"];
        let mut pose = module_motion::Pose::default();
        for (at, spec) in edges {
            if let Some(at) = at.filter(|_| !spec.is_null()) {
                let elapsed = time - at;
                if elapsed < module_motion::end_time(spec) {
                    pose = pose.combine(module_motion::transition(spec, keys, elapsed));
                    ui.keep_moving();
                }
            }
        }
        if selected && !bar["idle"].is_null() {
            let phase = time.rem_euclid(module_motion::end_time(&bar["idle"]));
            pose = pose.combine(module_motion::transition(&bar["idle"], keys, phase));
            ui.keep_moving();
        }
        pose
    }

    pub fn tick(&mut self, time: f32, song: Option<&str>, full: bool, playing: bool, liked: bool) {
        self.time = time;
        if self.song.as_deref() == song {
            if self.liked != liked { self.liked_at = time; }
        } else {
            self.liked_at = time - 10.0;
        }
        if (full && !self.full) || self.song.as_deref() != song {
            self.opened_at = time;
            self.song = song.map(str::to_owned);
        }
        if full && self.full {
            if playing != self.playing { self.played_at = time; }
        } else {
            self.played_at = time - 10.0;
        }
        self.full = full;
        self.playing = playing;
        self.liked = liked;
    }

    pub fn like_motion(&self, mini: bool, enabled: bool) -> module_motion::Pose {
        if !enabled { return module_motion::Pose::default(); }
        let section = if mini { &self.manifest()["mini"] } else { self.player_manifest() };
        let event = if self.liked { "like" } else { "unlike" };
        let Some(block) = module_motion::find(section, &|node| node["action"] == "like") else {
            return module_motion::Pose::default();
        };
        let spec = if !self.liked && block["on"][event].is_null() { &block["off"]["like"] } else { &block["on"][event] };
        module_motion::transition(spec, &section["keyframes"], self.time - self.liked_at)
    }

    pub fn entrance(&self, mini: bool, enabled: bool) -> module_motion::Pose {
        if !enabled { return module_motion::Pose::default(); }
        let section = if mini { &self.manifest()["mini"] } else { self.player_manifest() };
        let Some(block) = module_motion::find(section, &|node| node["enter"]["on"] == "song"
            && (mini || node["type"] == "cover") && self.visible(node)) else {
            return module_motion::Pose::default();
        };
        module_motion::transition(&block["enter"], &section["keyframes"], self.time - self.opened_at)
    }

    pub fn transport_motion(&self, audio: [f32; 4], enabled: bool) -> module_motion::Pose {
        if !enabled {
            return module_motion::Pose::default();
        }
        let player = &self.manifest()["player"];
        let event = if self.playing { "play" } else { "pause" };
        let spec = module_motion::find(player, &|node| node["action"] == "playPause" && node["on"].get(event).is_some());
        let motion = spec.map_or_else(module_motion::Pose::default, |node| {
            module_motion::transition(&node["on"][event], &player["keyframes"], self.time - self.played_at)
        });
        let lyrics_player = &player["lyricsPage"];
        let beat = module_motion::find(lyrics_player, &|node| node["action"] == "playPause" && node["animate"].is_object());
        beat.map_or(motion, |node| motion.combine(module_motion::looping(&node["animate"], &lyrics_player["keyframes"], self.time, audio)))
    }

    pub fn lyrics_motion(&self, enabled: bool) -> module_motion::Pose {
        if enabled {
            let page = &self.manifest()["player"]["lyricsPage"];
            if let Some(block) = module_motion::find(page, &|node| node["type"] == "lyrics" && node.get("enter").is_some()) {
                return module_motion::transition(&block["enter"], &page["keyframes"], self.time - self.opened_at);
            }
        }
        module_motion::Pose::default()
    }

    pub fn lyric_animations(&self) -> bool {
        self.setting("LyricAnim") != Some("false")
    }

    pub(super) fn manifest(&self) -> &Value {
        self.module.as_ref().and_then(|m| m.theme.as_ref()).unwrap_or(&Value::Null)
    }

    pub(super) fn setting(&self, name: &str) -> Option<&str> {
        let module = self.module.as_ref()?;
        module.values.get(name).map(String::as_str)
            .or_else(|| module.settings.iter().find(|s| s.key == name).map(|s| s.default.as_str()))
            .or_else(|| self.variant().or_else(|| self.manifest()["player"]["variants"].get(0))?["values"][name].as_str())
    }

    fn variant(&self) -> Option<&Value> {
        let selected = self.module.as_ref()?.values.get("playerVariant")?;
        self.manifest()["player"]["variants"].as_array()?.iter().find(|variant| variant["id"] == *selected)
    }

    fn player_manifest(&self) -> &Value {
        self.variant().filter(|variant| variant.get("blocks").is_some()).unwrap_or(&self.manifest()["player"])
    }

    pub(super) fn visible(&self, block: &Value) -> bool {
        let Some(condition) = block["when"].as_str() else { return true };
        if let Some((key, value)) = condition.split_once('=') {
            return self.setting(key) == Some(value);
        }
        if let Some(key) = condition.strip_prefix('!') {
            return self.setting(key) == Some("false");
        }
        self.setting(condition).is_some_and(|value| value != "false" && !value.is_empty())
    }

    pub(super) fn color(&self, value: &str, cover: Color) -> Option<Color> {
        let (primary, fallback) = value.split_once('|').unwrap_or((value, ""));
        let resolved = primary.strip_prefix('$').map_or(Some(primary), |key| self.setting(key));
        match resolved {
            Some("cover" | "played") => Some(cover),
            _ => resolved.and_then(hex_color).or_else(|| hex_color(fallback)),
        }
    }

    pub fn accent(&self, cover: Color) -> Color {
        for setting in ["Accent", "ringColor", "CustomLikeColor"] {
            if let Some(color) = self.setting(setting).and_then(|value| self.color(value, cover)).filter(|c| c.a > 0.0) {
                return color;
            }
        }
        let look = &self.manifest()["look"];
        if matches!(look["dynamicTheme"].as_str(), Some("true")) || look["dynamicTheme"].as_bool() == Some(true) {
            return cover.lerp(Color::WHITE, 0.45);
        }
        Color::WHITE
    }

    pub fn cover_corner(&self, default: f32, max: f32) -> f32 {
        number(&self.manifest()["look"]["thumbnailCornerRadius"]).unwrap_or(default).clamp(0.0, max)
    }

    pub fn mini_tint(&self, cover: Color, default: Color) -> Color {
        self.manifest().pointer("/mini/background/color").and_then(Value::as_str)
            .and_then(|color| self.color(color, cover)).unwrap_or(default)
    }

    pub fn paint_glass(&self, cover: Color, mini: bool) -> Option<impl FnOnce(&mut Scene, Rect) + 'static> {
        let glass = &self.manifest()["glass"];
        let effect = self.effect(glass)?;
        let blur = number(&glass["blur"]).unwrap_or(14.0).clamp(0.0, 64.0);
        let margin = number(&glass["margin"]).unwrap_or(0.0).clamp(0.0, 16.0);
        Some(move |scene: &mut Scene, rect: Rect| {
            let radius = if mini { rect.w.min(rect.h) * 0.5 } else { 20.0 };
            let scale = scene.scale();
            let effect = size(effect, scene, rect)
                .float("margin", margin * scale)
                .float("radius", radius * scale)
                .float("kind", if mini { 1.0 } else { 0.0 })
                .float("quality", 1.0)
                .color("chrome", cover)
                .color("cover", cover);
            scene.backdrop(Backdrop::blur(rect, blur).radius(radius).shader(effect));
        })
    }

    pub fn bar(&self, selected: usize, nav_top: f32) -> Option<El<'static>> {
        let bar = &self.manifest()["bar"];
        let effect = self.effect(bar)?;
        Some(paint(move |p, rect| {
            let scale = p.scene.scale();
            let top = (nav_top + 40.0 * selected as f32) * scale;
            let effect = size(effect, p.scene, rect)
                .float4("pill", 8.0 * scale, top, (rect.w - 8.0) * scale, top + 36.0 * scale)
                .float("pillShown", 1.0);
            p.scene.shader(rect, effect);
        }).absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
    }

    fn effect(&self, node: &Value) -> Option<ShaderEffect> {
        let mut effect = self.shaders.get(node["shader"].as_str()?)?.effect();
        if let Some(uniforms) = node["uniforms"].as_object() {
            for (name, value) in uniforms {
                if let Some(v) = number(value) {
                    effect = effect.float(name, v);
                } else if let Some(v) = value.as_array() {
                    let numbers: Option<Vec<_>> = v.iter().map(number).collect();
                    if let Some(numbers) = numbers {
                        effect = effect.floats(name, &numbers);
                    }
                } else if let Some(color) = value.as_str().and_then(hex_color) {
                    effect = effect.color(name, color);
                }
            }
        }
        Some(effect)
    }

    pub fn seek(&self, playing: bool, time: f32, progress: f32, seeking: bool, accent: Color) -> Option<El<'static>> {
        if self.setting("wavySeek") == Some("false") {
            return None;
        }
        let node = seek_node(&self.manifest()["player"])?;
        let effect = self.effect(node)?
            .float("time", time)
            .float("progress", progress)
            .float("playing", playing as u8 as f32)
            .float("seeking", seeking as u8 as f32)
            .color("played", accent);
        Some(paint(move |p, rect| p.scene.shader(rect, size(effect, p.scene, rect)))
            .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
    }

    pub fn lyrics_effect(&self, time: f32) -> Option<ShaderEffect> {
        fn lyrics_node(block: &Value) -> Option<&Value> {
            if block["type"] == "lyrics" && block["effect"].is_object() {
                return Some(&block["effect"]);
            }
            block["blocks"].as_array()?.iter().find_map(lyrics_node)
        }
        self.effect(lyrics_node(&self.manifest()["player"])?).map(|effect| effect.float("time", time))
    }
}

fn has_motion(value: &Value) -> bool {
    match value {
        Value::Object(fields) => ["animate", "enter", "idle", "keyframes"].iter().any(|key| fields.contains_key(*key))
            || fields.values().any(has_motion),
        Value::Array(items) => items.iter().any(has_motion),
        _ => false,
    }
}

fn seek_node(block: &Value) -> Option<&Value> {
    let children = block["blocks"].as_array()?;
    if children.iter().any(|child| child["type"] == "progress") {
        if let Some(shader) = children.iter().find(|child| child["type"] == "shader") {
            return Some(shader);
        }
    }
    children.iter().find_map(seek_node)
}

fn theme_images(value: &Value, module: &Module, images: &mut HashMap<String, String>) {
    if let Some(children) = value.as_array() {
        for child in children {
            theme_images(child, module, images);
        }
    }
    if let Some(fields) = value.as_object() {
        if let Some(path) = fields.get("image").and_then(Value::as_str) {
            if let Some(file) = module.theme_asset(path) {
                images.insert(path.to_owned(), file.to_string_lossy().into_owned());
            }
        }
        for child in fields.values() {
            theme_images(child, module, images);
        }
    }
}

pub(super) fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|value| value as f32)
        .or_else(|| value.as_str()?.parse().ok()).filter(|value| value.is_finite())
}

fn hex_color(value: &str) -> Option<Color> {
    let value = value.strip_prefix('#')?;
    let bits = u32::from_str_radix(value, 16).ok()?;
    match value.len() {
        6 => Some(Color::hex(bits)),
        8 => Some(Color::hex(bits & 0xffffff).with_alpha((bits >> 24) as f32 / 255.0)),
        _ => None,
    }
}

pub(super) fn size(effect: ShaderEffect, scene: &Scene, rect: Rect) -> ShaderEffect {
    let scale = scene.scale();
    effect.float2("size", rect.w * scale, rect.h * scale).float("density", scale)
}

pub(super) fn accent(shell: &Shell, cover: &str) -> Color {
    shell.theme.accent(shell.images.theme(cover).unwrap_or(Color::hex(0x7f8597)))
}

pub(super) fn home(shell: &mut Shell, scene: &mut Scene, rect: Rect, time: f32) {
    if !shell.theme.active() || shell.tab != Tab::Home || shell.route.is_some() {
        return;
    }
    let manifest = shell.theme.manifest();
    let configured = &manifest["appBackground"];
    let page = if configured.is_object() {
        None
    } else {
        manifest["pages"].as_array().and_then(|pages| pages.iter().find(|page| {
            shell.theme.visible(page) && (page["id"] == "home" || page["replaces"].as_array()
                .is_some_and(|routes| routes.iter().any(|route| route == "home")))
        }))
    };
    let cover = shell.current.as_ref().map(|song| shell.backend.downloads.song_cover(song)).unwrap_or_default();
    let time = settings_prefs::animations_enabled(&shell.settings).then_some(time);
    layer(&shell.theme, &mut shell.images, &shell.backend, scene, rect, page.map_or(configured, |page| &page["background"]), &cover, time);
    if let Some(layers) = page.and_then(|page| page["layers"].as_array()) {
        for item in layers {
            layer(&shell.theme, &mut shell.images, &shell.backend, scene, rect, item, &cover, time);
        }
    }
}

pub(super) fn player(shell: &mut Shell, scene: &mut Scene, rect: Rect, url: &str, time: f32) {
    let player = shell.theme.player_manifest();
    if let Some(layers) = player["background"].as_array() {
        for item in layers {
            let time = settings_prefs::animations_enabled(&shell.settings).then_some(time);
            layer(&shell.theme, &mut shell.images, &shell.backend, scene, rect, item, url, time);
        }
    }
    if let Some(blocks) = player["blocks"].as_array() {
        let playing = shell.playing();
        let time = if settings_prefs::animations_enabled(&shell.settings) { time } else { 0.0 };
        visit_art_effects(&shell.theme, blocks, time, playing, shell.player.theme_audio(), false, &mut |effect| {
            scene.push_opacity(0.64);
            scene.shader_scaled(rect, size(effect, scene, rect), 0.5);
            scene.pop_opacity();
        });
    }
}

pub(super) fn decorations(shell: &mut Shell, scene: &mut Scene, rect: Rect, anim: bool) {
    fn collect<'a>(node: &'a Value, items: &mut Vec<&'a Value>) {
        if (node["type"] == "image" && !node["animate"].is_null())
            || (node["shape"] == "circle" && node["animate"]["type"] == "beat") {
            items.push(node);
        }
        if let Some(children) = node["blocks"].as_array() {
            for child in children { collect(child, items); }
        }
    }
    let player = shell.theme.player_manifest();
    let mut items = Vec::new();
    collect(player, &mut items);
    let audio = shell.player.theme_audio();
    let scale = (rect.w * 0.46 / 392.0).clamp(0.5, 1.65);
    let area = Rect::new(0.0, 46.0, rect.w * 0.5, (rect.h * 0.68 - 46.0).max(1.0));
    scene.push_clip(area, 0.0);
    for item in items.into_iter().filter(|item| shell.theme.visible(item)).take(16) {
        let height = number(&item["height"]).unwrap_or(70.0).clamp(16.0, 330.0) * scale;
        let mut pose = module_motion::Pose::default();
        if anim {
            let keys = &player["keyframes"];
            pose = module_motion::looping(&item["animate"], keys, shell.theme.time, audio);
            pose = pose.combine(module_motion::transition(&item["enter"], keys, shell.theme.time - shell.theme.opened_at));
        }
        let x = area.w * 0.5 + (number(&item["x"]).unwrap_or(0.0) + pose.x) * scale;
        let y = area.y + area.h * 0.47 + (number(&item["y"]).unwrap_or(0.0) + pose.y) * scale;
        if item["shape"] == "circle" {
            if shell.theme.setting("Ring") != Some("false") {
                let side = height * pose.scale;
                let circle = Rect::new(x - side * 0.5, y - side * 0.5, side, side);
                let tint = shell.theme.accent(Color::WHITE);
                scene.soft(circle, side * 0.5, 12.0, tint.with_alpha(0.08 + audio[0] * 0.18));
                scene.stroke(circle, side * 0.5, 2.0, tint.with_alpha(0.42 + audio[0] * 0.3));
            }
            continue;
        }
        let Some(path) = item["image"].as_str().and_then(|name| shell.theme.image_path(name)) else { continue };
        let Some((asset, aspect)) = shell.images.get_fit(&shell.backend, path, area.w, height, scene.scale()) else { continue };
        let width = number(&item["width"]).map_or(height * aspect, |w| w * scale);
        let image = Rect::new(x - width * pose.scale * 0.5, y - height * pose.scale * 0.5, width * pose.scale, height * pose.scale);
        let rotation = number(&item["rotate"]).unwrap_or(0.0).to_radians() + pose.rotation;
        scene.image_rotated(asset, image, rotation, number(&item["opacity"]).unwrap_or(1.0).clamp(0.0, 1.0) * pose.opacity);
    }
    scene.pop_clip();
}

pub(super) fn lyrics_background(shell: &mut Shell, scene: &mut Scene, rect: Rect, url: &str, time: f32, anim: bool) {
    if let Some(layers) = shell.theme.manifest()["player"]["lyricsPage"]["background"].as_array() {
        scene.push_clip(rect, 0.0);
        scene.push_opacity(0.72);
        for item in layers {
            layer(&shell.theme, &mut shell.images, &shell.backend, scene, rect, item, url, anim.then_some(time));
        }
        scene.pop_opacity();
        scene.pop_clip();
    }
}

fn visit_art_effects(theme: &Theme, blocks: &[Value], time: f32, playing: bool, audio: [f32; 4], on_title: bool, draw: &mut impl FnMut(ShaderEffect)) {
    for block in blocks {
        // A shader alongside a progress control belongs to the seek line.
        if blocks.iter().any(|sibling| sibling["type"] == "progress") && block["type"] == "shader" {
            continue;
        }
        if block["type"] == "shader" {
            let title = block["y"].is_number();
            if title != on_title {
                continue;
            }
            let enabled = theme.visible(block);
            let fallback = on_title && block["when"].as_str().and_then(|s| s.split_once('='))
                .is_some_and(|(key, _)| !blocks.iter().any(|other| other["type"] == "shader" && theme.visible(other))
                    && blocks.iter().find(|other| other["type"] == "shader") == Some(block)
                    && theme.setting(key).is_some());
            if (enabled || fallback) && (!on_title || theme.setting("TitleGlow") != Some("false")) {
                let Some(effect) = theme.effect(block) else { continue };
                let [bass, mid, treble, level] = audio;
                let effect = effect.float("time", time).float("playing", playing as u8 as f32)
                    .float("bass", bass).float("mid", mid).float("treble", treble).float("level", level);
                draw(effect);
            }
        }
        if let Some(children) = block["blocks"].as_array() {
            visit_art_effects(theme, children, time, playing, audio, on_title, draw);
        }
    }
}

pub(super) fn title_effect<'a>(shell: &Shell, ui: &Ui) -> El<'a> {
    let player = &shell.theme.manifest()["player"];
    let Some(blocks) = player["blocks"].as_array() else { return div().h(0.0) };
    if shell.theme.shaders.is_empty() {
        return div().h(0.0);
    }
    let time = if settings_prefs::animations_enabled(&shell.settings) { ui.time() } else { 0.0 };
    let mut effects = Vec::new();
    visit_art_effects(&shell.theme, blocks, time, shell.playing(), shell.player.theme_audio(), true, &mut |effect| effects.push(effect));
    paint(move |p, rect| {
        let h = 104.0_f32.min(rect.w);
        let glow = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w.min(320.0), h);
        for effect in effects {
            p.scene.shader_scaled(glow, size(effect, p.scene, glow), 0.5);
        }
    }).absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

fn layer(theme: &Theme, images: &mut crate::images::Images, backend: &crate::backend::Backend, scene: &mut Scene, rect: Rect, item: &Value, cover: &str, time: Option<f32>) {
    if !theme.visible(item) {
        return;
    }
    let kind = item["type"].as_str().unwrap_or_default().to_ascii_lowercase();
    let cover_tint = images.theme(cover).unwrap_or(Color::hex(0x23232a));
    let pose = time.map_or_else(module_motion::Pose::default, |time| {
        module_motion::looping(&item["animate"], &theme.manifest()["player"]["keyframes"], time, [0.0; 4])
    });
    let opacity = number(&item["opacity"]).unwrap_or(1.0).clamp(0.0, 1.0) * pose.opacity;
    let tint = |v: &Value| v.as_str().and_then(|v| theme.color(v, cover_tint));
    match kind.as_str() {
        "image" => {
            let path = item["image"].as_str().and_then(|path| theme.images.get(path));
            if let Some(image) = path.and_then(|p| images.get(backend, p, rect.w, rect.h, scene.scale())) {
                scene.push_clip(rect, 0.0);
                scene.push_transform(pose.scale, (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5), (pose.x, pose.y));
                scene.image(image, rect, 0.0, opacity);
                scene.pop_transform();
                scene.pop_clip();
            }
        }
        "ambient" | "coverblur" | "playingcover" | "livecover" => {
            if let Some(image) = images.soft(backend, cover) {
                scene.image(image, rect, 0.0, opacity);
            } else {
                scene.fill(rect, 0.0, cover_tint.with_alpha(opacity));
            }
        }
        "color" => {
            if let Some(color) = tint(&item["color"]) {
                scene.fill(rect, 0.0, color.with_alpha(color.a * opacity));
            }
        }
        "gradient" => {
            if let Some(stops) = item["colors"].as_array().filter(|stops| stops.len() >= 2) {
                let step = rect.h / (stops.len() - 1) as f32;
                for (index, pair) in stops.windows(2).enumerate() {
                    let y = rect.y + index as f32 * step;
                    let color = |i: usize| tint(&pair[i]).map_or(Color::TRANSPARENT, |color| color.with_alpha(color.a * opacity));
                    scene.fill(Rect::new(rect.x, y, rect.w, step), 0.0, Fill::Linear {
                        from: (rect.x + pose.x, y + pose.y), to: (rect.x + pose.x, y + step + pose.y), start: color(0), end: color(1),
                    });
                }
            }
        }
        _ => {}
    }
    if let Some(dim) = number(&item["dim"]) {
        scene.fill(rect, 0.0, Color::BLACK.with_alpha(dim.clamp(0.0, 1.0) * opacity));
    }
    if let Some(layers) = item["layers"].as_array() {
        for child in layers {
            layer(theme, images, backend, scene, rect, child, cover, time);
        }
    }
}
