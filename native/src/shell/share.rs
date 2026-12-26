// pictures to share: a page of the recap, the playing song, or a line of its lyrics, drawn off screen and saved as a png

use super::stats::{self, Chapter};
use super::{moth, sheet, Shell};
use crate::gfx::{Align, Gpu, Rect, Renderer, Scene, TextSystem};
use crate::theme::{bold, font, title, TEXT, TEXT_SECONDARY};
use crate::ui::{id, paint, row, El, Painter, Ui};
use crate::widgets::{go, word_button};

#[derive(Clone, Debug, PartialEq)]
pub enum Share {
    Recap(Chapter),
    Song,
    Lyrics(String),
}

// 1080 by 1350, the tallest a picture stands in most feeds
const SIZE: (f32, f32) = (540.0, 675.0);
const SCALE: f32 = 2.0;

impl Shell {
    // hands a finished picture over to be saved, called with the window's own frame already done
    pub fn draw_share(&mut self, gpu: &Gpu, renderer: &mut Renderer, text: &mut TextSystem, time: f32) {
        if let Some((name, w, h, pixels)) = self.shared_picture(gpu, renderer, text, time) {
            self.backend.save_picture(name, w, h, pixels);
        }
    }

    // the picture someone asked for as rgba, once its covers are in
    pub fn shared_picture(&mut self, gpu: &Gpu, renderer: &mut Renderer, text: &mut TextSystem, time: f32) -> Option<(&'static str, u32, u32, Vec<u8>)> {
        let share = self.share.clone()?;
        let mut scene = Scene::new();
        let mut ui = Ui::new();
        scene.begin(SIZE.0, SIZE.1, SCALE);
        ui.begin(time, 0.0);
        let area = Rect::new(0.0, 0.0, SIZE.0, SIZE.1);
        let whole = match &share {
            Share::Recap(chapter) => match self.stats.found.clone() {
                Some(s) => stats::chapter(self, &mut scene, text, area, &s, *chapter, 99.0),
                None => {
                    self.share = None;
                    return None;
                }
            },
            Share::Song => card(self, None)(&mut scene, text),
            Share::Lyrics(line) => card(self, Some(line.clone()))(&mut scene, text),
        };
        let since = *self.share_since.get_or_insert(time);
        // a cover that never comes leaves its plain square rather than no picture at all
        if !whole && time - since < 4.0 {
            ui.end();
            return None;
        }
        ui.render(&mut scene, text, stats::signature(15.0), Rect::new(0.0, SIZE.1 - 52.0, SIZE.0, 30.0));
        ui.end();
        renderer.render(gpu, &mut scene, text, (SIZE.0 * SCALE) as u32, (SIZE.1 * SCALE) as u32, None);
        self.share = None;
        self.share_since = None;
        let name = match share {
            Share::Recap(_) => "Hummoth recap.png",
            Share::Song => "Hummoth song.png",
            Share::Lyrics(_) => "Hummoth lyrics.png",
        };
        let Some((w, h, pixels)) = renderer.read_pixels(gpu) else {
            self.toast("Couldn't make this picture. Try again.".into());
            return None;
        };
        Some((name, w, h, pixels))
    }

    // a picture for a snapshot: song, lyrics, or a page of the recap by number
    pub fn snapshot_share(&mut self, what: &str) {
        self.share = match what {
            "song" => Some(Share::Song),
            "lyrics" => self.sung_words().map(Share::Lyrics),
            page => self.stats.found.as_ref().and_then(|s| stats::chapters(s).get(page.parse::<usize>().ok()?).copied()).map(Share::Recap),
        };
    }
}

// the sheet that shows the picture first: the song, or any line of it
pub(super) fn clicks(shell: &mut Shell, ui: &Ui) {
    if ui.clicked(id("sheet-back")) {
        shell.sheet.step_back();
    } else if ui.clicked(id("share-song")) {
        shell.picture_line = None;
    } else if (ui.clicked(id("share-line")) && shell.picture_line.is_none()) || ui.clicked(id("share-other")) {
        let first = shell.sung_words().filter(|_| shell.picture_line.is_none());
        shell.picture_line = first.or_else(|| super::lyrics::line_after(shell.shown_lyrics(), shell.picture_line.as_deref()));
    } else if ui.clicked(id("share-save")) {
        shell.share = Some(shell.picture_line.clone().map_or(Share::Song, Share::Lyrics));
        shell.sheet.close();
    }
}

pub(super) fn build<'a>(shell: &mut Shell, ui: &mut Ui) -> (Vec<El<'a>>, f32) {
    let words = super::lyrics::line_after(shell.shown_lyrics(), None).is_some();
    let line = shell.picture_line.clone();
    let card = card(shell, line.clone());
    let tall = if shell.phone { 380.0 } else { 350.0 };
    let shot = row().w_full().h(tall).justify_center().no_shrink().child(paint(move |p: &mut Painter<'_>, r: Rect| {
        let k = r.w / SIZE.0;
        p.scene.push_clip(r, 20.0);
        p.scene.push_transform(k, (0.0, 0.0), (r.x, r.y));
        card(p.scene, p.text);
        p.scene.pop_transform();
        p.scene.pop_clip();
    }).w(tall * SIZE.0 / SIZE.1).h(tall));
    let mut tabs = row().gap(20.0);
    if words {
        tabs = tabs.child(word_button(ui, id("share-line"), "A line", line.is_some()));
    }
    tabs = tabs.child(word_button(ui, id("share-song"), "The song", line.is_none()));
    let mut body = vec![sheet::head(ui, "Share as a picture"), shot, tabs];
    if line.is_some() {
        body.push(go(ui, id("share-other"), "Use another line", false).w_full());
    }
    body.push(go(ui, id("share-save"), "Save the picture", true).w_full());
    (body, 580.0)
}

// the song's own room and record, or a line of its words over them, drawn at the picture's full size
fn card(shell: &mut Shell, line: Option<String>) -> impl FnOnce(&mut Scene, &mut TextSystem) -> bool + 'static {
    let song = shell.current.clone();
    let url = song.as_ref().map(|s| shell.backend.downloads.song_cover(s)).unwrap_or_default();
    let look = shell.images.look(&url).or(shell.look).unwrap_or(crate::look::HOUSE);
    let art = shell.images.get(&shell.backend, &url, 400.0, 400.0, SCALE);
    move |scene, text| {
        let Some(song) = song else { return true };
        let area = Rect::new(0.0, 0.0, SIZE.0, SIZE.1);
        let worn = scene.look.replace(look);
        let (title_words, artist) = (song.title.clone(), song.artist_names());
        let record = if line.is_some() { ((92.0, 96.0), 46.0) } else { ((area.w * 0.5, 262.0), 176.0) };
        moth::room(scene, area, &look, (area.w * 0.5, 230.0), (area.w, 560.0));
        // the rings a moth's wings are made of, going out past the edges
        for k in 0..16 {
            let r = record.1 + 14.0 + k as f32 * 15.0;
            scene.stroke(Rect::new(record.0 .0 - r, record.0 .1 - r, r * 2.0, r * 2.0), r, 1.2, if k % 5 == 2 { look.second } else { look.figure }.with_alpha(0.42 * (1.0 - k as f32 / 16.0)));
        }
        moth::disc(scene, &[art.map(|a| (a, 1.0))], record.0, record.1, 0.0);
        match &line {
            Some(line) => {
                scene.text(text, &title_words, 160.0, 74.0, &bold(20.0, TEXT).wrap(340.0).lines(1));
                scene.text(text, &artist, 160.0, 101.0, &font(17.0, TEXT_SECONDARY).wrap(340.0).lines(1));
                let mut style = title(46.0, TEXT).wrap(area.w - 88.0);
                while style.size > 20.0 && text.measure(line, &style).1 > area.h - 280.0 {
                    style.size *= 0.94;
                }
                let tall = text.measure(line, &style).1;
                scene.text(text, line, 44.0, 170.0 + (area.h - 250.0 - tall) * 0.5, &style);
            }
            None => {
                let style = title(34.0, TEXT).wrap(460.0).lines(2).align(Align::Center);
                let tall = text.measure(&title_words, &style).1;
                scene.text(text, &title_words, 40.0, 510.0 - (tall - 42.0) * 0.5, &style);
                scene.text(text, &artist, 40.0, 518.0 + tall * 0.5 + 10.0, &font(20.0, TEXT_SECONDARY).wrap(460.0).lines(1).align(Align::Center));
            }
        }
        scene.look = worn;
        art.is_some() || url.is_empty()
    }
}
