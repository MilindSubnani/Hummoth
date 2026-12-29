// three settings pages: easier to use, data and battery, and reporting a problem

use super::settings::{card_group, choice_row, page_title, section_title, slider_row};
use super::settings_prefs::{animations_enabled, data_mode, follows, pref_bool, set_pref, text_size, DataMode};
use super::Shell;
use crate::backend::format_bytes;
use crate::device;
use crate::theme::{font, title, ACCENT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, id, id_at, paint, row, text, text_raw, El, Ui};
use crate::widgets::{go, list_row, text_field, toggle_switch, word_button, TextFieldOpts};
use serde_json::json;

const WENT_WRONG: [&str; 6] = ["The song stopped", "A bad mix", "Something froze", "A button did nothing", "It looks wrong", "Something else"];
// how far back a report looks
const REPORT_SECS: i64 = 600;

#[derive(Default)]
pub(crate) struct Report {
    what: usize,
    words: String,
}

fn switch<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool, me: &str, name: &'static str, note: &'static str, at: &[&str], default: bool) -> El<'a> {
    let me = id(me);
    let mut on = pref_bool(&shell.settings, at, default);
    if ui.clicked(me) {
        on = !on;
        set_pref(&mut shell.settings, at, json!(on));
        *dirty = true;
    }
    let toggle = toggle_switch(ui, me, on);
    list_row(ui, me, None, name, (!note.is_empty()).then(|| crate::i18n::tr_str(note).into()), Some(toggle))
}

pub(super) fn easier<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let size = text_size(&shell.settings);
    // it's set on letting go, since the slider itself grows with the text
    let me = id("ez-size");
    let shown = shell.settings_ui.text_size.unwrap_or(size);
    let (slider, moved) = slider_row(ui, me, "Text size", format!("{} %", (shown * 100.0).round()), shown, 0.9, 1.45, 0.05);
    if moved.is_some() {
        shell.settings_ui.text_size = moved;
    }
    if let Some(size) = shell.settings_ui.text_size.filter(|_| !ui.dragging(me)) {
        shell.settings_ui.text_size = None;
        set_pref(&mut shell.settings, &["appearance", "textSize"], json!(size));
        set_pref(&mut shell.settings, &["appearance", "followTextSize"], json!(false));
        *dirty = true;
    }
    let own = if shell.phone { "Use my phone's text size" } else { "Use my computer's text size" };
    let mut group = card_group().child(slider);
    group = group.child(switch(shell, ui, dirty, "ez-follow", own, "", &["appearance", "followTextSize"], true));
    let calm = if follows(&shell.settings, "followCalm") && device::said().calm { "On, because your device asks for it" } else { "Follows Reduce Motion on your device" };
    group = group.child(switch(shell, ui, dirty, "ez-calm", "Less movement", calm, &["appearance", "followCalm"], true));
    group = group.child(switch(shell, ui, dirty, "ez-taps", "Taps instead of holding", "Tap once to build up, again to drop", &["behavior", "taps"], false));
    #[cfg(target_os = "ios")]
    {
        group = group.child(switch(shell, ui, dirty, "bh-haptics", "Vibrate on taps", "", &["behavior", "haptics"], true));
    }
    let reads = if cfg!(target_os = "ios") { "Works with VoiceOver, which you turn on in your phone's settings." } else { "Works with Narrator and other screen readers." };
    let mut about = col().w_full().no_shrink().gap(10.0).child(text(reads, font(15.5, TEXT_SECONDARY).line_height(1.4)));
    if !shell.phone {
        about = about.child(text("Tab moves to the next thing on screen, Shift and Tab goes back, Enter presses it, and the arrows move sliders.", font(15.5, TEXT_SECONDARY).line_height(1.4)));
    }
    col().w_full().child(page_title("Easier to use")).child(group).child(section_title(if shell.phone { "Read aloud" } else { "Keyboard and reading aloud" })).child(about)
}

pub(super) fn data<'a>(shell: &mut Shell, ui: &mut Ui, dirty: &mut bool) -> El<'a> {
    let mode = data_mode(&shell.settings);
    let modes = [DataMode::Best, DataMode::Balanced, DataMode::Saver];
    let now = modes.iter().position(|m| *m == mode);
    let note = match mode {
        DataMode::Best => "Best sound and the sharpest moving covers, everywhere.",
        DataMode::Balanced => "Best sound on Wi-Fi, lighter sound and still covers on mobile data.",
        DataMode::Saver => "Light sound, still covers and calmer drawing, everywhere.",
    };
    let (modes_row, picked) = choice_row(ui, "dt-mode", "How much to use", Some(note), &["Best", "Balanced", "Saver"], now);
    if let Some(i) = picked {
        set_pref(&mut shell.settings, &["behavior", "dataMode"], json!(["best", "balanced", "saver"][i]));
        // the name this went by before, which a linked phone still follows
        set_pref(&mut shell.settings, &["behavior", "dataSaver"], json!(i == 2));
        *dirty = true;
    }
    let week = shell.ledger.week();
    // a computer rarely pays by the megabyte, so there it's everything that counts
    let mobile = shell.phone;
    let of = |d: [u64; 2]| if mobile { d[1] } else { d[0] + d[1] };
    let today = of(week[6].1);
    let most = week.iter().map(|d| d.1[0] + d.1[1]).max().unwrap_or(0).max(1) as f32;
    let mut bars = row().w_full().h(150.0).no_shrink().gap(9.0).margin(18.0, 0.0, 18.0, 0.0);
    for (i, (name, d)) in week.iter().enumerate() {
        let all = (d[0] + d[1]) as f32 / most;
        let dear = d[1] as f32 / most;
        let words = format!("{}, {}", crate::i18n::tr(name.clone().into()), format_bytes(d[0] + d[1]));
        bars = bars.child(
            col().grow(1.0).w(0.0).h_full().gap(6.0)
                .child(paint(move |p, r| {
                    let colours = if i == 6 { (ACCENT.with_alpha(0.45), ACCENT) } else { (TEXT.with_alpha(0.16), TEXT.with_alpha(0.42)) };
                    let tall = |k: f32| (r.h * k).max(3.0);
                    p.scene.fill(crate::gfx::Rect::from_edges(r.x, r.bottom() - tall(all), r.right(), r.bottom()), 4.0, colours.0);
                    if dear > 0.0 {
                        p.scene.fill(crate::gfx::Rect::from_edges(r.x, r.bottom() - tall(dear), r.right(), r.bottom()), 4.0, colours.1);
                    }
                }).says(words).w_full().grow(1.0).h(0.0))
                .child(row().w_full().justify_center().child(text(name.clone(), font(14.0, TEXT_SECONDARY).lines(1)))),
        );
    }
    let what = if mobile { "of mobile data today" } else { "of internet today" };
    let brighter = mobile.then(|| text("The brighter part of each bar is mobile data, the rest is Wi-Fi.", font(14.0, TEXT_SECONDARY).line_height(1.4)).margin(0.0, 0.0, 10.0, 0.0));

    if ui.clicked(id("dt-kept")) {
        shell.backend.clear_kept();
        shell.storage.kept_bytes = 0;
        shell.toast("Kept songs cleared.".into());
    }
    let kept = text_raw(format!("{} / 1 GB", format_bytes(shell.storage.kept_bytes)), font(15.5, TEXT_SECONDARY).lines(1)).no_shrink();
    let kept = list_row(ui, id("dt-kept"), None, "Songs kept on this device", Some(crate::i18n::tr_str("A song you've played costs no internet the next time. Tap to clear them.").into()), Some(kept));
    let saving = if cfg!(target_os = "ios") { "Follow Low Power Mode" } else { "Follow battery saver" };
    let follow = switch(shell, ui, dirty, "dt-follow", saving, "Still covers and calmer drawing whenever your battery is being saved", &["behavior", "followLowPower"], true);
    let moving = switch(shell, ui, dirty, "dt-covers", "Moving covers", "", &["nowPlaying", "animatedCovers"], true);
    col()
        .w_full()
        .child(page_title("Data and battery"))
        .child(text_raw(format_bytes(today), title(46.0, TEXT)))
        .child(text(what, font(16.0, TEXT_SECONDARY)))
        .child(bars)
        .child_opt(brighter)
        .child(card_group().child(modes_row).child(kept).child(follow).child(moving))
}

pub(super) fn report<'a>(shell: &mut Shell, ui: &mut Ui) -> El<'a> {
    let mut chips = row().wrap().w_full().gap(20.0).margin(0.0, 0.0, 12.0, 0.0);
    for (i, what) in WENT_WRONG.iter().enumerate() {
        let me = id_at("rp-what", i);
        if ui.clicked(me) {
            shell.report.what = i;
        }
        chips = chips.child(word_button(ui, me, *what, shell.report.what == i));
    }
    let look = TextFieldOpts { placeholder: "Add a few words, if you like", max_len: 400, clearable: true, ..TextFieldOpts::default() };
    let (field, _, _) = text_field(ui, id("rp-words"), &mut shell.report.words, look);
    if ui.clicked(id("rp-save")) {
        let words = shell.write_report();
        shell.backend.save_report(words);
        shell.report = Report::default();
    }
    col()
        .w_full()
        .child(page_title("What went wrong?"))
        .child(chips)
        .child(field)
        .child(text("Saved with it: the last ten minutes of what the app did, the songs that were on, and your app version. No passwords, and nothing is sent anywhere. You decide who gets the file.", font(15.5, TEXT_SECONDARY).line_height(1.45)).margin(18.0, 0.0, 22.0, 0.0))
        .child(row().child(go(ui, id("rp-save"), "Save the report", true)))
}

impl Shell {
    fn write_report(&self) -> String {
        let song = |i: usize| self.queue.get(i).map(|s| format!("{} by {} ({})", s.title, s.artist_names(), s.id));
        let now = self.current.as_ref().map(|s| format!("{} by {} ({}), {:.1} s in", s.title, s.artist_names(), s.id, self.player.position()));
        let said = device::said();
        let mut out = format!(
            "Hummoth {} on {}, {}\nWhat: {}\nWords: {}\nPlaying: {}\nNext: {}\nDJ: {}\nDevice: {said:?}\nData: {:?}, motion {}\n\n",
            super::update::VERSION,
            std::env::consts::OS,
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            WENT_WRONG[self.report.what],
            self.report.words.trim(),
            now.unwrap_or_else(|| "nothing".into()),
            song(self.index + 1).unwrap_or_else(|| "nothing".into()),
            if self.dj.on() { "on" } else { "off" },
            data_mode(&self.settings),
            animations_enabled(&self.settings),
        );
        out.push_str(&crate::diag::since(REPORT_SECS));
        out
    }

    // where the song is, for a screen reader, in steps of five seconds so it isn't told something new every moment
    pub(super) fn how_far(&self) -> String {
        let clock = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
        format!("{}, {} / {}", crate::i18n::tr_str("Place in the song"), clock((self.position() / 5.0).floor() * 5.0), clock(self.duration()))
    }

    // how busily the screen may be drawn while nobody touches it: 30, 60 or as often as it can
    pub fn pace(&self) -> u32 {
        match data_mode(&self.settings) {
            _ if super::settings_prefs::drawing_less(&self.settings) => 30,
            DataMode::Best => 120,
            _ => 60,
        }
    }

    // how much bigger everything is drawn, which a narrow screen only has so much room for
    pub fn zoom(&self, width: f32) -> f32 {
        text_size(&self.settings).min(if self.phone { width / 300.0 } else { width / 640.0 }).max(0.9)
    }
}
