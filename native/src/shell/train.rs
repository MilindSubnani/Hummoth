// the same two songs mixed two ways, and the one that's liked better teaches the dj

use super::settings_prefs::high_quality_stream;
use super::Shell;
use crate::audio::stream::StreamBuffer;
use crate::audio::Player;
use crate::backend::Playable;
use crate::dj::known::{self, Taste};
use crate::dj::plan::{self, Mix, Wish};
use crate::gfx::Strand;
use crate::theme::{bold, font, title, ACCENT, LIFT, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, paint, row, text, text_raw, El, Ui};
use crate::widgets::{back_button, bounce, go, hover};
use mochy_core::youtube::models::SongItem;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

// about as many as it takes before it leans anywhere
const ENOUGH: u32 = 20;

struct Pair {
    songs: [SongItem; 2],
    mixes: [Mix; 2],
    sounds: [(Arc<StreamBuffer>, f64); 2],
}

#[derive(Default)]
pub(crate) struct Train {
    pub open: bool,
    making: Option<Receiver<Option<Pair>>>,
    pair: Option<Pair>,
    // one of the two is playing, and whether each has been heard
    on: Option<usize>,
    heard: [bool; 2],
    // its own, so the song that was on stays where it was
    player: Option<Player>,
    // moves on every time, so the same two songs don't come back at once
    turn: usize,
    none: bool,
    trained: u32,
}

impl Shell {
    pub(super) fn open_training(&mut self) {
        if self.dj.on() {
            return self.toast("Stop the DJ first, then train it.".into());
        }
        self.train = Train { open: true, trained: Taste::read().trained, turn: chrono::Local::now().timestamp() as usize, ..Train::default() };
        self.make_pair();
    }

    // a pair to choose from, for snapshots
    pub fn open_training_sample(&mut self) {
        let songs: Vec<SongItem> = self.queue.iter().take(2).cloned().collect();
        let (Ok(songs), Some(mix)) = (<[SongItem; 2]>::try_from(songs), self.dj.next.as_ref().map(|n| n.mix.clone())) else { return };
        self.dj.put_away();
        let quiet = StreamBuffer::new();
        self.train = Train { open: true, trained: 2, on: Some(1), heard: [true, true], pair: Some(Pair { songs, mixes: [mix.clone(), mix], sounds: [(quiet.clone(), 1.0), (quiet, 1.0)] }), ..Train::default() };
    }

    pub(super) fn close_training(&mut self) {
        self.train = Train::default();
        self.asks.forget_read();
    }

    // two songs that are here whole and known already, and two ways from one to the other
    fn make_pair(&mut self) {
        let mut songs: Vec<SongItem> = self.backend.downloads.rows().iter().filter(|d| matches!(d.status, crate::downloads::Status::Ready { .. })).map(|d| d.song.clone()).collect();
        if let Some(snap) = self.library.snapshot() {
            songs.extend(snap.recent_songs.iter().chain(&snap.liked_songs).cloned());
        }
        songs.extend(self.queue.iter().cloned());
        let mut seen = std::collections::HashSet::new();
        songs.retain(|s| seen.insert(s.id.clone()) && known::knows(&s.id));
        let (best, turn, downloads) = (high_quality_stream(&self.settings), self.train.turn, self.backend.downloads.clone());
        let (tell, news) = channel();
        std::thread::spawn(move || {
            let whole = |s: &SongItem| -> Option<Playable> { downloads.playable(s).or_else(|| crate::kept::find(&crate::kept::folder(), &s.id, best)) };
            let _ = tell.send((|| {
                let gists: Vec<(usize, _)> = songs.iter().enumerate().filter_map(|(i, s)| Some((i, known::gist(&s.id)?))).filter(|(_, g)| g.steady()).collect();
                let pairs: Vec<(usize, usize)> = gists.iter().flat_map(|(i, a)| gists.iter().filter(move |(j, b)| i != j && plan::locks(a, b)).map(move |(j, _)| (*i, *j))).collect();
                for n in 0..pairs.len().min(12) {
                    // spread about, so one song isn't in all of them
                    let (i, j) = pairs[(turn.wrapping_mul(7919) + n * 101) % pairs.len()];
                    let (Some(a), Some(b), Some(ha), Some(hb)) = (whole(&songs[i]), whole(&songs[j]), known::heard(&songs[i].id), known::heard(&songs[j].id)) else { continue };
                    let from = ha.length_ms * 0.35;
                    let wish = Wish { earliest: from - 20_000.0, swap: (from, from + 50_000.0), parts: true, wild: 0.6, tricks: false, urge: None, recent: Vec::new(), apart_from: None, likes: Default::default() };
                    let Some(mixes) = plan::two_ways(&ha, &hb, &wish) else { continue };
                    let gain = |p: &Playable, h: &crate::dj::hear::Heard| crate::audio::evening(Some(p.loudness_db.unwrap_or(f64::from(h.loud_db) + 13.0)));
                    let gains = [gain(&a, &ha), gain(&b, &hb)];
                    let made = mixes.each_ref().map(|m| crate::audio::sample(m, plan::tone(&hb), [a.buffer.clone(), b.buffer.clone()], gains));
                    if let [Some(x), Some(y)] = made {
                        return Some(Pair { songs: [songs[i].clone(), songs[j].clone()], mixes, sounds: [x, y] });
                    }
                }
                None
            })());
        });
        (self.train.pair, self.train.on, self.train.heard) = (None, None, [false; 2]);
        self.train.making = Some(news);
    }

    pub(super) fn tick_training(&mut self) {
        if let Some(news) = &self.train.making {
            match news.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Some(pair)) => (self.train.pair, self.train.making) = (Some(pair), None),
                _ => (self.train.none, self.train.making) = (true, None),
            }
        }
        if self.train.on.is_some() && self.train.player.as_ref().is_some_and(|p| p.take_ended()) {
            self.train.on = None;
        }
    }

    fn hear_one(&mut self, which: usize) {
        let Some(pair) = &self.train.pair else { return };
        let (sound, length) = pair.sounds[which].clone();
        if self.playing() {
            self.toggle_play();
        }
        let volume = self.shown_volume();
        let player = self.train.player.get_or_insert_with(Player::new);
        if self.train.on.take() == Some(which) {
            player.stop();
            return;
        }
        player.set_volume(volume);
        player.load(sound, length, None);
        player.set_paused(false);
        (self.train.on, self.train.heard[which]) = (Some(which), true);
    }

    fn judge_pair(&mut self, better: Option<usize>) {
        let Some(pair) = self.train.pair.take() else { return };
        if let Some(player) = &mut self.train.player {
            player.stop();
        }
        if let Some(better) = better {
            let mut taste = Taste::read();
            taste.rather(&pair.mixes[better], &pair.mixes[1 - better]);
            taste.save();
            self.train.trained = taste.trained;
            if taste.trained == ENOUGH {
                self.toast("Thanks. The DJ leans towards your taste now.".into());
            }
        }
        self.train.turn += 1;
        self.make_pair();
    }
}

pub(super) fn page<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, desk: bool) -> Vec<El<'a>> {
    shell.tick_training();
    if ui.clicked(id("tr-back")) {
        shell.close_training();
        return Vec::new();
    }
    if let Some(which) = (0..2).find(|i| ui.clicked(id_at("tr-hear", *i))) {
        shell.hear_one(which);
    }
    // the one that's on is the one that's meant, and after both have been heard it's the last
    let meant = shell.train.on.or(if shell.train.heard == [true, false] { Some(0) } else if shell.train.heard == [false, true] { Some(1) } else { None });
    if ui.clicked(id("tr-better")) {
        match meant.filter(|_| shell.train.heard.iter().any(|h| *h)) {
            Some(which) => shell.judge_pair(Some(which)),
            None if shell.train.pair.is_some() => shell.toast("Play the one you mean, then tap.".into()),
            None => {}
        }
    }
    if ui.clicked(id("tr-same")) {
        shell.judge_pair(None);
    }
    let mut out = vec![
        row().w_full().h(44.0).no_shrink().child(back_button(ui, id("tr-back"))),
        text("Which mix is better?", title(if desk { 36.0 } else { 29.0 }, TEXT)).margin(4.0, 0.0, 0.0, 0.0),
    ];
    let said = match &shell.train.pair {
        Some(p) => format!("{} {} / {ENOUGH}. {} → {}", crate::i18n::tr_str("Pair"), shell.train.trained % ENOUGH + 1, p.songs[0].title, p.songs[1].title),
        None if shell.train.none => crate::i18n::tr_str("The DJ needs a few songs it knows for this. Get a playlist ready, or let it play for a while, then come back.").to_string(),
        None => crate::i18n::tr_str("Mixing the same two songs two ways…").to_string(),
    };
    out.push(text_raw(said, font(15.5, TEXT_SECONDARY).line_height(1.4)).margin(10.0, 0.0, 14.0, 0.0));
    if shell.train.making.is_some() {
        ui.keep_moving();
    }
    let Some(pair) = shell.train.pair.as_ref().map(|p| p.songs.clone()) else { return out };
    let art = pair.each_ref().map(|s| { let url = shell.backend.downloads.song_cover(s); shell.covers(scale).get(&url, 132.0, 132.0) });
    let (now, on) = (ui.time(), shell.train.on);
    if on.is_some() {
        ui.keep_moving();
    }
    let turn = if on.is_some() { now * 0.5 } else { 0.0 };
    out.push(
        paint(move |p, r| {
            let look = super::moth::colours(p.scene);
            let (big, y) = (66.0, r.y + r.h * 0.5);
            let (a, b) = (r.x + r.w * 0.5 - 118.0, r.x + r.w * 0.5 + 118.0);
            for (n, colour) in [look.figure, look.second, look.ink, look.figure].into_iter().enumerate() {
                let k = n as f32 - 1.5;
                let wave = if on.is_some() { 4.0 } else { 0.8 };
                p.scene.strand(&Strand { a: (a + big - 6.0, y + k * 26.0), b: (b - big + 6.0, y + k * 26.0), bow: k * 5.0, wave, ripples: 9.0 + 6.0 * n as f32, phase: now * (3.0 + n as f32), from: 0.0, to: 1.0, glow: 0.2 }, 2.2, colour.with_alpha(0.9));
            }
            super::moth::disc(p.scene, &[art[0].map(|a| (a, 1.0))], (a, y), big, turn);
            super::moth::disc(p.scene, &[art[1].map(|a| (a, 1.0))], (b, y), big, -turn);
        })
        .w_full()
        .h(156.0)
        .no_shrink(),
    );
    let mut two = row().w_full().gap(12.0).no_shrink().margin(16.0, 0.0, 0.0, 0.0);
    for i in 0..2 {
        let me = id_at("tr-hear", i);
        let (lit, press) = (hover(ui, me), bounce(ui, me, 1.0, 0.96));
        let mine = on == Some(i);
        let t = ui.flag(me, mine, 0.24);
        let bars = paint(move |p, r| {
            for n in 0..11 {
                let base = 0.24 + ((n * 37 + i * 29) % 50) as f32 / 100.0;
                let k = if mine { (base + 0.24 * (now * 6.0 + n as f32 * 1.3).sin()).clamp(0.12, 1.0) } else { base };
                let w = 4.0;
                let x = r.x + r.w * 0.5 + (n as f32 - 5.0) * 10.0 - w * 0.5;
                p.scene.fill(crate::gfx::Rect::new(x, r.y + r.h * (1.0 - k) * 0.5, w, r.h * k), 2.0, TEXT_SECONDARY.lerp(ACCENT, t));
            }
        });
        two = two.child(
            col().id(me).says(if i == 0 { "Hear mix A" } else { "Hear mix B" }).grow(1.0).w(0.0).pad(20.0, 14.0, 18.0, 14.0).gap(12.0).radius(26.0).align_center().scale(press)
                .bg(LIFT.with_alpha(LIFT.a + 0.05 * lit)).stroke(2.0, ACCENT.with_alpha(t))
                .child(text_raw(if i == 0 { "A" } else { "B" }, title(28.0, TEXT)))
                .child(bars.w_full().h(46.0))
                .child(text(if mine { "Playing" } else if shell.train.heard[i] { "Hear it again" } else { "Hear it" }, bold(15.0, TEXT_SECONDARY.lerp(TEXT, t)))),
        );
    }
    out.push(two);
    let any = shell.train.heard.iter().any(|h| *h);
    out.push(row().w_full().no_shrink().margin(18.0, 0.0, 0.0, 0.0).child(go(ui, id("tr-better"), if any { "This one is better" } else { "Hear them first" }, true).grow(1.0).opacity(if any { 1.0 } else { 0.5 })));
    out.push(row().w_full().no_shrink().margin(10.0, 0.0, 0.0, 0.0).child(go(ui, id("tr-same"), "I can't tell", false).grow(1.0)));
    out.push(div().h(10.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // two rounds with songs from files, played through a real speaker
    #[test]
    #[ignore = "needs a sound output, and songs with their paths split by | in MOCHY_DJ_SONGS"]
    fn two_mixes_are_made_heard_and_judged() {
        let gpu = crate::gfx::Gpu::open_headless(&crate::gfx::GpuPrefs::default()).unwrap();
        let text = crate::gfx::TextSystem::new();
        let mut renderer = crate::gfx::Renderer::new(&gpu, &text);
        let mut shell = Shell::new(&gpu, &mut renderer, Arc::new(|| {})).unwrap();
        for (n, file) in std::env::var("MOCHY_DJ_SONGS").unwrap().split('|').enumerate() {
            let id = format!("{}ttttttttt{n}", n % 10);
            let buffer = StreamBuffer::new();
            buffer.push(&std::fs::read(file).unwrap());
            buffer.finish(true);
            if !known::knows(&id) {
                known::keep(&id, &crate::audio::listen(buffer.clone()).and_then(|h| crate::audio::listen_voice(buffer.clone(), &h)).unwrap());
            }
            crate::kept::keep(&crate::kept::folder(), &id, true, &buffer, &Default::default(), Some(200.0));
            shell.queue.push(serde_json::from_value(serde_json::json!({ "id": id, "title": file, "artists": [], "duration": 200, "thumbnail": "" })).unwrap());
        }
        let before = Taste::read();
        shell.open_training();
        for round in 0..2 {
            let since = std::time::Instant::now();
            while shell.train.pair.is_none() && !shell.train.none && since.elapsed().as_secs() < 200 {
                shell.tick_training();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let pair = shell.train.pair.as_ref().expect("a pair");
            println!("round {round} after {:.1} s: {:?} {} beats against {:?} {} beats, {:.0} and {:.0} s", since.elapsed().as_secs_f32(), pair.mixes[0].mv, pair.mixes[0].length, pair.mixes[1].mv, pair.mixes[1].length, pair.sounds[0].1, pair.sounds[1].1);
            shell.hear_one(0);
            std::thread::sleep(std::time::Duration::from_secs(3));
            shell.hear_one(1);
            std::thread::sleep(std::time::Duration::from_secs(4));
            assert!(shell.train.player.as_ref().unwrap().position() > 1.0 && shell.train.on == Some(1) && shell.train.heard == [true, true]);
            shell.judge_pair(Some(1));
        }
        let after = Taste::read();
        assert_eq!(after.trained, before.trained + 2);
        assert_ne!(after.blends, before.blends);
        shell.close_training();
        assert!(shell.train.player.is_none());
    }
}
