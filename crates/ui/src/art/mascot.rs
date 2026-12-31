//! The mascot: the fur-coloured creature drawn by hand in `mangapoint-mc.ase`, and the calm little
//! scenes it stars in wherever the app has nothing to show yet or is waiting: asleep on a bookcase,
//! holding up a magnifying glass, with a cup of tea, going round a circle while something loads.
//!
//! The pixels are in `sprite.rs`. Everything here is SVG rectangles drawn from them, and the motion is
//! slow CSS (`art.css`): a one-pixel nod every few seconds, drifting steam, a glass that tilts. It uses the
//! app's own palette, so the pictures sit in the pages as if they were part of them.

use dioxus::prelude::*;
include!("mascot_markup.rs");

// ---- the pieces for the pages ---------------------------------------------------------------------------

/// The mascot asleep, for screens with nothing on them yet.
#[component]
pub fn Resting() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    rsx! {
        svg { class: "mascot scene rest", view_box: "0 0 64 66", role: "img", "aria-label": "The mascot, asleep",
            dangerous_inner_html: "{cached(&M, rest)}",
        }
    }
}

/// The mascot asleep on an empty shelf, for a Library with nothing in it.
#[component]
pub fn ShelfScene() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    rsx! {
        svg { class: "mascot scene shelf", view_box: "0 0 88 76", role: "img", "aria-label": "The mascot, asleep on a bookcase",
            dangerous_inner_html: "{cached(&M, shelf)}",
        }
    }
}

/// The mascot with a magnifying glass.
#[component]
pub fn SearchScene() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    rsx! {
        svg { class: "mascot scene search", view_box: "0 0 84 72", role: "img", "aria-label": "The mascot looking through a magnifying glass",
            dangerous_inner_html: "{cached(&M, search)}",
        }
    }
}

/// The mascot with a cup of tea, waiting.
#[component]
pub fn WaitingScene() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    rsx! {
        svg { class: "mascot scene waiting", view_box: "0 0 76 72", role: "img", "aria-label": "The mascot, waiting with a cup of tea",
            dangerous_inner_html: "{cached(&M, waiting)}",
        }
    }
}

/// The mascot among the websites it is looking through, for the first set-up.
#[component]
pub fn BrowsingScene() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    rsx! {
        svg { class: "mascot scene browse", view_box: "0 0 126 66", role: "img", "aria-label": "The mascot looking through websites",
            dangerous_inner_html: "{cached(&M, browsing)}",
        }
    }
}

/// The mascot with a parcel, for whatever is being brought up to date.
#[component]
pub fn UpdateScene() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    rsx! {
        svg { class: "mascot scene update", view_box: "0 0 82 68", role: "img", "aria-label": "The mascot with a parcel",
            dangerous_inner_html: "{cached(&M, updating)}",
        }
    }
}

/// The mascot walking along a road, seen from the side, for the first start.
#[component]
pub fn Walking() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    let markup = cached(&M, walking);
    rsx! {
        div { class: "walker",
            svg { class: "mascot scene walk", view_box: "0 0 128 44", role: "img", "aria-label": "The mascot walking along a road",
                dangerous_inner_html: "{markup}",
            }
        }
    }
}

/// The mascot, resting calmly in a small place (a line of text, a box that is waiting).
#[component]
pub fn Idle() -> Element {
    static M: OnceLock<String> = OnceLock::new();
    fn make() -> String {
        mascot(0, 0, Eyes::Open)
    }
    rsx! {
        svg { class: "mascot m-idle", view_box: "0 0 44 57", "aria-hidden": "true", dangerous_inner_html: "{cached(&M, make)}" }
    }
}

/// Something is loading: the mascot goes round and round a dotted circle, staying upright. `size` is the
/// width of the whole in pixels.
#[component]
pub fn Loader(#[props(default = 120)] size: u32) -> Element {
    static M: OnceLock<String> = OnceLock::new();
    fn make() -> String {
        mascot(0, 0, Eyes::Open)
    }
    rsx! {
        span { class: "mloader", style: "--m: {size}px", role: "img", "aria-label": "Loading",
            span { class: "m-orbit",
                svg { class: "mascot", view_box: "0 0 44 57", "aria-hidden": "true", dangerous_inner_html: "{cached(&M, make)}" }
            }
        }
    }
}

/// The mascot on a toast, with a mark for how it went: `look` is "success", "warning" or "error".
#[component]
pub fn ToastMascot(look: String) -> Element {
    static M: OnceLock<String> = OnceLock::new();
    fn make() -> String {
        half_markup()
    }
    let badge = match look.as_str() {
        "success" => "check",
        "warning" => "triangle-alert",
        _ => "x",
    };
    rsx! {
        span { class: "toast-mascot {look}",
            svg { class: "mascot", view_box: "0 0 22 29", "aria-hidden": "true", dangerous_inner_html: "{cached(&M, make)}" }
            span { class: "toast-badge", super::super::widgets::Icon { name: badge, size: 12 } }
        }
    }
}

// ---- the icon ---------------------------------------------------------------------------------------------

/// The app's icon as RGBA pixels: the mascot on a dark rounded square, `scale` screen pixels for each of the
/// drawing's 64 by 64.
pub fn icon_rgba(scale: usize) -> (Vec<u8>, u32, u32) {
    const GRID: usize = 64;
    // Where the drawing sits on its canvas (it was drawn there).
    const AT: (usize, usize) = (10, 7);
    let side = GRID * scale;
    let mut rgba = vec![0u8; side * side * 4];
    let radius = 14.0f32;
    let put = |rgba: &mut Vec<u8>, gx: usize, gy: usize, c: (u8, u8, u8)| {
        for dy in 0..scale {
            for dx in 0..scale {
                let i = ((gy * scale + dy) * side + gx * scale + dx) * 4;
                rgba[i..i + 4].copy_from_slice(&[c.0, c.1, c.2, 255]);
            }
        }
    };
    for gy in 0..GRID {
        for gx in 0..GRID {
            // The corners of the square are cut away.
            let (cx, cy) = (gx as f32 + 0.5, gy as f32 + 0.5);
            let (ex, ey) = ((radius - cx).max(cx - (GRID as f32 - radius)).max(0.0), (radius - cy).max(cy - (GRID as f32 - radius)).max(0.0));
            if ex > 0.0 && ey > 0.0 && (ex * ex + ey * ey).sqrt() > radius {
                continue;
            }
            put(&mut rgba, gx, gy, (0x1e, 0x19, 0x16));
        }
    }
    let hex = |c: &str| {
        let n = u32::from_str_radix(&c[1..], 16).unwrap_or(0);
        ((n >> 16) as u8, (n >> 8) as u8, n as u8)
    };
    for (y, row) in BODY.iter().enumerate() {
        for (x, letter) in row.chars().enumerate() {
            let c = color(letter);
            let (gx, gy) = (AT.0 + x, AT.1 + y);
            if c != "none" && gx < GRID && gy < GRID {
                put(&mut rgba, gx, gy, hex(c));
            }
        }
    }
    for &(x, y) in &EYES_CLOSED {
        put(&mut rgba, AT.0 + x as usize, AT.1 + y as usize, (0, 0, 0));
    }
    (rgba, side as u32, side as u32)
}

/// The scenes as markup, for the gallery test.
#[cfg(test)]
pub(super) fn rest_markup() -> String { rest() }
#[cfg(test)]
pub(super) fn shelf_markup() -> String { shelf() }
#[cfg(test)]
pub(super) fn search_markup() -> String { search() }
#[cfg(test)]
pub(super) fn waiting_markup() -> String { waiting() }
#[cfg(test)]
pub(super) fn browsing_markup() -> String { browsing() }
#[cfg(test)]
pub(super) fn updating_markup() -> String { updating() }
#[cfg(test)]
pub(super) fn walking_markup() -> String { walking() }
#[cfg(test)]
pub(super) fn loader_markup() -> String { mascot(0, 0, Eyes::Open) }
/// Delighted, for the website's home page when it is pointed at: the drawing at (10, 6) like the resting one,
/// with its eyes open (a glint in each) and its smile open.
#[cfg(test)]
pub(super) fn delighted_markup() -> String {
    let mut rows: Vec<Vec<u8>> = BODY.iter().map(|r| r.as_bytes().to_vec()).collect();
    rows[23][17..=26].fill(b'k'); // the top of the open mouth
    rows[24][17..=26].fill(b'e'); // inside it
    rows[25][18..=25].fill(b'e');
    rows[25][20..=23].fill(b'c'); // the tongue
    let rows: Vec<String> = rows.into_iter().map(|r| String::from_utf8(r).unwrap_or_default()).collect();
    let mut eyes = String::new();
    for (x, y, w, h) in EYES_OPEN {
        rect(&mut eyes, x, y, w, h, LINE);
        rect(&mut eyes, x, y, 1, 1, FUR);
    }
    format!(
        "<g transform=\"translate(10 6)\"><g class=\"m-body\">{}</g><g class=\"m-head\">{}<g class=\"m-eyes\">{eyes}</g></g></g>",
        rows_markup(&rows, NECK, rows.len()),
        rows_markup(&rows, 0, NECK),
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawing_is_whole_and_in_the_apps_colours() {
        assert_eq!(BODY.len(), 57);
        assert!(BODY.iter().all(|r| r.len() == 44));
        assert!(BODY.iter().all(|r| r.chars().all(|c| ".kfcde".contains(c))));
        assert_eq!(HALF.len(), 29);
        assert!(HALF.iter().all(|r| r.len() == 22));
    }

    #[test]
    fn the_eyes_are_where_the_face_has_room_for_them() {
        for &(x, y) in &EYES_CLOSED {
            assert_eq!(BODY[y as usize].as_bytes()[x as usize] as char, 'f', "{x},{y} is fur once the eyes are taken out");
        }
        for (x, y, w, h) in EYES_OPEN {
            for dy in 0..h {
                for dx in 0..w {
                    assert_eq!(BODY[(y + dy) as usize].as_bytes()[(x + dx) as usize] as char, 'f');
                }
            }
        }
    }

    #[test]
    fn every_scene_is_drawn_and_has_its_motion() {
        for (name, svg, classes) in [
            ("rest", rest(), &["m-head", "m-eyes"][..]),
            ("shelf", shelf(), &["m-head", "m-body"][..]),
            ("search", search(), &["m-glass", "look-blink"][..]),
            ("waiting", waiting(), &["m-steam s0", "m-steam s2"][..]),
            ("browsing", browsing(), &["m-window w2", "m-lit"][..]),
            ("updating", updating(), &["m-drop"][..]),
            ("walking", walking(), &["m-road", "m-hills", "m-step one", "m-step pass", "m-step two"][..]),
        ] {
            for class in classes {
                assert!(svg.contains(&format!("class=\"{class}\"")) || svg.contains(class), "{name}: {class}");
            }
        }
    }

    #[test]
    fn the_icon_is_the_mascot_on_a_rounded_square() {
        let (rgba, w, h) = icon_rgba(4);
        assert_eq!((w, h), (256, 256));
        let alpha = |x: usize, y: usize| rgba[(y * 256 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "the corners are cut");
        assert_eq!(alpha(128, 4), 255, "the middle of the top edge is the square");
        let px = |x: usize, y: usize| &rgba[(y * 256 + x) * 4..(y * 256 + x) * 4 + 3];
        assert_eq!(px(129, 69), &[0xaa, 0x8d, 0x7e], "the fur of the face");
    }
}
