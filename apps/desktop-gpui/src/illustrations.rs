//! The desktop and browser use the same sprite rows, shapes and icon paths.
//! Rasterize each layer once. The road and hills scroll at independent rates.
use super::*;
use std::sync::OnceLock;
#[rustfmt::skip]
#[path = "../../../crates/ui/src/art/icons.rs"]
mod icons;
#[rustfmt::skip]
#[path = "../../../crates/ui/src/art/sprite.rs"]
#[allow(dead_code)]
mod sprite;

pub fn icon(name: &str, color: u32, side: f32) -> Svg {
    let paths = icons::body(name).expect("unknown Lucide icon");
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
    );
    svg()
        .data(data.as_bytes())
        .size(px(side))
        .text_color(rgb(color))
}

#[allow(dead_code)]
mod drawing {
    include!("../../../crates/ui/src/art/mascot_markup.rs");

    pub fn hills() -> String {
        let mut out = String::new();
        for x in 0..256 {
            let a = std::f32::consts::TAU * x as f32 / 128.;
            let h = (7. + 3. * (2. * a).sin() + 2. * (3. * a + 1.).sin()).round() as i32;
            rect(&mut out, x, 29 - h, 1, h, WOOD);
        }
        out
    }
    pub fn step(i: usize) -> String {
        let rows = match i {
            0 => &SIDE_STRIDE,
            2 => &SIDE_STRIDE_FAR,
            _ => &SIDE_PASS,
        };
        rows_markup(rows, 0, rows.len())
    }
    pub fn case(nod: bool) -> String {
        let s = shelf();
        if nod {
            s.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#)
        } else {
            s
        }
    }
    pub fn websites(lit: usize, nod: bool, blink: bool) -> String {
        let mut s = browsing();
        for i in 0..3 {
            let opacity = if i == lit { 1 } else { 0 };
            s = s.replacen(r#"class="m-lit""#, &format!("opacity=\"{opacity}\""), 1);
        }
        let hidden = if blink { "look-open" } else { "look-blink" };
        s = s.replace(&format!("class=\"m-eyes {hidden}\""), "opacity=\"0\"");
        if nod {
            s = s.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#);
        }
        s
    }
}
fn layer(w: u32, h: u32, paths: String) -> Arc<Image> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {w} {h}" shape-rendering="crispEdges">{paths}</svg>"#,
        w * 4,
        h * 4
    );
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

pub fn walker(ms: u64, width: f32) -> Div {
    static HILLS: OnceLock<Arc<Image>> = OnceLock::new();
    static STEPS: [OnceLock<Arc<Image>>; 3] = [const { OnceLock::new() }; 3];
    let index = [0, 1, 2, 1][(ms / 700 % 4) as usize];
    let hill = HILLS.get_or_init(|| layer(256, 29, drawing::hills()));
    let step = STEPS[index].get_or_init(|| layer(24, 31, drawing::step(index)));
    let scale = width / 128.;
    let unit = |x: f32| px((x * scale).round());
    let road = (ms / 200 % 14) as f32;
    div()
        .relative()
        .overflow_hidden()
        .flex_none()
        .w(px(width))
        .h(unit(44.))
        .child(
            img(hill.clone())
                .absolute()
                .left(unit(-(((ms / 500) % 128) as f32)))
                .top_0()
                .w(unit(256.))
                .h(unit(29.)),
        )
        .child(
            div()
                .absolute()
                .top(unit(29.))
                .bottom_0()
                .w_full()
                .bg(rgb(scene::SUB))
                .border_t(unit(1.))
                .border_color(black()),
        )
        .children((0..11).map(|i| {
            div()
                .absolute()
                .top(unit(38.))
                .left(unit(i as f32 * 14. - road))
                .w(unit(7.))
                .h(unit(1.))
                .bg(rgb(scene::INK))
        }))
        .child(
            img(step.clone())
                .absolute()
                .top(unit(if index == 1 { 4. } else { 5. }))
                .left(unit(52.))
                .w(unit(24.))
                .h(unit(31.)),
        )
        .children([false, true].map(|right| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(0.14))
                .when(right, |e| e.right_0())
                .when(!right, |e| e.left_0())
                .bg(linear_gradient(
                    if right { 270. } else { 90. },
                    linear_color_stop(rgb(scene::BG), 0.),
                    linear_color_stop(rgba(scene::BG << 8), 1.),
                ))
        }))
}
pub fn browsing(ms: u64, width: f32) -> Div {
    static ASSETS: [OnceLock<Arc<Image>>; 12] = [const { OnceLock::new() }; 12];
    let lit = (ms / 3000 % 3) as usize;
    let nod = ms / 3000 % 2 == 1;
    let blink = (6440..6720).contains(&(ms % 7000));
    let index = lit * 4 + usize::from(nod) * 2 + usize::from(blink);
    let asset = ASSETS[index].get_or_init(|| layer(126, 66, drawing::websites(lit, nod, blink)));
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(width * 66. / 126.))
        .child(img(asset.clone()).size_full())
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(relative(0.16))
                .bg(linear_gradient(
                    0.,
                    linear_color_stop(rgb(scene::BG), 0.),
                    linear_color_stop(rgba(scene::BG << 8), 1.),
                )),
        )
}
pub fn shelf(ms: u64) -> Img {
    static ASSETS: [OnceLock<Arc<Image>>; 2] = [const { OnceLock::new() }; 2];
    let i = (ms / 3000 % 2) as usize;
    let art = ASSETS[i].get_or_init(|| layer(88, 76, drawing::case(i == 1)));
    img(art.clone()).flex_none().w(px(290.)).h(px(250.))
}
