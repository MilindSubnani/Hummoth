// what's on the screen in words, for a keyboard that steps through it and for the phone's and the computer's own screen readers

use super::{Axis, Hit, Id, Ui};
use crate::gfx::{Color, Rect, Scene};

// something that can be pressed, and what a reader says for it
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub id: Id,
    pub rect: Rect,
    pub words: String,
    pub does: Does,
    // the scroll view it's in and the part of it that shows
    pub(crate) within: Option<(Id, Axis, Rect)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Press,
    Type,
    Slide,
    // only read out
    Say,
}

// what a button with nothing but a picture on it does
pub(crate) fn glyph(name: &str) -> &'static str {
    match name {
        "arrowLeft" => "Back",
        "arrowRight" => "Forward",
        "close" | "down" | "winClose" => "Close",
        "more" => "More",
        "play" => "Play",
        "pause" => "Pause",
        "next" => "Next song",
        "prev" => "Previous song",
        "shuffle" => "Shuffle",
        "repeat" | "repeatOne" => "Repeat",
        "heart" => "Love",
        "heartFilled" => "Loved",
        "settings" => "Settings",
        "download" => "Download",
        "dj" => "DJ",
        "plus" | "playlistAdd" => "Add",
        "check" => "Done",
        "search" | "searchFilled" => "Search",
        "home" | "homeFilled" => "Home",
        "library" | "libraryFilled" => "Library",
        "profile" => "You",
        "mic" => "Microphone",
        "vinyl" => "Play along",
        "volume" => "Volume",
        "mute" => "Muted",
        "edit" => "Edit",
        "trash" => "Delete",
        "list" => "Move",
        "queue" | "queueMusic" => "Up next",
        "lyrics" => "Lyrics",
        "share" => "Share",
        "expand" => "Full screen",
        "equaliser" => "Sound",
        "speaker" | "headphones" => "Speakers",
        "clock" => "Sleep timer",
        "winMin" => "Minimise",
        "winMax" | "winRestore" => "Maximise",
        "up" => "Up",
        "info" => "About",
        "link" => "Link",
        "bell" => "Notifications",
        "grid" => "Grid",
        "update" => "Refresh",
        _ => "",
    }
}

impl Ui {
    // starts or stops keeping the words, which costs a little every frame
    pub fn read_aloud(&mut self, on: bool) {
        self.reader = on;
        self.engine.reading = on || self.ring.is_some();
    }

    // everything on screen that a reader can stop at, top to bottom in the order it's drawn, without what a sheet lies over
    pub fn spoken(&self) -> Vec<Named> {
        // once a frame has ended its boxes have moved over
        let hits = if self.next_hits.is_empty() { &self.hits } else { &self.next_hits };
        let all = self.engine.names.borrow();
        all.iter().filter(|n| reachable(hits, n)).map(|n| Named { does: self.does(n), ..n.clone() }).filter(|n| n.does != Does::Say).collect()
    }

    fn does(&self, n: &Named) -> Does {
        if n.does == Does::Type {
            Does::Type
        } else if self.grabs.borrow().contains(&n.id) {
            Does::Slide
        } else if self.presses.borrow().contains(&n.id) || self.holds.borrow().contains(&n.id) {
            Does::Press
        } else {
            Does::Say
        }
    }

    // the keyboard's tab, on to the next thing or back to the one before once this frame is drawn
    pub fn step(&mut self, by: i32) {
        self.engine.reading = true;
        self.steps += by;
    }

    pub fn ring(&self) -> Option<Id> {
        self.ring
    }

    pub fn drop_ring(&mut self) {
        self.ring = None;
        self.engine.reading = self.reader;
    }

    // presses something without a pointer, on the next frame
    pub fn poke(&mut self, id: Id) {
        // pressing a slider means nothing without saying where
        if !self.grabs.borrow().contains(&id) {
            self.poked = Some(id);
        }
    }

    // opens the menu of something without a pointer
    pub fn poke_menu(&mut self, id: Id) {
        self.poked_menu = Some(id);
    }

    pub fn slides(&self, id: Id) -> bool {
        self.grabs.borrow().contains(&id)
    }

    // scrolls something into view, wherever it is in its list
    pub fn bring(&mut self, id: Id) {
        let found = self.engine.names.borrow().iter().find(|n| n.id == id).and_then(|n| n.within.map(|w| (n.rect, w)));
        let Some((r, (view, axis, seen))) = found else { return };
        let (from, until, start, end) = if axis == Axis::Y { (r.y, r.bottom(), seen.y, seen.bottom()) } else { (r.x, r.right(), seen.x, seen.right()) };
        let by = if from < start + 24.0 { from - start - 60.0 } else if until > end - 24.0 { until - end + 60.0 } else { 0.0 };
        if by != 0.0 {
            self.nudge_scroll(view, by);
        }
        self.moving = true;
    }

    // moves a slider a step without a pointer, on the next frame
    pub fn nudge(&mut self, id: Id, by: f32) {
        self.nudged = Some((id, by));
    }

    // how far this slider was nudged, -1 to 1
    pub fn nudged(&self, id: Id) -> f32 {
        self.nudging.filter(|n| n.0 == id).map_or(0.0, |n| n.1)
    }

    // the outline round what the keyboard is on, moved first when tab was pressed
    pub fn draw_ring(&mut self, scene: &mut Scene) {
        let steps = std::mem::take(&mut self.steps);
        if steps != 0 {
            let all = self.spoken();
            if all.is_empty() {
                // the words are only there from the next frame on
                self.steps = steps;
                self.moving = true;
                return;
            }
            let now = self.ring.and_then(|r| all.iter().position(|n| n.id == r));
            let to = match now {
                Some(at) => (at as i32 + steps).rem_euclid(all.len() as i32) as usize,
                None if steps > 0 => 0,
                None => all.len() - 1,
            };
            self.ring = Some(all[to].id);
            self.bring(all[to].id);
        }
        let Some(ring) = self.ring else { return };
        let Some(r) = self.engine.names.borrow().iter().find(|n| n.id == ring).map(|n| n.rect) else { return };
        let r = r.outset(3.0);
        scene.stroke(r, 14.0f32.min(r.h * 0.5), 3.5, Color::BLACK.with_alpha(0.6));
        scene.stroke(r, 14.0f32.min(r.h * 0.5), 2.0, Color::WHITE);
    }
}

// not under something drawn later, and in a scroll view that isn't, since a list's end can always be scrolled to
fn reachable(hits: &[Hit], n: &Named) -> bool {
    let shows = |r: Rect| {
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let mine = hits.iter().rposition(|h| h.id == n.id);
        let over = hits.iter().rposition(|h| h.scroll.is_none() && !h.passive && h.rect.contains(x, y));
        match (mine, over) {
            (Some(mine), Some(over)) if over > mine => { let o = hits[over].full; n.rect.outset(1.0).intersect(&o).w >= o.w - 0.5 && n.rect.outset(1.0).intersect(&o).h >= o.h - 0.5 }
            _ => true,
        }
    };
    match n.within {
        Some((_, _, seen)) if n.rect.intersect(&seen).is_empty() => shows(seen),
        Some((_, _, seen)) => shows(n.rect.intersect(&seen)),
        None => shows(n.rect),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::TextSystem;
    use crate::theme::{font, TEXT};
    use crate::ui::{col, icon, id, id_at, row, text};

    fn frame(ui: &mut Ui, texts: &mut TextSystem, covered: bool) -> (Vec<Named>, Vec<bool>) {
        let mut scene = Scene::new();
        scene.begin(300.0, 200.0, 1.0);
        ui.begin(0.0, 0.016);
        let pressed = (0..12).map(|i| ui.clicked(id_at("row", i))).chain([ui.clicked(id("x"))]).collect();
        let rows = (0..12).map(|i| row().id(id_at("row", i)).h(40.0).no_shrink().child(text(format!("Song {i}"), font(15.0, TEXT))));
        ui.render(&mut scene, texts, col().w_full().h_full().scroll_y(id("list")).children(rows), Rect::new(0.0, 40.0, 300.0, 160.0));
        ui.render(&mut scene, texts, row().id(id("x")).size(40.0, 40.0).child(icon("close", 20.0, TEXT)), Rect::new(0.0, 0.0, 40.0, 40.0));
        if covered {
            let _ = (ui.clicked(id("scrim")), ui.clicked(id("ok")));
            ui.render(&mut scene, texts, col().id(id("scrim")).w_full().h_full(), Rect::new(0.0, 0.0, 300.0, 200.0));
            ui.render(&mut scene, texts, row().id(id("ok")).size(80.0, 40.0).child(text("Fine", font(15.0, TEXT))), Rect::new(0.0, 0.0, 80.0, 40.0));
        }
        ui.draw_ring(&mut scene);
        let said = ui.spoken();
        ui.end();
        (said, pressed)
    }

    #[test]
    fn the_keyboard_reaches_everything_that_can_be_pressed() {
        let (mut ui, mut texts) = (Ui::new(), TextSystem::new());
        assert!(frame(&mut ui, &mut texts, false).0.is_empty(), "nothing is kept until it's wanted");
        ui.step(1);
        frame(&mut ui, &mut texts, false);
        let (said, _) = frame(&mut ui, &mut texts, false);
        assert_eq!((said.len(), said[0].words.as_str(), said[12].words.as_str()), (13, "Song 0", "Close"));
        assert_eq!(ui.ring(), Some(id_at("row", 0)));
        // far down the list, which scrolls to it, and pressed from there
        ui.step(9);
        frame(&mut ui, &mut texts, false);
        assert_eq!(ui.ring(), Some(id_at("row", 9)));
        assert!(ui.scrolls[&id("list")].target > 200.0);
        ui.poke(id_at("row", 9));
        assert_eq!(frame(&mut ui, &mut texts, false).1.iter().position(|p| *p), Some(9));
        assert!(!frame(&mut ui, &mut texts, false).1.iter().any(|p| *p));
        // under a sheet only the sheet is left
        let (said, _) = frame(&mut ui, &mut texts, true);
        assert_eq!(said.iter().map(|n| n.words.as_str()).collect::<Vec<_>>(), ["Fine"]);
    }
}
