// the small pieces every screen shares, like button feel, icon buttons, toggle switches, sliders and text fields

use crate::gfx::{Color, Rect};
use std::borrow::Cow;
use crate::theme::{bold, font, title, ACCENT, ACCENT_INK, HOVER, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, paint, row, sub, text, Curve, El, Id, IntoText, Ui};

// buttons grow a little under the pointer and shrink a little while held
pub fn bounce(ui: &mut Ui, me: Id, hover: f32, press: f32) -> f32 {
    let target = if ui.pressed(me) {
        press
    } else if ui.hovered(me) {
        hover
    } else {
        1.0
    };
    ui.anim(sub(me, 1), target, 0.3, Curve::Ios)
}

// 0 to 1 as the pointer comes onto the box, over a quick hover fade
pub fn hover(ui: &mut Ui, me: Id) -> f32 {
    let on = ui.hovered(me);
    ui.anim(sub(me, 2), if on { 1.0 } else { 0.0 }, HOVER, Curve::Ease)
}

// a round icon button, dim at rest and white under the pointer with a faint disc behind it
pub fn icon_button<'a>(ui: &mut Ui, me: Id, name: &'static str, glyph: (f32, f32), size: f32, rest: f32) -> El<'a> {
    let h = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.88);
    row()
        .id(me)
        .size(size, size)
        .radius(size * 0.5)
        .center()
        .no_shrink()
        .bg(Color::WHITE.with_alpha(0.11 * h))
        .scale(press)
        .child(icon(name, glyph.0, Color::WHITE.with_alpha(rest + (1.0 - rest) * h)).size(glyph.0, glyph.1))
}

// a thin line right across, under a row or a heading
pub fn line<'a>() -> El<'a> {
    div().h(1.0).w_full().no_shrink().bg(LINE)
}

// the big rounded button that does the thing the page is for, or the quiet one beside it
pub fn go<'a>(ui: &mut Ui, me: Id, label: impl IntoText<'a>, main: bool) -> El<'a> {
    go_with(ui, me, None, label, main)
}

pub fn go_with<'a>(ui: &mut Ui, me: Id, glyph: Option<&'static str>, label: impl IntoText<'a>, main: bool) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.95);
    let (fill, words) = if main { (ACCENT, ACCENT_INK) } else { (LIFT.with_alpha(LIFT.a + 0.06 * lit), TEXT) };
    let mut button = row().id(me).h(54.0).px(26.0).gap(10.0).radius(27.0).center().no_shrink().bg(fill).scale(press);
    if main {
        button = button.shadow(10.0, 30.0 + 8.0 * lit, ACCENT.with_alpha(0.16 + 0.12 * lit));
    }
    button.child_opt(glyph.map(|name| icon(name, 16.0, words))).child(text(label, bold(16.0, words).lines(1)))
}

// the way back at the top of a page, its arrow lined up with the page's words
pub fn back_button<'a>(ui: &mut Ui, me: Id) -> El<'a> {
    icon_button(ui, me, "arrowLeft", (23.0, 23.0), 44.0, 1.0).margin(0.0, 0.0, 0.0, -11.0)
}

// a page's way back with what else can be done to it at the other end
pub fn page_top<'a>(ui: &mut Ui, back: Id, right: Vec<El<'a>>) -> El<'a> {
    row().h(44.0).w_full().no_shrink().margin(0.0, 0.0, 6.0, 0.0).child(back_button(ui, back)).child(div().grow(1.0)).children(right)
}

// a small heading over a group of rows
pub fn heading<'a>(label: impl IntoText<'a>) -> El<'a> {
    text(label, title(18.0, TEXT).lines(1))
}

// a field with its name over it
pub fn named<'a>(name: impl IntoText<'a>, field: El<'a>) -> El<'a> {
    col().w_full().no_shrink().margin(18.0, 0.0, 0.0, 0.0).child(text(name, font(15.0, TEXT_SECONDARY))).child(field)
}

// a word to press, with a line under it while it's the one that's on
pub fn word_button<'a>(ui: &mut Ui, me: Id, label: impl IntoText<'a>, on: bool) -> El<'a> {
    let lit = hover(ui, me);
    let t = ui.flag(sub(me, 4), on, 0.26);
    let press = bounce(ui, me, 1.0, 0.95);
    row()
        .id(me)
        .h(44.0)
        .center()
        .no_shrink()
        .scale(press)
        .child(text(label, bold(15.0, TEXT_SECONDARY.lerp(TEXT, lit.max(t))).lines(1)))
        .child(div().absolute(None, None, Some(4.0), Some(0.0)).h(2.0).w_pct(t).bg(ACCENT))
}

// one line of a list or a settings page: a glyph, words with a quieter line under them, and whatever belongs on the right, with a thin line below
pub fn list_row<'a>(ui: &mut Ui, me: Id, glyph: Option<&'static str>, name: impl IntoText<'a>, note: Option<Cow<'a, str>>, right: Option<El<'a>>) -> El<'a> {
    let lit = hover(ui, me);
    let press = bounce(ui, me, 1.0, 0.985);
    let mut words = col().grow(1.0).min_w(0.0).gap(1.0).child(text(name, bold(16.0, TEXT)));
    if let Some(note) = note {
        words = words.child(text(note, font(14.0, TEXT_SECONDARY)));
    }
    let line = row().w_full().min_h(60.0).py(11.0).gap(16.0).align_center().scale(press).child_opt(glyph.map(|g| icon(g, 23.0, ACCENT))).child(words).child_opt(right);
    div()
        .id(me)
        .w_full()
        .no_shrink()
        .flex_col()
        .child(div().absolute(Some(0.0), Some(-12.0), Some(0.0), Some(-12.0)).radius(12.0).bg(Color::WHITE.with_alpha(0.04 * lit)))
        .child(line)
        .child(crate::widgets::line())
}

// a pill switch whose thumb slides over as the song's colour fills it
pub fn toggle_switch<'a>(ui: &mut Ui, me: Id, on: bool) -> El<'a> {
    let t = ui.flag(sub(me, 10), on, 0.3);
    let thumb = |colour: Color, a: f32| div().absolute(Some(3.0), None, None, Some(3.0 + 22.0 * t)).size(24.0, 24.0).radius(12.0).bg(colour.with_alpha(a));
    div()
        .size(52.0, 30.0)
        .radius(15.0)
        .says(if on { "On" } else { "Off" })
        .no_shrink()
        .bg(Color::WHITE.with_alpha(0.22 * (1.0 - t)))
        .child(div().absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(15.0).bg(ACCENT.with_alpha(t)))
        .child(thumb(Color::WHITE, 1.0 - t))
        .child(thumb(ACCENT_INK, t))
}

// a horizontal slider that gives back its element, plus the new value while it's dragged or clicked
pub fn slider<'a>(ui: &mut Ui, me: Id, value: f32, min: f32, max: f32, step: f32) -> (El<'a>, Option<f32>) {
    let mut updated = None;
    let span = (max - min).max(1e-6);
    if ui.dragging(me) || ui.clicked(me) {
        if let (Some(r), Some((px, _))) = (ui.rect(me), ui.input.pointer) {
            let frac = ((px - (r.x + 10.0)) / (r.w - 20.0).max(1.0)).clamp(0.0, 1.0);
            let mut v = min + frac * span;
            if step > 0.0 {
                v = (v / step).round() * step;
            }
            v = v.clamp(min, max);
            if (v - value).abs() > 1e-4 {
                updated = Some(v);
            }
        }
    }
    let by = ui.nudged(me);
    if by != 0.0 {
        let v = (value + by * step.max(span / 20.0)).clamp(min, max);
        updated = ((v - value).abs() > 1e-4).then_some(v);
    }
    let shown = updated.unwrap_or(value);
    let frac = ((shown - min) / span).clamp(0.0, 1.0);
    let held = ui.dragging(me);
    let grown = ui.flag(sub(me, 12), held, 0.18).max(0.4 * hover(ui, me));
    let el = div().id(me).says(format!("{} %", (frac * 100.0).round())).w_full().h(36.0).child(
        paint(move |p, r| {
            let (from, to, y) = (r.x + 10.0, r.right() - 10.0, r.y + r.h * 0.5);
            let at = from + (to - from) * frac;
            p.scene.fill(Rect::from_edges(from, y - 1.0, to, y + 1.0), 1.0, LINE.with_alpha(0.22));
            p.scene.fill(Rect::from_edges(from, y - 1.0, at.max(from + 0.1), y + 1.0), 1.0, ACCENT);
            let knob = 10.0 + 2.5 * grown;
            let dot = Rect::new(at - knob, y - knob, knob * 2.0, knob * 2.0);
            p.scene.soft(dot.translate(0.0, 4.0), knob, 7.0, Color::BLACK.with_alpha(0.45));
            p.scene.fill(dot, knob, TEXT);
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
    );
    (el, updated)
}

#[derive(Clone, Copy)]
pub struct TextFieldOpts<'a> {
    pub placeholder: &'a str,
    pub max_len: usize,
    pub digits_only: bool,
    // shows dots in place of what's typed
    pub secret: bool,
    pub font_size: f32,
    pub height: f32,
    pub icon_size: f32,
    pub icon: Option<&'static str>,
    pub clearable: bool,
}

impl<'a> Default for TextFieldOpts<'a> {
    fn default() -> Self {
        Self {
            placeholder: "",
            max_len: 80,
            digits_only: false,
            secret: false,
            font_size: 16.0,
            height: 50.0,
            icon_size: 20.0,
            icon: None,
            clearable: false,
        }
    }
}

// a one line text field, words on a line that lights up while they're being typed
pub fn text_field<'a>(ui: &mut Ui, me: Id, value: &mut String, opts: TextFieldOpts<'_>) -> (El<'a>, bool, bool) {
    let clear_id = sub(me, 77);
    let mut cleared = false;
    if opts.clearable && ui.clicked(clear_id) {
        value.clear();
        ui.focus(me);
        cleared = true;
    }
    let (edited, submitted) = ui.edit_text(me, value, opts.max_len, opts.digits_only);
    let focused = ui.is_focused(me);
    let focus_t = ui.flag(sub(me, 11), focused, 0.18);
    let selected = ui.text_is_selected(me);
    let h = hover(ui, me);
    let caret_on = focused && ((ui.time() * 2.0) as i32 % 2 == 0);
    let content = if value.is_empty() {
        let placeholder = crate::i18n::tr(opts.placeholder.into());
        let label = if caret_on { format!("|{placeholder}") } else { placeholder.into_owned() };
        text(label, font(opts.font_size, Color::WHITE.with_alpha(0.62 + 0.14 * h)).lines(1))
    } else {
        let mut shown = if opts.secret { "•".repeat(value.chars().count()) } else { value.clone() };
        if caret_on && !selected {
            shown.push('|');
        }
        let content = text(
            shown,
            font(opts.font_size, TEXT).lines(1),
        );
        if selected {
            content.bg(Color::WHITE.with_alpha(0.24)).radius(2.0)
        } else {
            content
        }
    };
    let mut field = row()
        .id(me)
        .w_full()
        .h(opts.height)
        .no_shrink()
        .gap(14.0)
        .align_center()
        .child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE))
        .child(div().absolute(None, None, Some(0.0), Some(0.0)).h(1.5).w_pct(focus_t).bg(ACCENT));
    if let Some(ic) = opts.icon {
        field = field.child(icon(ic, opts.icon_size, TEXT_SECONDARY));
    }
    field = field.child(div().grow(1.0).min_w(0.0).child(content));
    if opts.clearable && !value.is_empty() {
        field = field.child(icon_button(ui, clear_id, "close", (12.0, 12.0), 40.0, 0.76));
    }
    (field, edited || cleared, submitted)
}

// a row of names to pick one from, with a line that slides under the picked one
pub fn filter_capsule<'a>(ui: &mut Ui, prefix: &'static str, labels: &[&'static str], active: usize) -> El<'a> {
    let strip = id(prefix);
    let at = |ui: &Ui, i: usize| ui.rect(id_at(prefix, i)).zip(ui.rect(strip)).map(|(r, s)| (r.x - s.x + ui.scroll_offset(strip), r.w));
    // the names have to have been drawn once before the line knows where to go
    let mark = at(ui, active).map(|(x, w)| {
        let (x, w) = (ui.anim(sub(strip, 21), x, 0.32, Curve::Ios), ui.anim(sub(strip, 22), w, 0.32, Curve::Ios));
        div().absolute(None, None, Some(0.0), Some(x)).size(w, 2.0).bg(ACCENT)
    });
    let found = mark.is_some();
    let mut names = row().scroll_x(strip).gap(22.0).h(46.0).w_full();
    for (i, label) in labels.iter().enumerate() {
        let me = id_at(prefix, i);
        let on = i == active;
        let lit = hover(ui, me);
        let rest = TEXT_SECONDARY.a;
        let mut name = row().id(me).h(46.0).center().no_shrink().child(text(*label, bold(15.0, TEXT.with_alpha(if on { 1.0 } else { rest + (1.0 - rest) * lit }))));
        if on && !found {
            name = name.child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(2.0).bg(ACCENT));
        }
        names = names.child(name);
    }
    div().w_full().no_shrink().child(div().absolute(None, Some(0.0), Some(0.0), Some(0.0)).h(1.0).bg(LINE)).child(names.child_opt(mark))
}
