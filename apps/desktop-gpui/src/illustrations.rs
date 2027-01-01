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

use drawing as mascot;
#[rustfmt::skip]
#[path = "../../../crates/ui/src/art/placeholder.rs"]
mod placeholder;

fn placeholder_svg(nod: bool, blink: bool) -> String {
    let mut art = placeholder::svg()
        .replacen("<svg ", r#"<svg width="320" height="480" "#, 1)
        .replace(
            if blink {
                r#"class="look-open""#
            } else {
                r#"class="look-blink""#
            },
            r#"opacity="0""#,
        );
    if nod {
        art = art.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#);
    }
    art
}

/// A shared GPU image, including while a remote poster is still in flight.
pub fn placeholder() -> Img {
    static ART: OnceLock<Arc<Image>> = OnceLock::new();
    let art = ART.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            placeholder_svg(false, false).into_bytes(),
        ))
    });
    img(art.clone()).size_full().object_fit(ObjectFit::Cover)
}

/// Cache at most four discrete poses. The asset worker parses each SVG
/// once while the same texture is reused by every visible poster.
pub struct PosterSprite;

impl Asset for PosterSprite {
    type Source = (bool, bool);
    type Output = Arc<RenderImage>;
    fn load(
        (nod, blink): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            renderer
                .render_single_frame(placeholder_svg(nod, blink).as_bytes(), 1.)
                .expect("bundled poster illustration")
        }
    }
}

pub fn poster_frame(ms: u64) -> ((bool, bool), u64) {
    let eyes = ms % 7000;
    let next = match eyes {
        0..6441 => 6441,
        6441..6721 => 6721,
        _ => 13441,
    };
    (
        (ms % 6000 >= 3000, (6441..6721).contains(&eyes)),
        (3000 - ms % 3000).min(next - eyes),
    )
}

pub fn cover(source: impl Into<ImageSource>) -> Img {
    img(source)
        .object_fit(ObjectFit::Cover)
        .with_loading(|| placeholder().into_any_element())
        .with_fallback(|| placeholder().into_any_element())
}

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

    pub fn parcel(nod: bool) -> String {
        let art = updating();
        let (body, _) = art.split_once(r#"<g class="m-drop">"#).unwrap();
        if nod {
            body.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#)
        } else {
            body.to_owned()
        }
    }
    pub fn parcel_arrow() -> String {
        updating()
            .split_once(r#"<g class="m-drop">"#)
            .unwrap()
            .1
            .trim_end_matches("</g>")
            .to_owned()
    }
    pub fn landscape() -> String {
        hills()
    }
    pub fn step(i: usize) -> String {
        let rows = match i {
            0 => &SIDE_STRIDE,
            2 => &SIDE_STRIDE_FAR,
            _ => &SIDE_PASS,
        };
        rows_markup(rows, 0, rows.len())
    }
    pub fn resting(nod: bool) -> String {
        let s = rest();
        if nod {
            s.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#)
        } else {
            s
        }
    }

    pub fn case(nod: bool) -> String {
        let s = shelf();
        if nod {
            s.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#)
        } else {
            s
        }
    }
    pub fn tea(nod: bool) -> String {
        let mut art = waiting().replace(r#"class="m-steam"#, r#"opacity="0" class="m-steam"#);
        if nod {
            art = art.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#);
        }
        art
    }
    pub fn steam() -> String {
        let mut wisp = String::new();
        rect(&mut wisp, 0, 0, 1, 3, FUR);
        rect(&mut wisp, 1, 3, 1, 3, FUR);
        wisp
    }
    pub fn idle(nod: bool, blink: bool) -> String {
        let mut art = mascot(0, 0, Eyes::Open);
        let hidden = if blink { "look-open" } else { "look-blink" };
        art = art.replace(&format!(r#"class="m-eyes {hidden}""#), r#"opacity="0""#);
        if nod {
            art = art.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#);
        }
        art
    }
    pub fn search_body(nod: bool, blink: bool) -> String {
        let mut body = posed(4, 8, Eyes::Open, Lift::Right, &[], "");
        let hidden = if blink { "look-open" } else { "look-blink" };
        body = body.replace(&format!(r#"class="m-eyes {hidden}""#), r#"opacity="0""#);
        if nod {
            body = body.replace(r#"class="m-head""#, r#"transform="translate(0 1)""#);
        }
        body
    }
    pub fn search_arm() -> String {
        format!(
            r#"<g transform="translate(4 8)">{}</g>"#,
            arm(RIGHT_SHOULDER, (47., 36.))
        )
    }

    // GPUI transforms a monochrome vector about its centre. Split the original
    // pixel art into three masks once, centring the drawing on the paw.
    pub fn glass_layers() -> [String; 3] {
        let art = glass(48, 14);
        [LINE, FUR, CHEEK].map(|color| {
            let mut pixels = art.replace(color,"white");
            for other in [LINE,FUR,CHEEK] {
                pixels = pixels.replace(other,"black");
            }
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 64 64" shape-rendering="crispEdges"><defs><mask id="channel">{pixels}</mask></defs><rect width="64" height="64" fill="white" mask="url(#channel)"/></svg>"#)
        })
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
    let hill = HILLS.get_or_init(|| layer(256, 29, drawing::landscape()));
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
        .child(bottom_fade())
}
pub fn resting(ms: u64) -> Div {
    resting_on(ms, scene::BG)
}

pub fn resting_on(ms: u64, background: u32) -> Div {
    static ART: [OnceLock<Arc<Image>>; 2] = [OnceLock::new(), OnceLock::new()];
    let nod = ms / 3000 % 2 == 1;
    let art = ART[nod as usize].get_or_init(|| layer(64, 66, drawing::resting(nod)));
    div()
        .relative()
        .flex_none()
        .w(px(120.))
        .h(px(123.75))
        .child(img(art.clone()).size_full())
        .child(fade_to(background))
}

pub fn shelf(ms: u64) -> Img {
    static ASSETS: [OnceLock<Arc<Image>>; 2] = [const { OnceLock::new() }; 2];
    let i = (ms / 3000 % 2) as usize;
    let art = ASSETS[i].get_or_init(|| layer(88, 76, drawing::case(i == 1)));
    img(art.clone()).flex_none().w(px(290.)).h(px(250.))
}

/// Keep the mascot at its two pixel poses. Only the three wisps move between poses.
pub fn tea(ms: u64) -> Div {
    static ART: [OnceLock<Arc<Image>>; 2] = [const { OnceLock::new() }; 2];
    static WISP: OnceLock<Arc<Image>> = OnceLock::new();
    let i = (ms / 3000 % 2) as usize;
    let cup = ART[i].get_or_init(|| layer(76, 72, drawing::tea(i == 1)));
    let pixel = 220. / 76.;
    let mut view = div()
        .relative()
        .flex_none()
        .w(px(220.))
        .h(px(72. * pixel))
        .child(img(cup.clone()).size_full());
    for (index, x) in [56., 59., 62.].into_iter().enumerate() {
        let Some(age) = ms.checked_sub(index as u64 * 1500) else {
            continue;
        };
        let phase = (age % 4500) as f32 / 4500.;
        let ease = |t| scene::ease(t, [0., 0., 0.58, 1.]);
        let y = 32. - 9. * ease(phase);
        let opacity = if phase < 0.3 {
            ease(phase / 0.3)
        } else {
            1. - ease((phase - 0.3) / 0.7)
        };
        let wisp = WISP.get_or_init(|| layer(2, 6, drawing::steam()));
        view = view.child(
            img(wisp.clone())
                .absolute()
                .left(px(x * pixel))
                .top(px(y * pixel))
                .w(px(2. * pixel))
                .h(px(6. * pixel))
                .opacity(opacity * 0.85),
        );
    }
    view.child(bottom_fade())
}

fn bottom_fade() -> Div {
    fade_to(scene::BG)
}

fn fade_to(background: u32) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .h(relative(0.16))
        .bg(linear_gradient(
            0.,
            linear_color_stop(rgb(background), 0.),
            linear_color_stop(rgba(background << 8), 1.),
        ))
}

pub fn idle(ms: u64) -> Img {
    static ART: [OnceLock<Arc<Image>>; 4] = [const { OnceLock::new() }; 4];
    let nod = ms / 3000 % 2 == 1;
    let blink = (6440..6720).contains(&(ms % 7000));
    let i = usize::from(nod) * 2 + usize::from(blink);
    let art = ART[i].get_or_init(|| layer(44, 57, drawing::idle(nod, blink)));
    img(art.clone())
        .flex_none()
        .w(px(96.))
        .h(px(96. * 57. / 44.))
}

/// The dotted track stays fixed. Only the centre of the upright sprite moves.
pub fn loader(ms: u64, side: f32) -> Div {
    let angle = std::f32::consts::TAU * ((ms % 4000) as f32 / 4000.);
    let width = side * 0.28;
    let height = width * 57. / 44.;
    div().debug_selector(||"loading-mascot".into()).relative().flex_none().size(px(side))
        .child(svg().size_full().text_color(rgb(0x5a4739)).data(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120"><circle cx="60" cy="60" r="35" stroke="white" stroke-width="2" stroke-dasharray="6.11 6.11" fill="none"/></svg>"#))
        .child(idle(ms).absolute()
            .w(px(width)).h(px(height))
            .left(px((0.5 + angle.sin()*0.3)*side - width*0.5))
            .top(px((0.5 - angle.cos()*0.3)*side - height*0.5)))
}

pub fn magnifier(ms: u64, animate: bool, width: f32) -> Div {
    static BODY: [OnceLock<Arc<Image>>; 4] = [const { OnceLock::new() }; 4];
    static ARM: OnceLock<Arc<Image>> = OnceLock::new();
    static MASKS: OnceLock<[String; 3]> = OnceLock::new();
    let nod = ms / 3000 % 2 == 1;
    let blink = (6440..6720).contains(&(ms % 7000));
    let body = BODY[usize::from(nod) * 2 + usize::from(blink)]
        .get_or_init(|| layer(84, 72, drawing::search_body(nod, blink)));
    let paw = ARM.get_or_init(|| layer(84, 72, drawing::search_arm()));
    let phase = 1. - ((ms % 9000) as f32 / 4500. - 1.).abs();
    let angle = if animate {
        -4. + 9. * scene::ease(phase, [0.42, 0., 0.58, 1.])
    } else {
        0.
    };
    let pixel = width / 84.;
    div()
        .debug_selector(|| "empty-search".into())
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(pixel * 72.))
        .child(img(body.clone()).size_full())
        .children(
            MASKS
                .get_or_init(drawing::glass_layers)
                .iter()
                .zip([0, scene::INK, scene::SUB])
                .map(|(art, color)| {
                    svg()
                        .data(art.as_bytes())
                        .text_color(rgb(color))
                        .absolute()
                        .left(px(19. * pixel))
                        .top(px(12. * pixel))
                        .size(px(64. * pixel))
                        .with_transformation(Transformation::rotate(radians(angle.to_radians())))
                }),
        )
        .child(img(paw.clone()).absolute().inset_0().size_full())
}

pub fn portrait() -> Img {
    static ART: OnceLock<Arc<Image>> = OnceLock::new();
    let art = ART.get_or_init(|| layer(22, 29, drawing::half_markup()));
    img(art.clone()).size_full()
}

/// Only the arrow moves continuously. The two head poses and the arrow
/// reuse the same three cached images throughout the update.
pub fn parcel(ms: u64) -> Div {
    static BODY: [OnceLock<Arc<Image>>; 2] = [const { OnceLock::new() }; 2];
    static DROP: OnceLock<Arc<Image>> = OnceLock::new();
    let nod = ms / 3000 % 2 == 1;
    let body = BODY[usize::from(nod)].get_or_init(|| layer(82, 68, drawing::parcel(nod)));
    let arrow = DROP.get_or_init(|| layer(82, 68, drawing::parcel_arrow()));
    let t = (ms % 4500) as f32 / 2250.;
    let shift = -2. + 6. * scene::ease(t.min(2. - t), [0.42, 0., 0.58, 1.]);
    let unit = 150. / 82.;
    div()
        .relative()
        .w(px(150.))
        .h(px(68. * unit))
        .flex_none()
        .child(img(body.clone()).size_full())
        .child(
            img(arrow.clone())
                .absolute()
                .left_0()
                .top(px(shift * unit))
                .size_full(),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .w_full()
                .h(relative(0.16))
                .bg(linear_gradient(
                    0.,
                    linear_color_stop(rgb(scene::SUB), 0.),
                    linear_color_stop(rgba(scene::SUB << 8), 1.),
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::poster_frame;

    #[test]
    fn missing_cover_wakes_only_at_an_eye_or_head_change() {
        let mut at = 0;
        for expected in [3000, 6000, 6441, 6721, 9000, 12000, 13441, 13721, 15000] {
            let (pose, delay) = poster_frame(at);
            assert_eq!(at + delay, expected);
            assert_eq!(poster_frame(expected - 1), (pose, 1));
            assert_ne!(poster_frame(expected).0, pose);
            at = expected;
        }
        assert_eq!(poster_frame(6441).0, (false, true));
        assert_eq!(poster_frame(6721).0, (false, false));
    }
}
