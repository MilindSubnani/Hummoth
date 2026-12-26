// eight small pictures to be known by, drawn by the app so nobody has to go looking for a photo

use resvg::{tiny_skia, usvg};
use std::path::PathBuf;

pub(super) const COUNT: usize = 8;
pub(super) const SIDE: u32 = 256;

const COLOURS: [[&str; 3]; COUNT] = [
    ["#3b0f3d", "#ff6f91", "#ffd0b0"],
    ["#07304a", "#2fb8a6", "#ffe9b8"],
    ["#4a1206", "#ff8a45", "#ffd88a"],
    ["#1d1550", "#8b7bff", "#ffc4e4"],
    ["#0d3b2a", "#7fd069", "#f6f3c0"],
    ["#4a0f2a", "#ffb03b", "#ff5f7a"],
    ["#0d2350", "#5fb2ff", "#ffb7a0"],
    ["#3a2208", "#ffd05a", "#fff1d8"],
];

fn svg(i: usize) -> String {
    let [deep, mid, light] = COLOURS[i % COUNT];
    let shape = match i % 4 {
        // rings off centre, like a record leaning away
        0 => (0..7).map(|k| format!(r#"<circle cx="{}" cy="{}" r="{}" stroke="{}" stroke-width="7" fill="none"/>"#, 128 + k * 5, 132 - k * 4, 18 + k * 21, if k % 3 == 1 { light } else { mid })).collect::<String>(),
        // a sun going down behind waves
        1 => {
            let sun = format!(r#"<circle cx="128" cy="112" r="54" fill="{light}"/>"#);
            (0..5).fold(sun, |all, k| {
                let y = 134 + k * 26;
                all + &format!(r#"<path d="M-10 {y} q35 -24 70 0 t70 0 t70 0 t70 0 V280 H-10 Z" fill="{}" opacity="{}"/>"#, if k % 2 == 0 { mid } else { deep }, 0.72 + 0.07 * k as f32)
            })
        }
        // petals round a middle
        2 => (0..8).map(|k| format!(r#"<ellipse cx="128" cy="70" rx="25" ry="56" fill="{}" opacity="0.86" transform="rotate({} 128 128)"/>"#, if k % 2 == 0 { mid } else { light }, k * 45)).collect::<String>() + &format!(r#"<circle cx="128" cy="128" r="23" fill="{deep}"/>"#),
        // the moth's own wings
        _ => (0..6).map(|k| {
            let r = 26 + k * 17;
            let ink = if k % 3 == 1 { light } else { mid };
            format!(r#"<path d="M{a} {t} A{r} {r} 0 0 1 {a} {b} M{c} {t} A{r} {r} 0 0 0 {c} {b}" stroke="{ink}" stroke-width="8" stroke-linecap="round" fill="none"/>"#, a = 134 + r / 2, c = 122 - r / 2, t = 128 - r * 4 / 5, b = 128 + r * 4 / 5)
        }).collect::<String>() + &format!(r#"<rect x="121" y="86" width="14" height="84" rx="7" fill="{light}"/>"#),
    };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"><rect width="256" height="256" fill="{deep}"/>{shape}</svg>"#)
}

pub(super) fn draw(i: usize) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(&svg(i), &usvg::Options::default()).ok()?;
    let mut picture = tiny_skia::Pixmap::new(SIDE, SIDE)?;
    let k = SIDE as f32 / 256.0;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut picture.as_mut());
    Some(picture)
}

// kept as a file like any chosen photo, so a paired phone gets it too
pub(super) fn save(i: usize) -> Option<PathBuf> {
    let folder = mochy_core::profiles::data_dir(&mochy_core::profiles::load().active);
    std::fs::create_dir_all(&folder).ok()?;
    let to = folder.join(format!("face-{i}.png"));
    draw(i)?.save_png(&to).ok()?;
    Some(to)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_face_draws_something_of_its_own() {
        let all: Vec<Vec<u8>> = (0..super::COUNT).map(|i| super::draw(i).expect("draws").take()).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.chunks_exact(4).any(|p| p != &a[..4]), "face {i} is blank");
            assert!(all.iter().skip(i + 1).all(|b| a != b));
        }
    }
}
