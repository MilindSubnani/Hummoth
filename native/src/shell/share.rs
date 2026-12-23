// pictures to share: a page of the recap, the playing song, or a line of its lyrics, drawn off screen and saved as a png

use super::stats::{self, Chapter};
use super::Shell;
use crate::gfx::{Align, Color, Fill, Gpu, Rect, Renderer, Scene, TextSystem};
use crate::theme::{bold, font};
use crate::ui::Ui;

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
            Share::Song => song_card(self, &mut scene, text, area, None),
            Share::Lyrics(line) => song_card(self, &mut scene, text, area, Some(line)),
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

// the song's cover large over its own colours, or small under a line of its words
fn song_card(shell: &mut Shell, scene: &mut Scene, text: &mut TextSystem, area: Rect, line: Option<&String>) -> bool {
    let Some(song) = shell.current.clone() else { return true };
    let url = shell.backend.downloads.song_cover(&song);
    let base = shell.images.theme(&url).unwrap_or(Color::hex(0x39394a));
    scene.fill(area, 0.0, Fill::Linear { from: (0.0, 0.0), to: (area.w, area.h), start: base.lerp(Color::WHITE, 0.12), end: base.lerp(Color::BLACK, 0.62) });
    let art = shell.images.get(&shell.backend, &url, 400.0, 400.0, SCALE);
    let picture = |scene: &mut Scene, at: Rect, corner: f32| {
        scene.soft(at.translate(0.0, 14.0), corner, 40.0, Color::BLACK.with_alpha(0.4));
        match art {
            Some(image) => scene.image(image, at, corner, 1.0),
            None => scene.fill(at, corner, Color::WHITE.with_alpha(0.12)),
        }
    };
    let (title, artist) = (song.title.clone(), song.artist_names());
    match line {
        Some(line) => {
            picture(scene, Rect::new(44.0, 44.0, 76.0, 76.0), 12.0);
            scene.text(text, &title, 136.0, 58.0, &bold(20.0, Color::WHITE).wrap(360.0).lines(1));
            scene.text(text, &artist, 136.0, 86.0, &font(16.0, Color::WHITE.with_alpha(0.7)).wrap(360.0).lines(1));
            let mut style = bold(58.0, Color::WHITE).tracking(-0.045).wrap(area.w - 88.0);
            style.line_height = 1.1;
            while style.size > 22.0 && text.measure(line, &style).1 > area.h - 260.0 {
                style.size *= 0.94;
            }
            let tall = text.measure(line, &style).1;
            scene.text(text, line, 44.0, 150.0 + (area.h - 230.0 - tall) * 0.5, &style);
        }
        None => {
            picture(scene, Rect::new(70.0, 62.0, 400.0, 400.0), 20.0);
            scene.text(text, &title, 40.0, 500.0, &bold(32.0, Color::WHITE).tracking(-0.03).wrap(460.0).lines(1).align(Align::Center));
            scene.text(text, &artist, 40.0, 546.0, &font(20.0, Color::WHITE.with_alpha(0.72)).wrap(460.0).lines(1).align(Align::Center));
        }
    }
    art.is_some() || url.is_empty()
}
