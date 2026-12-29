// gets a playlist ready for a party: every song fetched and listened to while there's wi-fi and a charger, so the dj needs neither on the night

use super::settings_prefs::{high_quality_stream, pref_bool, set_pref};
use super::{sheet, Shell};
use crate::backend::{format_bytes, CollectionId, LOCAL_LIKED_ID};
use crate::dj::known;
use crate::downloads::{self, Status};
use crate::gfx::{Fill, ImageId};
use crate::theme::{bold, cover_corner, font, title, ACCENT, LIFT, SURFACE, TEXT, TEXT_SECONDARY};
use crate::ui::{col, div, id, id_at, image, row, text, text_raw, El, Ui};
use crate::widgets::{back_button, bounce, go, list_row, toggle_switch};
use mochy_core::youtube::models::SongItem;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

// songs fetched at once
const AT_ONCE: usize = 2;
// a song that won't come is left alone after this many tries
const TRIES: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct List {
    id: String,
    name: String,
    songs: Vec<SongItem>,
}

#[derive(Default)]
pub(crate) struct Ready {
    pub open: bool,
    // the one tapped on the page, and the one being got ready, kept in case the app is closed before it's done
    picked: Option<(String, String)>,
    list: Option<List>,
    loaded: bool,
    known: HashSet<String>,
    tried: HashMap<String, u32>,
    studying: Option<(String, Receiver<()>)>,
    done: bool,
    // songs a paired phone asked about, and the one being fetched for it
    lent: std::collections::VecDeque<String>,
    fetching: Option<(String, std::time::Instant)>,
}

fn file() -> std::path::PathBuf {
    mochy_core::profiles::base_dir().join("dj").join("ready.json")
}

impl Ready {
    // songs there and studied, songs only there, and all of them
    fn count(&self, there: &HashMap<String, Status>) -> (usize, usize, usize) {
        let songs = self.list.as_ref().map_or(&[][..], |l| &l.songs[..]);
        let have = |s: &&SongItem| !downloads::supported(s) || matches!(there.get(&s.id), Some(Status::Ready { .. }));
        let whole = songs.iter().filter(have).filter(|s| self.known.contains(&s.id)).count();
        (whole, songs.iter().filter(have).count(), songs.len())
    }

    fn part(&self, there: &HashMap<String, Status>) -> f32 {
        let (whole, have, all) = self.count(there);
        if all == 0 { 0.0 } else { (whole + have) as f32 / (2 * all) as f32 }
    }

    // whether it's at work and the screen shouldn't go dark on it
    pub fn at_work(&self) -> bool {
        self.list.is_some() && !self.done
    }
}

impl Shell {
    // the page halfway through a playlist, for snapshots
    pub fn open_ready_sample(&mut self) {
        let Some((id, name)) = self.library.snapshot().and_then(|s| s.playlists.first().map(|p| (p.id.clone(), p.name.clone()))) else { return };
        let songs = self.queue.clone();
        self.ready = Ready { open: true, loaded: true, known: songs.iter().take(3).map(|s| s.id.clone()).collect(), picked: Some((id.clone(), name.clone())), list: Some(List { id, name, songs }), ..Ready::default() };
    }

    fn there(&self) -> HashMap<String, Status> {
        self.backend.downloads.rows().into_iter().map(|d| (d.song.id.clone(), d.status)).collect()
    }

    fn ready_only_free(&self) -> bool {
        pref_bool(&self.settings, &["dj", "readyOnlyFree"], true)
    }

    // the songs of the list that was asked for came in
    pub(super) fn get_ready(&mut self, songs: Vec<SongItem>) {
        let Some((id, name)) = self.ready.picked.clone() else { return };
        let mut seen = HashSet::new();
        let songs = songs.into_iter().filter(|s| seen.insert(s.id.clone()) && s.duration.is_none_or(|d| d <= super::dj::LONGEST_SONG)).collect();
        let list = List { id, name, songs };
        let _ = serde_json::to_vec(&list).map(|bytes| std::fs::create_dir_all(file().with_file_name("")).and_then(|()| std::fs::write(file(), bytes)));
        self.ready.known = list.songs.iter().filter(|s| known::knows(&s.id)).map(|s| s.id.clone()).collect();
        (self.ready.list, self.ready.done) = (Some(list), false);
        self.ready.tried.clear();
    }

    // a paired phone wants to know how a song sounds, and one that never comes isn't waited for
    pub(super) fn study_later(&mut self, id: &str) {
        if !known::knows(id) && self.ready.lent.len() < 200 && !self.ready.lent.iter().any(|l| l == id) && self.ready.studying.as_ref().is_none_or(|(s, _)| s != id) {
            self.ready.lent.push_back(id.into());
        }
    }

    fn study_for_others(&mut self) {
        if self.ready.fetching.as_ref().is_some_and(|(_, since)| since.elapsed().as_secs() > 60) {
            self.ready.fetching = None;
        }
        if self.ready.studying.is_some() || self.ready.fetching.is_some() {
            return;
        }
        let Some(id) = self.ready.lent.pop_front() else { return };
        let Ok(song) = serde_json::from_value::<SongItem>(json!({ "id": id, "title": "", "artists": [], "duration": null, "thumbnail": "" })) else { return };
        self.ready.fetching = Some((id, std::time::Instant::now()));
        self.backend.stream(&song, high_quality_stream(&self.settings), false);
    }

    // the song a phone asked about came in, false when it's for something else
    pub(super) fn take_lent(&mut self, id: &str, result: &Result<crate::backend::Playable, String>) -> bool {
        if self.ready.fetching.take_if(|(f, _)| f == id).is_none() {
            return false;
        }
        if let Ok(whole) = result {
            let (tell, news) = channel();
            let (name, buffer) = (id.to_string(), whole.buffer.clone());
            std::thread::spawn(move || {
                if let Some(heard) = crate::audio::listen(buffer.clone()).and_then(|h| crate::audio::listen_voice(buffer, &h)) {
                    known::keep(&name, &heard);
                }
                let _ = tell.send(());
            });
            self.ready.studying = Some((id.into(), news));
        }
        true
    }

    // looked at every few seconds, and does one thing at a time so the phone stays cool and the music that's on isn't disturbed
    pub(super) fn tick_ready(&mut self) {
        if !std::mem::replace(&mut self.ready.loaded, true) {
            let kept: Option<List> = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok());
            if let Some(list) = kept {
                self.ready.picked = Some((list.id.clone(), list.name.clone()));
                self.ready.known = list.songs.iter().filter(|s| known::knows(&s.id)).map(|s| s.id.clone()).collect();
                self.ready.list = Some(list);
            }
        }
        if let Some((id, news)) = &self.ready.studying {
            match news.try_recv() {
                Err(TryRecvError::Empty) => return,
                // one that couldn't be read counts as looked at, or it would be tried forever
                _ => drop(self.ready.known.insert(id.clone())),
            }
            self.ready.studying = None;
        }
        self.study_for_others();
        if self.ready.studying.is_some() || !self.ready.at_work() {
            return;
        }
        let there = self.there();
        let (whole, _, all) = self.ready.count(&there);
        let left_out = |r: &Ready, s: &SongItem| r.tried.get(&s.id).is_some_and(|t| *t >= TRIES) && matches!(there.get(&s.id), Some(Status::Failed(_)));
        let songs = self.ready.list.as_ref().map(|l| l.songs.clone()).unwrap_or_default();
        let given_up = songs.iter().filter(|s| left_out(&self.ready, s)).count();
        if whole + given_up >= all {
            self.ready.done = true;
            let name = self.ready.list.as_ref().map(|l| l.name.clone()).unwrap_or_default();
            if self.ready.tried.values().any(|t| *t > 0) {
                self.toast(format!("{name} is ready for the party."));
            }
            return;
        }
        let device = crate::device::said();
        if self.ready_only_free() && (device.costly || !device.charging) {
            return;
        }
        let coming = songs.iter().filter(|s| matches!(there.get(&s.id), Some(Status::Downloading { .. }))).count();
        let missing = |s: &&SongItem| downloads::supported(s) && !matches!(there.get(&s.id), Some(Status::Ready { .. } | Status::Downloading { .. })) && self.ready.tried.get(&s.id).copied().unwrap_or(0) < TRIES;
        let fetch: Vec<SongItem> = songs.iter().filter(missing).take(AT_ONCE.saturating_sub(coming)).cloned().collect();
        for song in fetch {
            *self.ready.tried.entry(song.id.clone()).or_default() += 1;
            self.backend.download_song(song, high_quality_stream(&self.settings));
        }
        // a song that's playing is listened to by the dj itself
        let next = songs.iter().find(|s| !self.ready.known.contains(&s.id) && matches!(there.get(&s.id), Some(Status::Ready { .. })) || s.source.is_some() && !self.ready.known.contains(&s.id));
        if let Some(song) = next {
            let id = song.id.clone();
            let Some(whole) = self.backend.downloads.playable(song) else {
                self.ready.known.insert(id);
                return;
            };
            let (tell, news) = channel();
            let name = id.clone();
            std::thread::spawn(move || {
                // a computer that's paired and on does it for a phone, which is kinder to the battery
                if cfg!(target_os = "ios") && known::heard_anywhere(&name, true).is_some() {
                    let _ = tell.send(());
                    return;
                }
                if let Some(heard) = crate::audio::listen(whole.buffer.clone()).and_then(|h| crate::audio::listen_voice(whole.buffer, &h)) {
                    known::keep(&name, &heard);
                }
                let _ = tell.send(());
            });
            self.ready.studying = Some((id, news));
        }
    }
}

pub(super) fn page<'a>(shell: &mut Shell, ui: &mut Ui, scale: f32, desk: bool) -> Vec<El<'a>> {
    if ui.clicked(id("rd-back")) {
        shell.ready.open = false;
    }
    let mut lists: Vec<(String, String, String, usize)> = Vec::new();
    if let Some(snap) = shell.library.snapshot() {
        if !snap.liked_songs.is_empty() {
            lists.push((LOCAL_LIKED_ID.into(), crate::i18n::tr_str("Liked songs").into(), snap.liked_songs[0].thumbnail.clone(), snap.liked_songs.len()));
        }
        lists.extend(snap.playlists.iter().chain(snap.device_playlists.iter().filter(|p| p.in_my_playlists)).map(|p| (p.id.clone(), p.name.clone(), p.covers.first().cloned().unwrap_or_default(), p.song_ids.len())));
    }
    if let Some(i) = (0..lists.len()).find(|i| ui.clicked(id_at("rd-list", *i))) {
        shell.ready.picked = Some((lists[i].0.clone(), lists[i].1.clone()));
    }
    let there = shell.there();
    let at_work = shell.ready.list.as_ref().map(|l| l.id.clone()).unwrap_or_default();
    let part = shell.ready.part(&there);
    let picked = shell.ready.picked.clone().map(|p| p.0).unwrap_or_default();
    let mut out = vec![
        row().w_full().h(44.0).no_shrink().child(back_button(ui, id("rd-back"))),
        text("Get ready for a party", title(if desk { 36.0 } else { 29.0 }, TEXT)).margin(4.0, 0.0, 0.0, 0.0),
        text("Do it once on Wi-Fi. The DJ then plays without internet, and already knows every song.", font(15.5, TEXT_SECONDARY).line_height(1.4)).margin(10.0, 0.0, 16.0, 0.0),
    ];
    // what's happening goes over the lists, since there may be a lot of them
    let mut rows: Vec<El<'a>> = Vec::new();
    for (i, (list, name, cover, count)) in lists.iter().enumerate() {
        let me = id_at("rd-list", i);
        let press = bounce(ui, me, 1.0, 0.98);
        let picture: Option<ImageId> = (!cover.is_empty()).then(|| shell.covers(scale).get(cover, 50.0, 50.0)).flatten();
        let art = match picture {
            Some(p) => image(p).size(50.0, 50.0).radius(cover_corner(9.0)).no_shrink(),
            None => div().size(50.0, 50.0).no_shrink().radius(cover_corner(9.0)).bg(SURFACE),
        };
        let on = ui.flag(me, *list == picked, 0.24);
        let state = if *list != at_work { String::new() } else if shell.ready.done { crate::i18n::tr_str("Ready").to_string() } else { format!("{} %", (part * 100.0).floor()) };
        let songs = if *count == 1 { crate::i18n::tr_str("1 song").to_string() } else { crate::i18n::tr(format!("{count} songs").into()).into_owned() };
        rows.push(
            row().id(me).w_full().h(68.0).no_shrink().gap(14.0).px(10.0).radius(18.0).align_center().scale(press).bg(LIFT.with_alpha(LIFT.a * on)).stroke(1.6, ACCENT.with_alpha(on)).margin(0.0, 0.0, 2.0, 0.0)
                .child(art)
                .child(col().grow(1.0).w(0.0).child(text_raw(name.clone(), bold(16.0, TEXT).lines(1))).child(text_raw(songs, font(14.5, TEXT_SECONDARY).lines(1))))
                .child(text_raw(state, font(15.0, if shell.ready.done { ACCENT } else { TEXT_SECONDARY }).lines(1)).no_shrink()),
        );
    }
    if lists.is_empty() {
        rows.push(text("Make a playlist first, or love a few songs.", font(15.5, TEXT_SECONDARY)));
    }
    let working = !at_work.is_empty() && at_work == picked;
    if working {
        let (whole, have, all) = shell.ready.count(&there);
        let device = crate::device::said();
        let held = shell.ready_only_free() && !shell.ready.done;
        let word = if shell.ready.done {
            format!("{whole} {}", crate::i18n::tr_str("songs are here, with their keys, beats and best parts."))
        } else if held && device.costly {
            crate::i18n::tr_str("Waiting for Wi-Fi.").to_string()
        } else if held && !device.charging {
            crate::i18n::tr_str("Waiting for the charger.").to_string()
        } else {
            format!("{have} / {all} {}, {whole} {}", crate::i18n::tr_str("fetched"), crate::i18n::tr_str("studied"))
        };
        let shown = ui.anim(id("rd-bar"), part, 0.8, crate::ui::Curve::Ios);
        out.push(div().w_full().h(10.0).no_shrink().radius(5.0).bg(LIFT).clip().margin(4.0, 0.0, 10.0, 0.0).child(div().h(10.0).w_pct(shown).radius(5.0).bg(Fill::Solid(ACCENT))));
        out.push(text_raw(word, font(15.0, TEXT_SECONDARY).line_height(1.35)));
        if !shell.ready.done && shell.phone {
            out.push(text("Leave Hummoth open until it's done. The screen stays on.", font(14.0, TEXT_SECONDARY)).margin(4.0, 0.0, 0.0, 0.0));
        }
    } else if let Some((_, _, _, count)) = lists.iter().find(|l| l.0 == picked) {
        // three and a half minutes of sound a song
        let each = if high_quality_stream(&shell.settings) { 3_400_000 } else { 1_300_000 };
        out.push(text_raw(format!("{} {}", crate::i18n::tr_str("About"), format_bytes(*count as u64 * each)), font(15.0, TEXT_SECONDARY)));
    }
    let start = id("rd-go");
    if ui.clicked(start) && !picked.is_empty() {
        if working && shell.ready.done {
            shell.ready.open = false;
            sheet::dj_with(shell, CollectionId::Playlist(picked.clone()));
        } else if working {
            shell.ready.list = None;
            let _ = std::fs::remove_file(file());
        } else {
            sheet::ready_with(shell, CollectionId::Playlist(picked.clone()));
        }
    }
    if !picked.is_empty() {
        let label = if working && shell.ready.done { "Start the party" } else if working { "Stop" } else { "Get it ready" };
        out.push(row().w_full().no_shrink().margin(14.0, 0.0, 18.0, 0.0).child(go(ui, start, label, !working || shell.ready.done)));
    }
    out.extend(rows);
    let only = id("rd-only");
    let mut on = shell.ready_only_free();
    if ui.clicked(only) {
        on = !on;
        set_pref(&mut shell.settings, &["dj", "readyOnlyFree"], json!(on));
        shell.backend.update_settings(shell.settings.clone());
    }
    let switch = toggle_switch(ui, only, on);
    out.push(list_row(ui, only, None, "Only on Wi-Fi and while charging", Some(crate::i18n::tr_str("Keeps your mobile data and battery safe").into()), Some(switch)).margin(12.0, 0.0, 0.0, 0.0));
    out
}
