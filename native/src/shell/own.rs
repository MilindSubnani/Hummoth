// your own moth: how its wings, tails, eyes and feelers grow is worked out from what you've listened to

use super::settings_prefs::{pref_bool, set_pref};
use super::{moth, Shell};
use crate::gfx::ImageId;
use crate::i18n::{tr, tr_str};
use crate::pages::local::count_label;
use crate::theme::{bold, font, TEXT, TEXT_SECONDARY};
use crate::ui::{col, id, paint, text, text_raw, El, Ui};
use crate::widgets::{heading, line};
use mochy_core::library::stats::{Span, Stats};

// before this many plays there's nothing to tell one listener from another
const HATCHES: usize = 20;
const FLIES: [&str; 2] = ["appearance", "ownMoth"];

// how a moth is built, the plain one until yours has hatched
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    // how many of its lines have grown
    pub grown: f32,
    // how wide each pair opens, and how far the back pair hangs
    pub front: f32,
    pub tail: f32,
    // every so many lines one is a stripe
    pub stripe: usize,
    // rings on the eyes, and whether the back wings have eyes too
    pub eyes: usize,
    pub back_eyes: bool,
    pub feelers: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Self { grown: 1.0, front: 0.52, tail: 0.78, stripe: 4, eyes: 4, back_eyes: false, feelers: 1.0 }
    }
}

#[derive(Default)]
pub(crate) struct OwnMoth {
    shape: Option<Shape>,
    // what's special about it and why, in words
    told: Vec<(String, String)>,
    // plays still to go before it hatches
    waiting: usize,
}

fn share(minutes: &[f64], of: impl Iterator<Item = usize>) -> f32 {
    let all: f64 = minutes.iter().sum();
    if all <= 0.0 { 0.0 } else { (of.map(|i| minutes[i]).sum::<f64>() / all) as f32 }
}

fn best_day(s: &Stats) -> usize {
    s.weekdays.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i)
}

fn grow(s: &Stats) -> Option<Shape> {
    if s.plays < HATCHES {
        return None;
    }
    let night = share(&s.hours, (21..24).chain(0..5));
    // someone who keeps finding songs has nearly as many of them as plays
    let curious = (s.songs as f32 / s.plays as f32).clamp(0.0, 1.0);
    Some(Shape {
        grown: 0.72 + 0.28 * (s.plays as f32 / 500.0).min(1.0),
        front: 0.42 + 0.2 * (s.artists as f32 / 80.0).min(1.0),
        tail: 0.62 + 0.5 * (night * 1.8).min(1.0),
        stripe: 3 + best_day(s) % 4,
        eyes: (2 + s.streak / 3).min(6),
        back_eyes: s.plays >= 300,
        feelers: 0.82 + 0.3 * curious,
    })
}

fn tell(s: &Stats, shape: &Shape) -> Vec<(String, String)> {
    const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let say = |a: &'static str, b: String| (tr_str(a).to_string(), tr(b.into()).into_owned());
    vec![
        if shape.tail > 0.84 { say("Long tails", "You listen late at night.".into()) } else { say("Short tails", "You listen while it's light.".into()) },
        if shape.front > 0.52 { say("Wide wings", format!("You've played {} artists.", s.artists)) } else { say("Narrow wings", "You stay with the artists you love.".into()) },
        if shape.feelers > 0.97 { say("Long feelers", "You keep looking for new songs.".into()) } else { say("Short feelers", "You play your favourites again and again.".into()) },
        (tr(count_label(shape.eyes, "ring on each eye", "rings on each eye").into()).into_owned(), tr(format!("Your longest streak is {}.", count_label(s.streak, "day", "days")).into()).into_owned()),
        (tr(format!("A stripe every {} lines", shape.stripe).into()).into_owned(), tr(format!("{} is your day.", tr_str(DAYS[best_day(s)])).into()).into_owned()),
    ]
}

impl Shell {
    // the numbers behind it are the ones for all time
    pub(super) fn ask_own_moth(&self) {
        self.backend.stats(Span::All, 0);
    }

    pub(super) fn grow_own_moth(&mut self, s: &Stats) {
        let shape = grow(s);
        self.own_moth = OwnMoth { shape, told: shape.map(|shape| tell(s, &shape)).unwrap_or_default(), waiting: HATCHES.saturating_sub(s.plays) };
    }

    // the moth the player flies
    pub(super) fn moth_shape(&self) -> Shape {
        self.own_moth.shape.filter(|_| pref_bool(&self.settings, &FLIES, true)).unwrap_or_default()
    }
}

// it and what made it that way, for the you page
pub(super) fn section<'a>(shell: &mut Shell, ui: &mut Ui, cover: Option<ImageId>) -> El<'a> {
    let part = col().w_full().no_shrink().child(heading("Your own moth").margin(34.0, 0.0, 4.0, 0.0));
    let Some(shape) = shell.own_moth.shape else {
        let words = tr(format!("Play {} and it hatches here. How it looks comes from what you listen to.", count_label(shell.own_moth.waiting.max(1), "more song", "more songs")).into()).into_owned();
        return part.child(text_raw(words, font(16.0, TEXT_SECONDARY)));
    };
    let mut part = part
        .child(text("Nobody else has this one. It grows as you listen.", font(16.0, TEXT_SECONDARY)))
        .child(paint(move |p, r| moth::portrait(p.scene, r, shape, cover)).w_full().h(300.0).no_shrink());
    for (name, why) in shell.own_moth.told.clone() {
        part = part.child(col().w_full().no_shrink().pad(12.0, 0.0, 12.0, 0.0).child(text_raw(name, bold(16.0, TEXT))).child(text_raw(why, font(14.5, TEXT_SECONDARY)))).child(line());
    }
    let on = pref_bool(&shell.settings, &FLIES, true);
    let (switch, flip) = super::settings::toggle_row(ui, id("own-moth-flies"), None, "Use it in the player", on);
    if flip {
        set_pref(&mut shell.settings, &FLIES, serde_json::json!(!on));
        shell.backend.update_settings(shell.settings.clone());
    }
    part.child(switch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_listeners_get_two_moths() {
        let mut night = Stats { plays: 400, songs: 60, artists: 12, streak: 14, ..Stats::default() };
        night.hours[23] = 90.0;
        night.weekdays[4] = 50.0;
        let mut day = Stats { plays: 40, songs: 38, artists: 30, streak: 1, ..Stats::default() };
        day.hours[10] = 90.0;
        let (a, b) = (grow(&night).unwrap(), grow(&day).unwrap());
        assert!(a.tail > b.tail && a.eyes > b.eyes && a.feelers < b.feelers && a.grown > b.grown && a.stripe != b.stripe);
        assert_eq!((tell(&night, &a)[0].0.as_str(), tell(&day, &b)[0].0.as_str()), ("Long tails", "Short tails"));
        assert!(grow(&Stats { plays: 3, ..Stats::default() }).is_none());
    }
}
