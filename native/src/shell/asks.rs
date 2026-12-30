// the questions the dj asks before a set, what it knows from the answers, and the small ones in the middle of one

use super::{moth, Shell, Tab};
use crate::backend::LOCAL_LIKED_ID;
use crate::dj::asks::{self, Answers, Known, Source, Tonight, BRAVE, CHANGES, FRESH, GENRES, LENGTHS, MIXES, MOODS};
use crate::dj::known::{self, Taste};
use crate::gfx::Rect;
use crate::i18n::tr_str;
use crate::look::Look;
use crate::theme::{bold, font, title, ACCENT, ACCENT_INK, LIFT, LINE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, icon, id, id_at, paint, row, text, text_raw, El, Id, Ui};
use crate::widgets::{back_button, bounce, go, heading, hover, line, list_row, text_field, word_button, TextFieldOpts};
use mochy_core::youtube::models::SongItem;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Step {
    #[default]
    Mood,
    Hear,
    Fresh,
    Mix,
    Change,
    Ready,
    Knows,
}

// the ones that are asked, in order
const ASKED: [Step; 5] = [Step::Mood, Step::Hear, Step::Fresh, Step::Mix, Step::Change];

#[derive(Default)]
pub(crate) struct Asks {
    pub step: Option<Step>,
    answers: Answers,
    changes: Vec<&'static str>,
    // read once when the page opens, so nothing is read from the disk while it's drawn
    taste: Option<Taste>,
    // one answer is being changed from the summary, and goes back there
    alone: bool,
    // songs are being looked for, for these answers
    waiting: Option<Answers>,
    // more like the song with this id are being looked for
    like: Option<String>,
}

impl Asks {
    pub fn finding(&self) -> bool {
        self.waiting.is_some()
    }

    fn told(&mut self) -> &mut Taste {
        self.taste.get_or_insert_with(Taste::read)
    }

    // a set may have taught it something
    pub fn forget_read(&mut self) {
        self.taste = None;
    }
}

// what's asked in the middle of a set
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Small {
    #[default]
    Alike,
    Energy,
}

// how long one stays, how long its thanks does, and how long before the next, in seconds of the set
const STAYS: f32 = 14.0;
const THANKS: f32 = 2.6;
const EVERY: f32 = 420.0;

impl Shell {
    // the page is in the colours of the mood that was picked
    pub(super) fn asks_look(&self) -> Option<Look> {
        (self.tab == Tab::Dj && !self.full_open && !self.dj.on() && self.asks.step.is_some_and(|s| s != Step::Knows)).then(|| self.asks.answers.mood().map(|m| m.look())).flatten()
    }

    fn asks_open(&mut self) {
        // everything but the mood is likely what it was
        let last = self.asks.told().told.last.clone().unwrap_or_default();
        self.asks.answers = Answers { mood: None, typed: String::new(), ..last };
        self.asks.changes.clear();
        (self.asks.step, self.asks.alone) = (Some(Step::Mood), false);
    }

    // where the back button leads, false on the first page
    pub(super) fn asks_back(&mut self) -> bool {
        let Some(step) = self.asks.step else { return false };
        self.asks.step = match step {
            _ if self.asks.alone && step != Step::Ready => Some(Step::Ready),
            Step::Mood | Step::Knows => None,
            Step::Ready if self.asks.alone => None,
            Step::Ready => Some(if self.asks_has_last() { Step::Change } else { Step::Mix }),
            _ => ASKED.iter().position(|s| *s == step).map(|i| ASKED[i - 1]),
        };
        true
    }

    fn asks_has_last(&mut self) -> bool {
        self.asks.told().told.before.as_ref().is_some_and(|b| !b.answered)
    }

    fn asks_on(&mut self, from: Step) {
        self.asks.step = Some(match from {
            _ if self.asks.alone => Step::Ready,
            Step::Mood => Step::Hear,
            Step::Hear => Step::Fresh,
            Step::Fresh => Step::Mix,
            Step::Mix if self.asks_has_last() => Step::Change,
            _ => Step::Ready,
        });
    }

    // what was playing or lined up, and what's loved when there's nothing
    pub(super) fn dj_just_play(&mut self) {
        if self.current.is_some() || self.asks.finding() {
            self.start_dj();
        } else {
            self.asks_gather(Answers::default());
        }
    }

    fn asks_start(&mut self) {
        if self.asks.finding() {
            return;
        }
        let answers = self.asks.answers.clone();
        let changes = std::mem::take(&mut self.asks.changes);
        let taste = self.asks.told();
        changes.iter().for_each(|c| taste.change(c));
        taste.answered(&answers);
        if let Some(before) = &mut taste.told.before {
            before.answered = true;
        }
        taste.save();
        let less = if changes.contains(&"Changes were too obvious") { 0.2 } else { 0.0 };
        if answers.mix.is_some() || less > 0.0 {
            self.dj_be_brave((answers.mix.map_or(self.dj_brave(), |m| BRAVE[m.min(2)]) - less).max(0.0));
        }
        self.asks_gather(answers);
    }

    fn asks_gather(&mut self, answers: Answers) {
        let kinds = answers.looks_for(&self.asks.told().told);
        let lists = answers.hear.iter().filter(|s| !s.id.is_empty()).map(|s| s.id.clone()).collect::<Vec<_>>();
        let words = answers.hear.iter().filter(|s| s.id.is_empty()).map(|s| s.name.clone()).chain(Some(answers.typed.trim().to_string()).filter(|t| !t.is_empty())).collect::<Vec<_>>();
        self.asks.waiting = Some(answers);
        if lists.is_empty() && words.is_empty() && kinds.is_empty() {
            return self.asks_found(Vec::new(), Vec::new());
        }
        self.backend.dj_gather(lists, words, kinds);
    }

    // the songs for the answers came in, the known ones and the new ones with the kind each is
    pub(super) fn asks_found(&mut self, mut known: Vec<SongItem>, new: Vec<(String, SongItem)>) {
        let Some(answers) = self.asks.waiting.take() else { return };
        let taste = Taste::read();
        let named = !answers.heard().is_empty();
        let ahead = self.queue.len().saturating_sub(self.index + 1);
        // with nothing named, the queue that's there is what they want to hear
        let stays = !named && self.current.is_some() && ahead >= 8;
        let mut theirs: HashSet<String> = HashSet::new();
        if let Some(snap) = self.library.snapshot() {
            theirs.extend(snap.liked_songs.iter().chain(&snap.recent_songs).map(|s| s.id.clone()));
            if known.is_empty() && !named && !stays {
                known.extend(snap.liked_songs.iter().chain(&snap.recent_songs).cloned());
            }
        }
        if known.is_empty() && !named && !stays {
            known.extend(self.backend.downloads.rows().iter().filter_map(crate::downloads::offline_song));
            known.extend(self.queue.iter().cloned());
        }
        let mut seen: HashSet<String> = self.queue.iter().skip(self.index).filter(|_| stays).map(|s| s.id.clone()).collect();
        let short = |s: &SongItem| s.duration.is_none_or(|d| d <= super::dj::LONGEST_SONG);
        let liked = |s: &SongItem| taste.of(&s.id, s.artists.first().map(|a| a.name.as_str()));
        known.retain(|s| short(s) && seen.insert(s.id.clone()));
        // what's always skipped is left out, unless that leaves too little
        if known.iter().filter(|s| liked(s) > -0.5).count() >= 12 {
            known.retain(|s| liked(s) > -0.5);
        }
        let mut new: Vec<(String, SongItem)> = new.into_iter().filter(|(_, s)| short(s) && !theirs.contains(&s.id) && liked(s) > -0.5 && seen.insert(s.id.clone())).collect();
        super::playback::shuffle(&mut known);
        super::playback::shuffle(&mut new);
        if known.is_empty() && new.is_empty() && !stays {
            return self.toast("No songs found for that. Try other words, or check your connection.".into());
        }
        let tonight = Tonight { fresh: new.iter().map(|(g, s)| (s.id.clone(), g.clone())).collect(), ..Tonight::of(&answers, &taste.told) };
        // it opens with a song that's already known and as calm or wild as the night begins
        if let Some(start) = tonight.night.first() {
            let far = |s: &SongItem| known::gist(&s.id).filter(|g| g.steady()).map(|g| (g.drive - start).abs());
            if let Some(first) = known.iter().take(60).enumerate().filter_map(|(i, s)| Some((far(s)?, i))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1) {
                known.swap(0, first);
            }
        }
        let new: Vec<SongItem> = new.into_iter().map(|n| n.1).collect();
        let began = if stays {
            let rest = self.queue.split_off(self.index + 1);
            self.queue.extend(asks::woven(rest, new, tonight.share));
            self.show_dj();
            self.start_dj()
        } else {
            self.dj_with(asks::woven(known, new, tonight.share));
            self.dj.on()
        };
        if began {
            self.dj.tonight = tonight;
            self.asks.step = None;
            self.asks.forget_read();
        }
    }

    // more like one that's on, right behind what's already on its way in
    pub(super) fn asks_alike(&mut self, seed: &str, songs: Vec<SongItem>) {
        if self.asks.like.take_if(|l| l == seed).is_none() || !self.dj.on() {
            return;
        }
        let there: HashSet<String> = self.queue.iter().map(|s| s.id.clone()).collect();
        let at = (self.index + 3).min(self.queue.len());
        let more: Vec<SongItem> = songs.into_iter().filter(|s| !there.contains(&s.id) && s.duration.is_none_or(|d| d <= super::dj::LONGEST_SONG)).take(4).collect();
        self.queue.splice(at..at, more);
    }

    fn asks_small(&mut self, kind: Small, answer: usize) -> &'static str {
        let artist = self.current.as_ref().and_then(|s| s.artists.first()).map(|a| a.name.clone());
        let song = self.current.as_ref().map(|s| (s.id.clone(), s.source.is_none()));
        match (kind, answer) {
            (Small::Alike, 0) => {
                if let Some((id, online)) = song {
                    self.dj.learn(|t| t.song(&id, artist.as_deref(), 0.7));
                    if online {
                        self.asks.like = Some(id.clone());
                        self.backend.dj_alike(&id);
                    }
                }
                "More like this is on its way."
            }
            (Small::Alike, _) => {
                if let Some((id, _)) = song {
                    self.dj.learn(|t| t.song(&id, artist.as_deref(), -0.5));
                }
                self.dj_replan();
                "Got it, something else next."
            }
            (Small::Energy, 1) => "Good. It stays like this.",
            (Small::Energy, n) => {
                let by = if n == 0 { 1.0 } else { -1.0 };
                self.dj.tonight.lift = (self.dj.tonight.lift + 0.16 * by).clamp(-0.4, 0.4);
                self.dj.learn(|t| t.told.energy = (t.told.energy + 0.1 * by).clamp(-1.0, 1.0));
                self.dj_replan();
                if n == 0 { "Turning it up." } else { "Bringing it down." }
            }
        }
    }

    pub fn open_small_sample(&mut self, energy: bool) {
        self.dj.small = Some((if energy { Small::Energy } else { Small::Alike }, self.dj.played, None));
    }

    // the questions with made up answers, for snapshots
    pub fn open_asks_sample(&mut self, stage: &str) {
        self.show_dj();
        let mut taste = Taste::default();
        let hear = vec![Source { id: "a".into(), name: "Techno".into() }, Source { id: String::new(), name: "Anyma".into() }];
        let last = Answers { mood: Some(0), hear, typed: String::new(), fresh: Some(1), genres: vec!["Afro house".into(), "Punjabi".into()], mix: Some(0), length: Some(1) };
        (0..3).for_each(|_| taste.answered(&last));
        (0..4).for_each(|_| taste.tried("Afro house", true));
        ["More singing", "Songs ended too soon"].iter().for_each(|c| taste.change(c));
        taste.blends.long = 0.6;
        taste.song("x", Some("Anyma"), 1.9);
        taste.told.before = Some(asks::LastSet { at: 1_798_300_000, minutes: 72, songs: Vec::new(), answered: false });
        self.asks = Asks { taste: Some(taste), answers: last, ..Asks::default() };
        self.asks.step = match stage {
            "mood" => Some(Step::Mood),
            "hear" => Some(Step::Hear),
            "fresh" => Some(Step::Fresh),
            "mix" => Some(Step::Mix),
            "change" => Some(Step::Change),
            "ready" => Some(Step::Ready),
            "knows" => Some(Step::Knows),
            _ => None,
        };
        if let Some(n) = stage.strip_prefix("mood").and_then(|n| n.parse().ok()) {
            (self.asks.step, self.asks.answers.mood) = (Some(Step::Mood), Some(n));
        }
    }
}

// ---------- the page before a set

// what comes first on it: asking, playing, and what's remembered
pub(super) fn welcome<'a>(shell: &mut Shell, ui: &mut Ui, big: f32) -> Vec<El<'a>> {
    let (ask, play, again, knows) = (id("as-ask"), id("as-play"), id("as-again"), id("as-knows"));
    if ui.clicked(ask) {
        shell.asks_open();
    }
    if ui.clicked(play) {
        shell.dj_just_play();
    }
    let finding = shell.asks.finding();
    let told = shell.asks.told();
    let (last, things) = (told.told.last.clone(), told.knows().len());
    if ui.clicked(again) {
        if let Some(last) = last.clone() {
            shell.asks.answers = last;
            shell.asks.changes.clear();
            (shell.asks.step, shell.asks.alone) = (Some(Step::Ready), true);
        }
    }
    if ui.clicked(knows) {
        shell.asks.step = Some(Step::Knows);
    }
    let mut out = vec![
        text("Ready when you are.", title(big, TEXT)),
        text("Tell the DJ what you want first, or let it go by what it knows.", font(15.5, TEXT_SECONDARY).line_height(1.4)).margin(10.0, 0.0, 18.0, 0.0),
        row().w_full().gap(10.0).no_shrink().margin(0.0, 0.0, 10.0, 0.0).child(go(ui, ask, "Ask me first", true).grow(1.0)).child(go(ui, play, if finding { "Finding songs…" } else { "Just play" }, false).grow(1.0)),
    ];
    if let Some(last) = last {
        out.push(list_row(ui, again, Some("repeat"), "Same as last time", Some(short(&last).into()), None));
    }
    if things > 0 {
        let word = if things == 1 { tr_str("1 thing. Forget it if it's wrong.").to_string() } else { format!("{things} {}", tr_str("things. Forget any that are wrong.")) };
        out.push(list_row(ui, knows, Some("profile"), "What the DJ knows about you", Some(word.into()), None));
    }
    out
}

fn short(a: &Answers) -> String {
    let mut all: Vec<String> = a.mood().map(|m| tr_str(m.name).to_string()).into_iter().chain(a.heard().into_iter().take(2).map(String::from)).collect();
    if let Some(f) = a.fresh.filter(|f| *f > 0) {
        all.push(tr_str(if f == 1 { "a few new songs" } else { "mostly new songs" }).to_string());
    }
    if all.is_empty() { tr_str("Anything you like").to_string() } else { all.join(", ") }
}

// what was answered, as one would say it
fn said(a: &Answers) -> String {
    let and = |all: Vec<String>| all.join(&format!(" {} ", tr_str("and")));
    let mut out = String::new();
    if let Some(m) = a.mood() {
        out += &match m.name {
            "Feeling low" => tr_str("Something to lift you up.").to_string(),
            "Surprise me" => tr_str("A night full of surprises.").to_string(),
            name => format!("{} {}", tr_str(name), tr_str("mood.")),
        };
        out.push(' ');
    }
    let heard = a.heard();
    out += &if heard.is_empty() { tr_str("Music you already love").to_string() } else { and(heard.into_iter().map(String::from).collect()) };
    out += ", ";
    out += &tr_str(match a.fresh { None | Some(0) => "with only songs you know", Some(1) => "with a few new ones", _ => "with mostly new ones" });
    let kinds: Vec<String> = a.genres.iter().filter(|g| *g != asks::SURPRISE).map(|g| tr_str(g_static(g)).to_string()).collect();
    if a.fresh.is_some_and(|f| f > 0) && !kinds.is_empty() {
        out += &format!(" {} {}", tr_str("from"), and(kinds));
    }
    out.push('.');
    if let Some(m) = a.mix {
        out += &format!(" {}", tr_str(["Changes nobody notices.", "A few bold moments.", "Wild changes."][m.min(2)]));
    }
    match a.length {
        Some(0) => out += &format!(" {}", tr_str("Short songs.")),
        Some(2) => out += &format!(" {}", tr_str("Long songs.")),
        _ => {}
    }
    out
}

// one from a file may be from another version
fn g_static(name: &str) -> &'static str {
    GENRES.iter().find(|g| **g == name).copied().unwrap_or("something new")
}

// a word to pick, lit when it is
fn chip<'a>(ui: &mut Ui, me: Id, label: String, on: bool) -> El<'a> {
    let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.95));
    let t = ui.flag(crate::ui::sub(me, 4), on, 0.22);
    row().id(me).h(48.0).px(18.0).radius(24.0).center().no_shrink().scale(press).bg(LIFT.with_alpha(LIFT.a + 0.06 * lit).lerp(ACCENT, t)).child(text_raw(label, bold(15.5, TEXT.lerp(ACCENT_INK, t)).lines(1)).max_w(230.0))
}

// a few words side by side to pick one from
fn seg<'a>(ui: &mut Ui, name: &'static str, words: &[&'static str], picked: Option<usize>) -> (El<'a>, Option<usize>) {
    let mut bar = row().h(50.0).radius(25.0).pad(3.0, 3.0, 3.0, 3.0).bg(LIFT).no_shrink().self_start();
    let mut now = None;
    for (i, word) in words.iter().enumerate() {
        let me = id_at(name, i);
        if ui.clicked(me) {
            now = Some(i);
        }
        let t = ui.flag(crate::ui::sub(me, 4), picked == Some(i), 0.22);
        let lit = hover(ui, me);
        bar = bar.child(row().id(me).h(44.0).px(20.0).radius(22.0).center().no_shrink().bg(ACCENT.with_alpha(t)).child(text(*word, bold(15.5, TEXT_SECONDARY.lerp(TEXT, lit).lerp(ACCENT_INK, t)).lines(1))));
    }
    (bar, now)
}

fn toggle<T: PartialEq>(all: &mut Vec<T>, one: T) {
    match all.iter().position(|a| *a == one) {
        Some(i) => drop(all.remove(i)),
        None => all.push(one),
    }
}

// their own playlists and the artists they play most
fn sources(shell: &mut Shell) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    if let Some(snap) = shell.library.snapshot() {
        out.extend(snap.playlists.iter().chain(snap.device_playlists.iter().filter(|p| p.in_my_playlists)).take(8).map(|p| Source { id: p.id.clone(), name: p.name.clone() }));
        if !snap.liked_songs.is_empty() {
            out.push(Source { id: LOCAL_LIKED_ID.into(), name: tr_str("Liked songs").to_string() });
        }
        out.extend(snap.recap.top_artists.iter().take(6).map(|a| Source { id: String::new(), name: a.name.clone() }));
    }
    // what was picked last time stays on the page even when it isn't one of those any more
    for s in &shell.asks.answers.hear {
        if !out.contains(s) {
            out.push(s.clone());
        }
    }
    out
}

pub(super) fn page<'a>(shell: &mut Shell, ui: &mut Ui, step: Step, (tall, side, desk): (f32, f32, bool), wide: f32) -> El<'a> {
    let back = id("as-back");
    if ui.clicked(back) {
        shell.asks_back();
    }
    let now = ui.time();
    // each one comes up from a little below
    let shown = ui.memory::<Option<(Step, f32)>>(id("as-shown"));
    if shown.is_none_or(|s| s.0 != step) {
        *shown = Some((step, now));
    }
    let since = now - shown.map_or(0.0, |s| s.1);
    let come = if super::settings_prefs::animations_enabled(&shell.settings) { 1.0 - (1.0 - (since / 0.34).clamp(0.0, 1.0)).powi(3) } else { 1.0 };
    if come < 1.0 {
        ui.keep_moving();
    }

    let count = if shell.asks_has_last() { 5 } else { 4 };
    let at = ASKED.iter().position(|s| *s == step);
    let mut dots = row().grow(1.0).h_full().gap(6.0).center();
    if let Some(at) = at.filter(|_| !shell.asks.alone) {
        for i in 0..count {
            let t = ui.flag(id_at("as-dot", i), i <= at, 0.3);
            dots = dots.child(div().size(22.0, 4.0).radius(2.0).bg(LINE.lerp(ACCENT, t)));
        }
    }
    let top = row().w_full().h(44.0).no_shrink().align_center().child(back_button(ui, back)).child(dots).child(div().size(33.0, 44.0));

    let room = if desk { wide.min(760.0) } else { wide } - side * 2.0;
    let mut body = col().id(id("as-body")).w_full().grow(1.0).h(0.0).scroll_y(id_at("as-scroll", step as usize)).no_scrollbar().pad(12.0, 0.0, 14.0, 0.0).opacity(come).offset(0.0, 16.0 * (1.0 - come));
    body = body.children(match step {
        Step::Mood => mood(shell, ui, room),
        Step::Hear => hear(shell, ui),
        Step::Fresh => fresh(shell, ui),
        Step::Mix => mixes(shell, ui),
        Step::Change => changes(shell, ui),
        Step::Ready => ready(shell, ui),
        Step::Knows => knows(shell, ui),
    });

    // a lone button stays clear of the dark over the song that's on
    let mut foot = col().w_full().no_shrink().gap(4.0).pad(0.0, 0.0, if step == Step::Ready && !desk { 24.0 } else { 0.0 }, 0.0);
    let (next, skip) = (id("as-next"), id("as-skip"));
    if step == Step::Ready {
        if ui.clicked(next) {
            shell.asks_start();
        }
        foot = foot.child(go(ui, next, if shell.asks.finding() { "Finding songs…" } else { "Start the set" }, true).w_full());
    } else if step != Step::Knows {
        if ui.clicked(next) {
            ui.blur();
            shell.asks_on(step);
        }
        if ui.clicked(skip) {
            ui.blur();
            let a = &mut shell.asks.answers;
            match step {
                Step::Mood => a.mood = None,
                Step::Hear => (a.hear, a.typed) = (Vec::new(), String::new()),
                Step::Fresh => (a.fresh, a.genres) = (None, Vec::new()),
                Step::Mix => (a.mix, a.length) = (None, None),
                _ => shell.asks.changes.clear(),
            }
            shell.asks_on(step);
        }
        foot = foot.child(go(ui, next, if shell.asks.alone { "Done" } else { "Next" }, true).w_full()).child(row().w_full().justify_center().child(word_button(ui, skip, "Skip", false).px(24.0)));
    }

    let shape = shell.moth_shape();
    let moth = |h: f32| paint(move |p, r| moth::portrait(p.scene, r, shape, None)).w_full().h(h).no_shrink();
    let mut out = col().w_full().h_full().pad(if desk { 26.0 } else { 0.0 }, side, if desk { 30.0 } else { 0.0 }, side).child(top);
    // a computer has one beside it already, and a small phone has no room
    if !desk && tall > 700.0 && !matches!(step, Step::Knows | Step::Hear | Step::Fresh) {
        out = out.child(moth(128.0));
    }
    let out = out.child(body).child(foot);
    if desk { row().w_full().h_full().child(out.max_w(760.0)) } else { out }
}

fn asked<'a>(words: &'static str, note: &'static str) -> Vec<El<'a>> {
    vec![text(words, title(27.0, TEXT)), text(note, font(15.5, TEXT_SECONDARY).line_height(1.4)).margin(8.0, 0.0, 18.0, 0.0)]
}

fn mood<'a>(shell: &mut Shell, ui: &mut Ui, room: f32) -> Vec<El<'a>> {
    let mut out = asked("What's your mood right now?", if moth::song_colours(shell) { "The colours follow it." } else { "It sets how calm or wild the night is." });
    let across = if room > 520.0 { 3 } else { 2 };
    let wide = ((room - 10.0 * (across - 1) as f32) / across as f32).floor();
    let mut tiles = row().w_full().wrap().gap(10.0).no_shrink();
    for (i, m) in MOODS.iter().enumerate() {
        let me = id_at("as-mood", i);
        if ui.clicked(me) {
            shell.asks.answers.mood = Some(i);
        }
        let t = ui.flag(me, shell.asks.answers.mood == Some(i), 0.24);
        let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.97));
        tiles = tiles.child(
            col().id(me).size(wide, 88.0).radius(26.0).pad(15.0, 16.0, 13.0, 16.0).justify_between().no_shrink().scale(press).bg(LIFT.with_alpha(LIFT.a + 0.06 * lit)).stroke(2.0, ACCENT.with_alpha(t))
                .child(div().size(26.0, 26.0).radius(13.0).bg(m.look().figure))
                .child(text(m.name, bold(16.5, TEXT).lines(1))),
        );
    }
    out.push(tiles);
    out
}

fn hear<'a>(shell: &mut Shell, ui: &mut Ui) -> Vec<El<'a>> {
    let mut out = asked("What do you want to hear?", "Pick as many as you like.");
    let all = sources(shell);
    let mut chips = row().w_full().wrap().gap(9.0).no_shrink().margin(0.0, 0.0, 18.0, 0.0);
    for (i, s) in all.into_iter().enumerate() {
        let me = id_at("as-hear", i);
        let on = shell.asks.answers.hear.contains(&s);
        chips = chips.child(chip(ui, me, s.name.clone(), on));
        if ui.clicked(me) {
            toggle(&mut shell.asks.answers.hear, s);
        }
    }
    let look = TextFieldOpts { placeholder: "Or type an artist, song or style", max_len: 100, icon: Some("search"), clearable: true, ..TextFieldOpts::default() };
    let (field, _, entered) = text_field(ui, id("as-typed"), &mut shell.asks.answers.typed, look);
    if entered {
        ui.blur();
        shell.asks_on(Step::Hear);
    }
    // a phone's keyboard covers the lower half of the page
    if shell.phone && ui.has_focus() {
        out.push(field.margin(0.0, 0.0, 18.0, 0.0));
        out.push(chips);
    } else {
        out.push(chips);
        out.push(field);
    }
    out
}

fn fresh<'a>(shell: &mut Shell, ui: &mut Ui) -> Vec<El<'a>> {
    let mut out = asked("Want to explore something new?", "New songs are mixed in between ones you know.");
    let (bar, now) = seg(ui, "as-fresh", &FRESH, shell.asks.answers.fresh);
    if now.is_some() {
        shell.asks.answers.fresh = now;
    }
    out.push(bar);
    if shell.asks.answers.fresh.is_some_and(|f| f > 0) {
        let mut chips = row().w_full().wrap().gap(9.0).no_shrink().margin(18.0, 0.0, 0.0, 0.0);
        for (i, g) in GENRES.into_iter().enumerate() {
            let me = id_at("as-genre", i);
            if ui.clicked(me) {
                toggle(&mut shell.asks.answers.genres, g.to_string());
            }
            let on = shell.asks.answers.genres.iter().any(|p| p == g);
            chips = chips.child(chip(ui, me, tr_str(g).to_string(), on));
        }
        out.push(chips);
    }
    out
}

fn mixes<'a>(shell: &mut Shell, ui: &mut Ui) -> Vec<El<'a>> {
    let mut out = vec![text("How should I mix?", title(27.0, TEXT)).margin(0.0, 0.0, 16.0, 0.0)];
    for (i, (name, note)) in MIXES.into_iter().enumerate() {
        let me = id_at("as-mix", i);
        if ui.clicked(me) {
            shell.asks.answers.mix = Some(i);
        }
        let t = ui.flag(me, shell.asks.answers.mix == Some(i), 0.24);
        let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.98));
        out.push(
            col().id(me).w_full().no_shrink().gap(2.0).pad(14.0, 18.0, 15.0, 18.0).radius(24.0).margin(0.0, 0.0, 10.0, 0.0).scale(press).bg(LIFT.with_alpha(LIFT.a + 0.06 * lit)).stroke(2.0, ACCENT.with_alpha(t))
                .child(text(name, bold(16.5, TEXT)))
                .child(text(note, font(15.0, TEXT_SECONDARY))),
        );
    }
    out.push(text("How long should each song play?", font(15.5, TEXT_SECONDARY)).margin(10.0, 0.0, 10.0, 0.0));
    let (bar, now) = seg(ui, "as-length", &LENGTHS, shell.asks.answers.length);
    if now.is_some() {
        shell.asks.answers.length = now;
    }
    out.push(bar);
    out
}

fn changes<'a>(shell: &mut Shell, ui: &mut Ui) -> Vec<El<'a>> {
    let mut out = asked("What should I change from last time?", "");
    out.truncate(1);
    if let Some(b) = shell.asks.told().told.before.clone() {
        let day = chrono::DateTime::from_timestamp(b.at, 0).map(|t| t.with_timezone(&chrono::Local).format("%A").to_string()).unwrap_or_default();
        let minutes = |n: u32| if n == 1 { tr_str("1 minute").to_string() } else { format!("{n} {}", tr_str("minutes")) };
        let long = match (b.minutes / 60, b.minutes % 60) {
            (0, m) => minutes(m.max(1)),
            (h, m) => { let hours = if h == 1 { tr_str("1 hour").to_string() } else { format!("{h} {}", tr_str("hours")) }; if m == 0 { hours } else { format!("{hours} {}", minutes(m)) } }
        };
        out.push(text_raw(format!("{} {}, {long}.", tr_str("Last set:"), tr_str_day(&day)), font(15.5, TEXT_SECONDARY)).margin(8.0, 0.0, 18.0, 0.0));
    }
    let mut chips = row().w_full().wrap().gap(9.0).no_shrink();
    for (i, c) in CHANGES.into_iter().enumerate() {
        let me = id_at("as-change", i);
        if ui.clicked(me) {
            // two that say the opposite can't both be meant
            let other = match c {
                "More singing" => "Less singing",
                "Less singing" => "More singing",
                "Songs ended too soon" => "Songs were too long",
                "Songs were too long" => "Songs ended too soon",
                "More energy" => "Calmer",
                "Calmer" => "More energy",
                _ => "",
            };
            shell.asks.changes.retain(|o| *o != other);
            toggle(&mut shell.asks.changes, c);
        }
        chips = chips.child(chip(ui, me, tr_str(c).to_string(), shell.asks.changes.contains(&c)));
    }
    out.push(chips);
    out
}

fn tr_str_day(day: &str) -> String {
    crate::i18n::tr(day.to_string().into()).into_owned()
}

fn ready<'a>(shell: &mut Shell, ui: &mut Ui) -> Vec<El<'a>> {
    let mut out = vec![text_raw(said(&shell.asks.answers), title(21.0, TEXT).line_height(1.36)).margin(4.0, 0.0, 20.0, 0.0)];
    for (i, (name, step)) in [("Mood", Step::Mood), ("What to hear", Step::Hear), ("Something new", Step::Fresh), ("How to mix", Step::Mix)].into_iter().enumerate() {
        let me = id_at("as-edit", i);
        if ui.clicked(me) {
            (shell.asks.step, shell.asks.alone) = (Some(step), true);
        }
        out.push(list_row(ui, me, None, name, None, Some(text("Change", font(15.0, TEXT_SECONDARY)).no_shrink())));
    }
    out
}

fn knows<'a>(shell: &mut Shell, ui: &mut Ui) -> Vec<El<'a>> {
    let mut out = asked("What the DJ knows", "Learned from your answers, skips and fire taps. It stays on this device.");
    let all: Vec<(Known, String, &'static str)> = shell.asks.told().knows();
    if all.is_empty() {
        out.push(heading("Nothing yet."));
        out.push(text("Play a set or two, and it starts to learn what you like.", font(15.5, TEXT_SECONDARY)).margin(6.0, 0.0, 0.0, 0.0));
    }
    let mut gone = None;
    for (i, (what, name, words)) in all.into_iter().enumerate() {
        let me = id_at("as-forget", i);
        if ui.clicked(me) {
            gone = Some(what);
        }
        let said = if name.is_empty() { tr_str(words).to_string() } else { format!("{name} {}", tr_str(words)) };
        let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.95));
        let forget = row().id(me).h(44.0).px(17.0).radius(22.0).center().no_shrink().scale(press).bg(LIFT.with_alpha(LIFT.a + 0.06 * lit)).says(format!("{}: {said}", tr_str("Forget"))).child(text("Forget", bold(15.0, TEXT).lines(1)));
        out.push(row().w_full().min_h(64.0).py(10.0).gap(14.0).align_center().no_shrink().child(text_raw(said, bold(16.0, TEXT)).grow(1.0).w(0.0)).child(forget));
        out.push(line());
    }
    if let Some(what) = gone {
        let taste = shell.asks.told();
        taste.forget(&what);
        taste.save();
    }
    out
}

// ---------- in the middle of one

// the small question over the records, where it covers no button, gone by itself after a while
pub(super) fn small<'a>(shell: &mut Shell, ui: &mut Ui, page: Rect) -> Option<El<'a>> {
    let played = shell.dj.played;
    if shell.dj.small.is_none() && shell.dj.may_ask_something(shell.dj_locked()) && !ui.has_focus() {
        let kind = if shell.dj.small_turn % 2 == 0 { Small::Alike } else { Small::Energy };
        shell.dj.small_turn += 1;
        shell.dj.small = Some((kind, played, None));
        shell.dj.small_next = played + EVERY;
    }
    let (kind, at, thanks) = shell.dj.small.unwrap_or(*ui.memory::<(Small, f32, Option<&'static str>)>(id("as-small-was")));
    let on = shell.dj.small.is_some() && played - at < if thanks.is_some() { THANKS } else { STAYS };
    if !on {
        shell.dj.small = None;
    } else {
        *ui.memory(id("as-small-was")) = (kind, at, thanks);
    }
    let t = ui.flag(id("as-small"), on, 0.36);
    if t < 0.002 {
        return None;
    }
    let (words, answers): (_, &[&'static str]) = match kind {
        Small::Alike => ("More songs like this one?", &["Yes", "Something else"]),
        Small::Energy => ("How is the energy?", &["More", "Just right", "Less"]),
    };
    let mut card = col().id(id("as-small-card")).w_full().max_w(460.0).pad(17.0, 18.0, 18.0, 18.0).radius(26.0).bg(crate::theme::SURFACE).shadow(14.0, 44.0, crate::gfx::Color::BLACK.with_alpha(0.42)).opacity(t).offset(0.0, -22.0 * (1.0 - t));
    if let Some(thanks) = thanks {
        card = card.child(row().gap(10.0).align_center().child(icon("check", 20.0, ACCENT)).child(text(thanks, bold(16.5, TEXT))));
    } else {
        let close = id("as-small-close");
        if ui.clicked(close) {
            shell.dj.small = None;
        }
        card = card.child(row().w_full().align_center().margin(-8.0, -8.0, 6.0, 0.0).child(text(words, bold(17.0, TEXT)).grow(1.0).w(0.0)).child(crate::widgets::icon_button(ui, close, "close", (13.0, 13.0), 44.0, 0.76)));
        let mut picks = row().w_full().wrap().gap(9.0);
        for (i, a) in answers.iter().enumerate() {
            let me = id_at("as-small-pick", i);
            picks = picks.child(chip(ui, me, tr_str(a).to_string(), false));
            if on && ui.clicked(me) {
                let thanks = shell.asks_small(kind, i);
                shell.dj.small = Some((kind, played, Some(thanks)));
            }
        }
        card = card.child(picks);
    }
    Some(col().size(page.w, page.h).align_center().pad(0.0, 14.0, 0.0, 14.0).child(card))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    #[ignore = "needs a graphics card, and its own MOCHY_DATA_DIR"]
    fn the_answers_make_the_set() {
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shell = Shell::new(&gpu, &mut renderer, Arc::new(|| {})).unwrap();
        let song = |id: &str, secs: i64| -> SongItem { serde_json::from_value(json!({ "id": id, "title": id, "artists": [{ "name": "Asha", "id": null }], "duration": secs, "thumbnail": "" })).unwrap() };
        Taste::default().save();
        shell.show_dj();

        // a first time: no last set to ask about, and every question can be skipped and gone back over
        shell.asks_open();
        for step in [Step::Hear, Step::Fresh, Step::Mix, Step::Ready] {
            shell.asks_on(shell.asks.step.unwrap());
            assert_eq!(shell.asks.step, Some(step));
        }
        for step in [Some(Step::Mix), Some(Step::Fresh), Some(Step::Hear), Some(Step::Mood), None] {
            assert!(shell.asks_back() && shell.asks.step == step, "{:?}", shell.asks.step);
        }
        assert!(!shell.asks_back());

        shell.asks_open();
        shell.asks.answers = Answers { mood: Some(1), hear: vec![Source { id: "PLx".into(), name: "Techno".into() }], fresh: Some(1), genres: vec!["Sufi".into()], mix: Some(2), length: Some(2), ..Answers::default() };
        assert_eq!(shell.asks_look(), Some(MOODS[1].look()));
        shell.asks_start();
        assert!(shell.asks.finding() && (shell.dj_brave() - 0.9).abs() < 1e-6);
        let known = (0..30).map(|i| song(&format!("k{i}"), 200)).chain([song("mix", 7200), song("k1", 200)]).collect();
        let new = (0..20).map(|i| ("Sufi".to_string(), song(&format!("n{i}"), 200))).chain([("Sufi".to_string(), song("k2", 200))]).collect();
        shell.asks_found(known, new);
        assert!(shell.dj.on() && shell.asks.step.is_none() && shell.asks_look().is_none());
        let ids: Vec<&str> = shell.queue.iter().map(|s| s.id.as_str()).collect();
        // nothing twice, no hour of somebody else's mixing, and a quarter of the start is new
        assert!(ids.len() == 50 && ids.iter().collect::<HashSet<_>>().len() == 50 && !ids.contains(&"mix") && ids[0].starts_with('k'), "{ids:?}");
        assert_eq!(ids[..20].iter().filter(|i| i.starts_with('n')).count(), 5);
        assert!(shell.dj.tonight.fresh.len() == 20 && shell.dj_night().iter().all(|v| *v < 0.4) && shell.dj.tonight.longer == 1.0);
        // an answer that comes in late, for a set that isn't being asked about any more, changes nothing
        shell.asks_found(vec![song("late", 200)], Vec::new());
        assert_eq!(shell.queue.len(), 50);

        // in the middle of it
        let before = shell.dj.tonight.lift;
        assert_eq!(shell.asks_small(Small::Energy, 0), "Turning it up.");
        assert!(shell.dj.tonight.lift > before);
        shell.asks_small(Small::Alike, 0);
        let on = shell.current.clone().unwrap().id;
        shell.asks_alike("another", vec![song("x", 200)]);
        assert_eq!(shell.queue.len(), 50);
        shell.asks_alike(&on, (0..9).map(|i| song(&format!("a{i}"), 200)).collect());
        assert!(shell.queue.len() == 54 && shell.queue[shell.index + 3].id == "a0");
        // drawing the night by hand takes over from the mood
        shell.dj_set("night", json!(vec![0.9; 13]));
        assert!(shell.dj_night().iter().all(|v| (*v - 0.9).abs() < 1e-6));

        shell.stop_dj();
        let taste = Taste::read();
        assert!(taste.told.sets == 1 && taste.told.last.as_ref().is_some_and(|l| l.hear.len() == 1) && taste.told.energy > 0.0);
        assert!(shell.dj.tonight.fresh.is_empty());
        // nothing found says so and leaves everything as it was
        shell.asks_open();
        shell.asks.answers.typed = "qqqq".into();
        shell.asks.waiting = Some(shell.asks.answers.clone());
        shell.asks_found(Vec::new(), Vec::new());
        assert!(!shell.dj.on() && !shell.asks.finding() && shell.asks.step.is_some());
    }
}
