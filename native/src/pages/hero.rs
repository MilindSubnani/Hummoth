// what home puts first: one pick at a time as a big round cover, turned by hand, by a swipe or by itself

use super::shelves::Frame;
use super::Covers;
use crate::gfx::{Fill, ImageId, Rect};
use crate::shell::moth;
use crate::theme::{bold, font, title, ACCENT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, image, paint, row, text, text_raw, Curve, El, Ui};
use crate::widgets::{go_with, hover};
use mochy_core::youtube::models::{FeedSection, HomePage, SongItem, YTItem};
use std::collections::HashSet;

// how big the cover is, right across
const ART: f32 = 290.0;

// slide timing
const SLIDE_SECS: f32 = 0.42;
const AUTO_TURN_SECS: f32 = 5.5;
const GACHA_AUTO_TURN_SECS: f32 = 11.0;

// horizontal swipe threshold, silence needed to end momentum and minimum gap between turns
const SWIPE_THRESHOLD: f32 = 46.0;
const SWIPE_QUIET_SECS: f32 = 0.28;
const SWIPE_COOLDOWN_SECS: f32 = 0.45;

#[derive(Clone)]
pub enum HeroAction {
    None,
    Play(SongItem),
    TogglePlay,
    Open(super::Opened),
}

#[derive(Clone)]
struct HeroCard {
    id: String,
    kind: CardKind,
    title: String,
    reason: String,
    subject: Option<String>,
    label_cover: Option<String>,
    round_label_cover: bool,
    thumbnail: Option<String>,
    song: Option<SongItem>,
    // the album or playlist the card's view button opens
    open: Option<super::Opened>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardKind {
    Greeting,
    Gacha,
    Regular,
}

struct Slide {
    forward: bool,
    started: f32,
}

#[derive(Clone, Copy)]
enum GachaPhase {
    Idle,
    Rolling { start: f32, landing: f32, winner: usize, started: f32, duration: f32 },
    Landed { started: f32 },
}

struct Gacha {
    candidates: Vec<SongItem>,
    reel: f32,
    phase: GachaPhase,
    result: Option<SongItem>,
    speed: f32,
    kick: f32,
    burst: f32,
    pop: f32,
    last_slot: i32,
    last_time: f32,
    rng: u64,
}

impl Default for Gacha {
    fn default() -> Self {
        Self {
            candidates: Vec::new(),
            reel: 0.0,
            phase: GachaPhase::Idle,
            result: None,
            speed: 0.0,
            kick: 0.0,
            burst: 0.0,
            pop: 1.0,
            last_slot: 0,
            last_time: 0.0,
            rng: 0x9e37_79b9_7f4a_7c15,
        }
    }
}

impl Gacha {
    fn next_f32(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.rng >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn ensure_candidates(&mut self, pool: &[SongItem]) {
        if matches!(self.phase, GachaPhase::Rolling { .. }) {
            return;
        }
        if !self.candidates.is_empty() && (self.candidates.len() >= 10 || pool.len() <= self.candidates.len()) {
            return;
        }
        let mut copy = pool.to_vec();
        for i in (1..copy.len()).rev() {
            let j = (self.next_f32() * (i + 1) as f32) as usize % (i + 1);
            copy.swap(i, j);
        }
        copy.truncate(10);
        self.candidates = copy;
    }

    fn start_roll(&mut self, pool: &[SongItem], now: f32) -> Option<SongItem> {
        if matches!(self.phase, GachaPhase::Rolling { .. }) {
            return None;
        }
        self.rng ^= (now.to_bits() as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        self.ensure_candidates(pool);
        if self.candidates.len() < 2 {
            return pool.first().cloned();
        }
        let count = self.candidates.len();
        let winner = (self.next_f32() * count as f32) as usize % count;
        let duration = 3.2 + self.next_f32() * 2.2;
        let start = self.reel.round();
        let spins = (count * (2 + (duration / 2.5) as usize)) as f32;
        let rem = ((winner as i32 - (start as i32 + spins as i32)).rem_euclid(count as i32)) as f32;
        let landing = start + spins + rem;
        self.phase = GachaPhase::Rolling { start, landing, winner, started: now, duration };
        self.last_slot = start as i32;
        self.last_time = now;
        self.burst = 0.0;
        self.pop = 1.0;
        None
    }

    // advances the spin or win pop, giving back the winning song once on the frame it lands
    fn tick(&mut self, now: f32) -> Option<SongItem> {
        let dt = (now - self.last_time).clamp(0.001, 0.05);
        self.last_time = now;
        match self.phase {
            GachaPhase::Idle => {
                self.speed = 0.0;
                self.kick = 0.0;
                self.burst = 0.0;
                self.pop = 1.0;
                None
            }
            GachaPhase::Rolling { start, landing, winner, started, duration } => {
                let t = ((now - started) / duration).clamp(0.0, 1.0);
                let prev = self.reel;
                self.reel = start + (landing - start) * gacha_ease(t);
                let inst_speed = (self.reel - prev).abs() / dt;
                self.speed += (inst_speed - self.speed) * (1.0 - (-dt / 0.12).exp());
                let slot = self.reel.round() as i32;
                if slot != self.last_slot {
                    self.last_slot = slot;
                    self.kick = 1.0;
                } else {
                    self.kick *= (-dt / 0.08).exp();
                }
                if t >= 1.0 {
                    self.reel = landing;
                    self.speed = 0.0;
                    self.kick = 0.0;
                    let won = self.candidates.get(winner).cloned();
                    self.result = won.clone();
                    self.phase = GachaPhase::Landed { started: now };
                    return won;
                }
                None
            }
            GachaPhase::Landed { started } => {
                let bt = ((now - started) / 1.1).clamp(0.0, 1.0);
                if bt < 1.0 {
                    self.burst = bt;
                    self.pop = if bt < 0.14 {
                        1.0 + (bt / 0.14) * 0.1
                    } else {
                        let d = bt - 0.14;
                        1.0 + 0.1 * (-d * 6.0).exp() * (d * 18.0).cos()
                    };
                } else {
                    self.burst = 0.0;
                    self.pop = 1.0;
                }
                None
            }
        }
    }

    fn rolling(&self) -> bool {
        matches!(self.phase, GachaPhase::Rolling { .. })
    }
}

pub struct Hero {
    pub greeting: String,
    cards: Vec<HeroCard>,
    pool: Vec<SongItem>,
    index: usize,
    shown_id: Option<String>,
    slide: Option<Slide>,
    last_turn: f32,
    swipe_travel: f32,
    last_swipe: f32,
    last_swipe_fire: f32,
    swipe_spent: bool,
    swipe_dir: f32,
    gacha: Gacha,
    // tracks what the cards were last built from so we only rebuild when the feed or current song changes
    built_signature: u64,
}

impl Hero {
    pub fn new(greeting: String) -> Self {
        Self {
            greeting,
            cards: Vec::new(),
            pool: Vec::new(),
            index: 0,
            shown_id: None,
            slide: None,
            last_turn: 0.0,
            swipe_travel: 0.0,
            last_swipe: -10.0,
            last_swipe_fire: -10.0,
            swipe_spent: false,
            swipe_dir: 0.0,
            gacha: Gacha::default(),
            built_signature: 0,
        }
    }

    pub fn set_greeting(&mut self, greeting: String) {
        if self.greeting != greeting {
            self.greeting = greeting;
            self.built_signature = 0;
        }
    }

    // its own tall part under the greeting
    pub const STAGE: f32 = 300.0;

    // rebuilds the carousel cards whenever the home feed, your listening or the currently playing song changes
    pub fn sync(&mut self, page: Option<&HomePage>, current: Option<&SongItem>, personal: Personal<'_>, now: f32) {
        let sig = signature(page, current, personal);
        if sig == self.built_signature && !self.cards.is_empty() {
            return;
        }
        self.built_signature = sig;
        // the gacha spins your own recent and liked songs once there are enough, youtube's home only before that
        self.pool = if personal.gacha.len() >= 4 { personal.gacha.to_vec() } else { extract_pool(page) };
        self.gacha.ensure_candidates(&self.pool);
        self.cards = build_cards(&self.greeting, page, current, personal, &self.pool);
        if let Some(id) = &self.shown_id {
            if let Some(pos) = self.cards.iter().position(|c| &c.id == id) {
                self.index = pos;
            } else {
                self.index = self.index.min(self.cards.len().saturating_sub(1));
            }
        } else {
            self.index = 0;
        }
        self.shown_id = self.cards.get(self.index).map(|c| c.id.clone());
        self.slide = None;
        self.last_turn = now;
    }

    // advances animations, handles dot clicks, cta clicks, trackpad swipes, and auto-turn
    pub fn update(&mut self, ui: &Ui, current: Option<&SongItem>, playing: bool, scroll_p: f32, now: f32) -> HeroAction {
        let mut action = HeroAction::None;
        if let Some(won) = self.gacha.tick(now) {
            action = HeroAction::Play(won);
        }

        if let Some(s) = &self.slide {
            if now - s.started >= SLIDE_SECS {
                self.slide = None;
                self.last_turn = now;
            }
        }

        // pager dot clicks
        for i in 0..self.cards.len() {
            if ui.clicked(id_at("hero-dot", i)) {
                self.go_to(i, now);
            }
        }

        // cta pill or gacha reel click
        let current_card = self.cards.get(self.index).cloned();
        if ui.clicked(id("hero-cta")) || (current_card.as_ref().is_some_and(|c| c.kind == CardKind::Gacha) && ui.clicked(id("hero-gacha-reel"))) {
            if let Some(card) = current_card {
                match card.kind {
                    CardKind::Gacha => {
                        if let Some(fallback) = self.gacha.start_roll(&self.pool, now) {
                            action = HeroAction::Play(fallback);
                        }
                        self.last_turn = now;
                    }
                    CardKind::Greeting | CardKind::Regular => {
                        if let Some(opened) = card.open.clone().filter(|_| card.song.is_none()) {
                            action = HeroAction::Open(opened);
                        } else if let Some(song) = card.song {
                            if current.is_some_and(|c| c.id == song.id) {
                                let _ = playing;
                                action = HeroAction::TogglePlay;
                            } else {
                                action = HeroAction::Play(song);
                            }
                        }
                    }
                }
            }
        }

        if ui.clicked(id("hero-quick-gacha")) {
            if let Some(gacha_idx) = self.cards.iter().position(|c| c.kind == CardKind::Gacha) {
                self.go_to(gacha_idx, now);
                if let Some(fallback) = self.gacha.start_roll(&self.pool, now) {
                    action = HeroAction::Play(fallback);
                }
                self.last_turn = now;
            }
        }

        // one card per swipe gesture so trackpad momentum never double turns the hero
        let over_hero = ui.pointer_in(id("home-hero"));
        self.handle_swipe(over_hero, ui.input.raw_scroll_x(), ui.input.raw_scroll_y(), now);

        // auto-advance when idle, unhovered, and near the top of the page
        let gacha_busy = self.cards.get(self.index).is_some_and(|c| c.kind == CardKind::Gacha && !matches!(self.gacha.phase, GachaPhase::Idle));
        if self.cards.len() > 1 && self.slide.is_none() && !over_hero && scroll_p <= 0.08 && !gacha_busy {
            let delay = if self.cards.get(self.index).is_some_and(|c| c.kind == CardKind::Gacha) { GACHA_AUTO_TURN_SECS } else { AUTO_TURN_SECS };
            if now - self.last_turn >= delay {
                self.step(1, now);
            }
        } else if over_hero {
            self.last_turn = now;
        }

        action
    }

    // latches after firing so trackpad momentum tails never fire a second card turn
    fn handle_swipe(&mut self, over_hero: bool, dx: f32, dy: f32, now: f32) {
        let horiz = dx.abs() > 0.1 && dx.abs() >= dy.abs();
        if !over_hero || !horiz {
            if now - self.last_swipe > SWIPE_QUIET_SECS {
                self.swipe_travel = 0.0;
                self.swipe_spent = false;
            }
            return;
        }
        if self.swipe_spent {
            let reversed = dx.signum() != self.swipe_dir && dx.abs() >= 14.0 && now - self.last_swipe_fire >= SWIPE_COOLDOWN_SECS;
            if reversed {
                self.swipe_spent = false;
                self.swipe_travel = 0.0;
            } else {
                self.last_swipe = now;
                self.swipe_travel = 0.0;
                return;
            }
        }
        if now - self.last_swipe > SWIPE_QUIET_SECS || (self.swipe_travel != 0.0 && dx.signum() != self.swipe_travel.signum()) {
            self.swipe_travel = 0.0;
        }
        self.last_swipe = now;
        if now - self.last_swipe_fire < SWIPE_COOLDOWN_SECS || dx.abs() < 1.5 {
            return;
        }
        self.swipe_travel += dx;
        if self.swipe_travel.abs() >= SWIPE_THRESHOLD {
            let step = if self.swipe_travel > 0.0 { 1 } else { -1 };
            self.swipe_dir = step as f32;
            self.swipe_spent = true;
            self.swipe_travel = 0.0;
            self.last_swipe_fire = now;
            self.step(step, now);
        }
    }

    pub fn step(&mut self, delta: isize, now: f32) {
        let count = self.cards.len();
        if count <= 1 || (self.cards.get(self.index).is_some_and(|c| c.kind == CardKind::Gacha) && self.gacha.rolling()) {
            return;
        }
        let to = ((self.index as isize + delta).rem_euclid(count as isize)) as usize;
        self.transition(to, delta > 0, now);
    }

    pub fn go_to(&mut self, to: usize, now: f32) {
        let count = self.cards.len();
        if count <= 1 || to >= count || to == self.index {
            return;
        }
        if self.cards.get(self.index).is_some_and(|c| c.kind == CardKind::Gacha) && self.gacha.rolling() {
            return;
        }
        self.transition(to, to > self.index, now);
    }

    fn transition(&mut self, to: usize, forward: bool, now: f32) {
        self.index = to;
        self.shown_id = self.cards.get(to).map(|c| c.id.clone());
        self.slide = Some(Slide { forward, started: now });
        self.last_turn = now;
    }

    // the cover url currently featured by the hero, useful for tinting the ambient wash
    // true while the hero itself is continuously animating (a slide or an active gacha spin)
    pub fn is_animating(&self, scroll_y: f32) -> bool {
        let p = (scroll_y / Self::STAGE).clamp(0.0, 1.0);
        if p >= 0.99 {
            return false;
        }
        if self.slide.is_some() {
            return true;
        }
        self.cards.get(self.index).is_some_and(|c| c.kind == CardKind::Gacha) && (self.gacha.rolling() || self.gacha.burst > 0.0)
    }

    // seconds until the hero wants to auto-advance to the next card, when idle near the top
    pub fn next_auto_turn(&self, scroll_y: f32, now: f32) -> Option<f32> {
        let p = (scroll_y / Self::STAGE).clamp(0.0, 1.0);
        if self.cards.len() <= 1 || self.slide.is_some() || p > 0.08 {
            return None;
        }
        let is_gacha = self.cards.get(self.index).is_some_and(|c| c.kind == CardKind::Gacha);
        if is_gacha && !matches!(self.gacha.phase, GachaPhase::Idle) {
            return None;
        }
        let delay = if is_gacha { GACHA_AUTO_TURN_SECS } else { AUTO_TURN_SECS };
        Some((self.last_turn + delay - now).max(0.0))
    }

    // the cover as a big record running off the page's edge, with its name and what it does over its other side
    #[allow(clippy::too_many_arguments)]
    pub fn view<'a>(&self, ui: &mut Ui, covers: &mut Covers<'_>, frame: &Frame, scroll_y: f32, current: Option<&SongItem>, playing: bool, time: f32) -> El<'a> {
        let place = div().sensor(id("home-hero")).w_full().h(Self::STAGE).no_shrink();
        if scroll_y >= Self::STAGE + 120.0 {
            return place;
        }
        // the covers either side are fetched early, so a turn never shows an empty record
        for step in [1, self.cards.len().saturating_sub(1)] {
            let next = self.cards.get((self.index + step) % self.cards.len().max(1));
            if let Some(url) = next.and_then(|c| c.thumbnail.as_deref()) {
                covers.get(url, ART, ART);
            }
        }
        let Some(card) = self.cards.get(self.index) else { return place };
        let (forward, u) = self.slide.as_ref().map_or((true, 1.0), |s| (s.forward, hero_ease(((time - s.started) / SLIDE_SECS).clamp(0.0, 1.0))));
        let away = (if forward { 1.0 } else { -1.0 }) * (1.0 - u);

        let gacha = card.kind == CardKind::Gacha;
        let rolling = gacha && self.gacha.rolling();
        let reel: Vec<(Option<ImageId>, f32)> = if gacha {
            let count = self.gacha.candidates.len();
            self.gacha.candidates.iter().enumerate().map(|(i, song)| (covers.get(&song.thumbnail, ART, ART), reel_distance(i, self.gacha.reel, count))).filter(|(_, d)| d.abs() < 1.2).collect()
        } else {
            vec![(card.thumbnail.as_deref().and_then(|url| covers.get(url, ART, ART)), 0.0)]
        };
        let wide = frame.width >= 600.0;
        let r = ART * 0.5;
        let x = if wide { frame.width - frame.gutter - 10.0 - r } else { frame.width + 74.0 - r };
        let pop = if self.gacha.burst > 0.0 { self.gacha.pop } else { 1.0 };
        let record = paint(move |p, area| {
            for (picture, d) in &reel {
                let center = (area.x + x + 90.0 * away, area.y + r + 4.0 + d * ART * 1.1);
                p.scene.push_opacity(u * (1.2 - d.abs()).clamp(0.0, 1.0));
                moth::disc(p.scene, &[picture.map(|tex| (tex, 1.0))], center, r * if d.abs() < 0.5 { pop } else { 1.0 }, 0.5 * away);
                p.scene.pop_opacity();
            }
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0));

        let won = self.gacha.result.as_ref().filter(|_| gacha && !rolling);
        let song = if gacha { won } else { card.song.as_ref() };
        let is_playing = playing && song.is_some_and(|s| current.is_some_and(|c| c.id == s.id));
        let (name, under) = match song {
            Some(song) => (song.title.clone(), song.artist_names()),
            None if gacha => (crate::i18n::tr_str("Random plays").to_string(), String::new()),
            None if card.kind == CardKind::Greeting => (card.subject.clone().unwrap_or_default(), String::new()),
            None => (card.title.clone(), String::new()),
        };
        let reason = if is_playing { "Now playing".to_string() } else if won.is_some() { "You got".to_string() } else { card.reason.clone() };
        // what the pick grew from, a song or an artist of yours
        let seed = card.subject.clone().filter(|_| card.kind == CardKind::Regular && !is_playing);
        let seed_cover = card.label_cover.as_deref().filter(|_| seed.is_some()).and_then(|url| covers.get(url, 20.0, 20.0));
        let why = row().gap(7.0).min_w(0.0)
            .child(text(crate::i18n::tr(reason.into()), font(14.5, TEXT_SECONDARY).lines(1)).no_shrink())
            .child_opt(seed_cover.map(|tex| image(tex).size(20.0, 20.0).radius(if card.round_label_cover { 10.0 } else { 4.0 })))
            .child_opt(seed.map(|seed| text_raw(seed, bold(14.5, TEXT).lines(1)).min_w(0.0)));

        let glyph = if is_playing { "pause" } else { "play" };
        let (glyph, word) = if gacha {
            (Some("sparkles"), if rolling { "Rolling..." } else { "Roll" })
        } else if card.song.is_none() {
            (None, "View")
        } else {
            (Some(glyph), if is_playing { "Pause" } else { "Play" })
        };
        let can = gacha || card.song.is_some() || card.open.is_some();
        let quick = wide && !gacha && self.cards.iter().any(|c| c.kind == CardKind::Gacha);
        let mut dots = row().gap(6.0).no_shrink();
        for i in 0..self.cards.len() {
            let dot = id_at("hero-dot", i);
            let w = ui.anim(id_at("hero-dot-w", i), if i == self.index { 20.0 } else { 7.0 }, 0.30, Curve::Ios);
            let lit = hover(ui, dot);
            dots = dots.child(row().id(dot).h(44.0).child(div().size(w, 3.0).radius(1.5).bg(if i == self.index { ACCENT } else { TEXT.with_alpha(0.34 + 0.3 * lit) })));
        }
        let actions = row().gap(10.0).margin(18.0, 0.0, 0.0, 0.0)
            .child_if(can, || go_with(ui, id("hero-cta"), glyph, word, true).opacity(if rolling { 0.7 } else { 1.0 }))
            .child_if(quick, || go_with(ui, id("hero-quick-gacha"), Some("sparkles"), "Quick mix", false));
        let words = col()
            .absolute(None, None, Some(0.0), Some(frame.content_x))
            .w(((frame.width - frame.content_x - frame.gutter) * if wide { 0.56 } else { 0.72 }).max(200.0))
            .opacity(u)
            .offset(-26.0 * away, 0.0)
            .child(why)
            .child(text_raw(name, title(if wide { 38.0 } else { 28.0 }, TEXT).lines(3)).margin(6.0, 0.0, 0.0, 0.0))
            .child_if(!under.is_empty(), || text_raw(under, font(16.0, TEXT_SECONDARY).lines(1)).margin(6.0, 0.0, 0.0, 0.0))
            .child(actions)
            .child_if(self.cards.len() > 1, || dots);
        // a dark that follows the words, so a bright cover never drowns them
        let veil = paint(move |p, area| {
            let look = moth::colours(p.scene);
            p.scene.fill(Rect::new(area.x, area.y - 20.0, area.w * 0.8, area.h + 40.0), 0.0, Fill::Radial { center: (area.x + area.w * 0.2, area.y + area.h * 0.62), radius: (area.w * 0.56, area.h * 0.6), inner: look.deep.with_alpha(0.5), outer: look.deep.with_alpha(0.0), eased: true });
        })
        .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
        let roll = div().id(id("hero-gacha-reel")).absolute(Some(0.0), Some(0.0), Some(0.0), None).w(200.0);
        place.child(record).child(veil).child_if(gacha, || roll).child(words)
    }
}

fn reel_distance(index: usize, reel: f32, count: usize) -> f32 {
    let c = count as f32;
    let mut d = (reel - index as f32).rem_euclid(c);
    if d >= c * 0.5 {
        d -= c;
    }
    d
}

fn gacha_ease(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

// cubic-bezier(0.32, 0.0, 0.15, 1.0), the hero's slide curve
fn hero_ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let bez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let slope = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let mut t = x;
    for _ in 0..8 {
        let err = bez(0.32, 0.15, t) - x;
        let d = slope(0.32, 0.15, t);
        if err.abs() < 1e-5 || d.abs() < 1e-6 {
            break;
        }
        t = (t - err / d).clamp(0.0, 1.0);
    }
    bez(0.0, 1.0, t)
}

fn format_song_title(song: &SongItem) -> String {
    let artists = song.artist_names();
    if artists.is_empty() { song.title.clone() } else { format!("{} - {}", song.title, artists) }
}

fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase()),
        None => String::new(),
    }
}

fn extract_pool(page: Option<&HomePage>) -> Vec<SongItem> {
    let Some(page) = page else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for sec in &page.sections {
        for item in &sec.items {
            if let YTItem::Song(song) = item {
                if !song.thumbnail.is_empty() && seen.insert(song.id.clone()) {
                    out.push(song.clone());
                }
            }
        }
    }
    out
}

fn item_card_title(item: &YTItem) -> String {
    match item {
        YTItem::Song(s) => format_song_title(s),
        _ => item.title().to_string(),
    }
}

// what home knows about your own listening, so the carousel is about you first and youtube's home only fills in
#[derive(Clone, Copy, Default)]
pub struct Personal<'a> {
    // the song you played last, for continue when nothing is playing
    pub recent: Option<&'a SongItem>,
    // your recent and liked songs for the gacha
    pub gacha: &'a [SongItem],
    // the recommendation rows grown from what you play, new releases from your artists first
    pub picks: &'a [FeedSection],
}

// the most personal rows go first and get at most this many cards, so youtube's home still has a say
const PERSONAL_CARDS: usize = 4;

fn first_artist(item: &YTItem) -> Option<String> {
    match item {
        YTItem::Song(s) => s.artists.first().map(|a| a.name.to_lowercase()),
        _ => None,
    }
}

fn build_cards(greeting: &str, page: Option<&HomePage>, current: Option<&SongItem>, personal: Personal<'_>, pool: &[SongItem]) -> Vec<HeroCard> {
    let mut cards = Vec::new();
    let mut shown = HashSet::new();
    let mut artists = HashSet::new();

    // card 0, a greeting with now playing or the last song you played, falling back to the first cover item in the feed
    let first_song = current.or(personal.recent).cloned().or_else(|| pool.first().cloned());
    if let Some(song) = first_song {
        shown.insert(format!("song-{}", song.id));
        cards.push(HeroCard {
            id: format!("greeting-{}", song.id),
            kind: CardKind::Greeting,
            title: greeting.to_string(),
            reason: "Continue".to_string(),
            subject: Some(song.title.clone()),
            label_cover: None,
            round_label_cover: false,
            thumbnail: Some(song.thumbnail.clone()),
            song: Some(song),
            open: None,
        });
    } else if let Some(item) = page.and_then(|p| p.sections.iter().flat_map(|s| s.items.iter()).find(|i| i.thumbnail().is_some_and(|t| !t.is_empty()))) {
        shown.insert(item.id());
        cards.push(HeroCard {
            id: format!("greeting-{}", item.id()),
            kind: CardKind::Greeting,
            title: greeting.to_string(),
            reason: "Featured".to_string(),
            subject: Some(item.title().to_string()),
            label_cover: None,
            round_label_cover: false,
            thumbnail: item.thumbnail().map(str::to_string),
            song: item.song().cloned(),
            open: super::opens(item),
        });
    } else {
        cards.push(HeroCard {
            id: "greeting-empty".to_string(),
            kind: CardKind::Greeting,
            title: greeting.to_string(),
            reason: "Welcome".to_string(),
            subject: None,
            label_cover: None,
            round_label_cover: false,
            thumbnail: None,
            song: None,
            open: None,
        });
    }

    // card 1, the gacha reel of random plays when there are enough songs to spin
    if pool.len() >= 4 {
        cards.push(HeroCard {
            id: "gacha".to_string(),
            kind: CardKind::Gacha,
            title: "Random plays".to_string(),
            reason: "Quick mix".to_string(),
            subject: None,
            label_cover: None,
            round_label_cover: false,
            thumbnail: None,
            song: None,
            open: None,
        });
    }

    // cards from your own recommendation rows, one per row and per artist, before anything from youtube's home
    let mut personal_cards = 0;
    for sec in personal.picks {
        if personal_cards >= PERSONAL_CARDS {
            break;
        }
        let fresh = |i: &&YTItem| !shown.contains(&i.id()) && first_artist(i).is_none_or(|a| !artists.contains(&a));
        let pick = sec
            .items
            .iter()
            .filter(fresh)
            .find(|i| matches!(i, YTItem::Song(s) if !s.thumbnail.is_empty()))
            .or_else(|| sec.items.iter().filter(fresh).find(|i| i.thumbnail().is_some_and(|t| !t.is_empty())));
        let Some(item) = pick else { continue };
        shown.insert(item.id());
        if let Some(a) = first_artist(item) {
            artists.insert(a);
        }
        personal_cards += 1;
        // a labelled row reads "because you like" over the song it grew from, the new releases row is its own title
        let (reason, subject) = match sec.label.as_deref().filter(|l| !l.is_empty()) {
            Some(label) => (sentence_case(label), Some(sec.title.clone())),
            None => (sec.title.clone(), None),
        };
        cards.push(HeroCard {
            id: item.id(),
            kind: CardKind::Regular,
            title: item_card_title(item),
            reason,
            subject,
            label_cover: sec.thumbnail.clone(),
            round_label_cover: sec.thumbnail.is_some(),
            thumbnail: item.thumbnail().map(str::to_string),
            song: item.song().cloned(),
            open: super::opens(item),
        });
    }

    // spotlight cards from feed sections with labels and thumbnails, songs first and any cover item as a fallback
    if let Some(page) = page.filter(|_| cards.len() < 6) {
        for sec in page.sections.iter().filter(|s| s.label.as_deref().is_some_and(|l| !l.is_empty()) && s.thumbnail.is_some()).take(4) {
            if cards.len() >= 6 {
                break;
            }
            let pick = sec
                .items
                .iter()
                .find(|i| matches!(i, YTItem::Song(s) if !s.thumbnail.is_empty()) && !shown.contains(&i.id()))
                .or_else(|| sec.items.iter().find(|i| i.thumbnail().is_some_and(|t| !t.is_empty()) && !shown.contains(&i.id())));
            if let Some(item) = pick {
                shown.insert(item.id());
                cards.push(HeroCard {
                    id: item.id(),
                    kind: CardKind::Regular,
                    title: item_card_title(item),
                    reason: sentence_case(sec.label.as_deref().unwrap_or("")),
                    subject: Some(sec.title.clone()),
                    label_cover: sec.thumbnail.clone(),
                    round_label_cover: true,
                    thumbnail: item.thumbnail().map(str::to_string),
                    song: item.song().cloned(),
                    open: super::opens(item),
                });
            }
        }

        // fill up to 6 cards from remaining feed sections (songs first, then albums, playlists, artists)
        for sec in &page.sections {
            if cards.len() >= 6 {
                break;
            }
            let pick = sec
                .items
                .iter()
                .find(|i| matches!(i, YTItem::Song(s) if !s.thumbnail.is_empty()) && !shown.contains(&i.id()))
                .or_else(|| sec.items.iter().find(|i| i.thumbnail().is_some_and(|t| !t.is_empty()) && !shown.contains(&i.id())));
            if let Some(item) = pick {
                shown.insert(item.id());
                cards.push(HeroCard {
                    id: item.id(),
                    kind: CardKind::Regular,
                    title: item_card_title(item),
                    reason: sec.title.clone(),
                    subject: None,
                    label_cover: None,
                    round_label_cover: false,
                    thumbnail: item.thumbnail().map(str::to_string),
                    song: item.song().cloned(),
                    open: super::opens(item),
                });
            }
        }
    }

    cards
}

fn signature(page: Option<&HomePage>, current: Option<&SongItem>, personal: Personal<'_>) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    personal.recent.map(|s| &s.id).hash(&mut h);
    personal.gacha.len().hash(&mut h);
    personal.gacha.first().map(|s| &s.id).hash(&mut h);
    for s in personal.picks {
        s.title.hash(&mut h);
        s.items.len().hash(&mut h);
    }
    if let Some(p) = page {
        p.sections.len().hash(&mut h);
        for s in p.sections.iter().take(6) {
            s.title.hash(&mut h);
            s.items.len().hash(&mut h);
            if let Some(first) = s.items.first() {
                first.title().hash(&mut h);
            }
        }
    }
    if let Some(c) = current {
        c.id.hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochy_core::youtube::models::{ArtistRef, FeedSection};

    fn sample_song(id: &str, title: &str) -> SongItem {
        SongItem {
            id: id.into(),
            title: title.into(),
            artists: vec![ArtistRef { name: "Artist".into(), id: None }],
            album: None,
            duration: Some(180),
            thumbnail: format!("https://example.com/{id}.jpg"),
            explicit: false,
            music_video_type: None,
            source: None,
        }
    }

    #[test]
    fn builds_greeting_gacha_and_spotlights() {
        let page = HomePage {
            chips: vec![],
            sections: vec![FeedSection {
                title: "Quick picks".into(),
                label: Some("LISTEN AGAIN".into()),
                thumbnail: Some("https://example.com/sec.jpg".into()),
                more_browse_id: None,
                more_params: None,
                items: (0..6).map(|i| YTItem::Song(sample_song(&format!("s{i}"), &format!("Song {i}")))).collect(),
            }],
            continuation: None,
        };
        let pool = extract_pool(Some(&page));
        let cards = build_cards("Hello, Roo", Some(&page), None, Personal::default(), &pool);
        assert!(cards.len() >= 3);
        assert_eq!(cards[0].kind, CardKind::Greeting);
        assert_eq!(cards[1].kind, CardKind::Gacha);
        assert_eq!(cards[2].reason, "Listen again");
    }

    #[test]
    fn hero_ease_starts_at_zero_and_lands_at_one() {
        assert!(hero_ease(0.0).abs() < 1e-4);
        assert!((hero_ease(1.0) - 1.0).abs() < 1e-4);
        assert!(hero_ease(0.5) > 0.7);
    }

    #[test]
    fn single_swipe_with_long_momentum_only_turns_once() {
        let mut hero = Hero::new("Hello".into());
        let page = HomePage {
            chips: vec![],
            sections: vec![FeedSection {
                title: "Quick picks".into(),
                label: None,
                thumbnail: None,
                more_browse_id: None,
                more_params: None,
                items: (0..6).map(|i| YTItem::Song(sample_song(&format!("s{i}"), &format!("Song {i}")))).collect(),
            }],
            continuation: None,
        };
        hero.sync(Some(&page), None, Personal { recent: None, gacha: &[], picks: &[] }, 0.0);
        assert_eq!(hero.index, 0);

        // simulate one flick followed by 1.2s of decaying trackpad momentum
        for step in 0..75 {
            let t = 1.0 + step as f32 * 0.016;
            let dx = (28.0 * (-step as f32 * 0.045).exp()).max(0.5);
            hero.handle_swipe(true, dx, 0.0, t);
        }
        assert_eq!(hero.index, 1, "momentum tail must not trigger a second card turn");

        // after the gesture stops cleanly, a second swipe turns to card 2
        hero.handle_swipe(true, 0.0, 0.0, 2.7);
        hero.handle_swipe(true, 30.0, 0.0, 2.72);
        hero.handle_swipe(true, 30.0, 0.0, 2.74);
        assert_eq!(hero.index, 2);
    }
}
