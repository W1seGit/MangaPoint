//! Small page diagrams for the Edit panel. Store the vector sources once,
//! independent of the current page, theme animation or scroll position.
use super::*;
use std::{collections::HashMap, sync::OnceLock};

fn sheet(w: f32, h: f32, x: f32, y: f32) -> String {
    // Project the corners onto the 140 degree gradient. Non-square pages
    // keep the same slope as the spread and strip illustrations.
    let (dx, dy) = (0.642788, 0.766044);
    let r = ((w - 2.) * dx + (h - 2.) * dy) / 2.;
    let (u, v) = (dx * r, dy * r);
    let (sx, sy) = (x - w * 0.5 + 0.5, y - h * 0.5 + 0.5);
    let (width, height) = (w - 1., h - 1.);
    format!(
        r##"<defs><linearGradient id="paper" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">
        <stop offset=".25" stop-color="#e8e8e8"/><stop offset=".26" stop-color="#555"/>
        <stop offset=".34" stop-color="#555"/><stop offset=".35" stop-color="#cfcfcf"/>
        <stop offset=".64" stop-color="#cfcfcf"/><stop offset=".65" stop-color="#777"/>
        <stop offset=".74" stop-color="#777"/><stop offset=".75" stop-color="#e8e8e8"/>
        </linearGradient></defs><rect x="{sx}" y="{sy}" width="{width}" height="{height}" rx="1.5" fill="url(#paper)" stroke="#8a8a8a"/>"##,
        x - u,
        y - v,
        x + u,
        y + v
    )
}

fn pages(name: &str) -> String {
    let single = |w, h| sheet(w, h, 32., 20.);
    let pair = |w: f32, h| {
        let page = single(w, h);
        let other = page.replace("paper", "right");
        let dx = (w + 4.) / 2.;
        format!(
            r#"<g transform="translate(-{dx})">{page}</g><g transform="translate({dx})">{other}</g>"#
        )
    };
    let strip = |w, step: f32, y| {
        let page = sheet(w, 17., 32., y);
        let above = page.replace("paper", "above");
        let below = page.replace("paper", "below");
        format!(
            r#"<g transform="translate(0 -{step})">{above}</g>{page}<g transform="translate(0 {step})">{below}</g>"#
        )
    };
    match name {
        "auto" => format!(
            "{}{}",
            sheet(19., 32., 23.5, 20.),
            sheet(13., 39., 43.5, 20.).replace("paper", "tall")
        ),
        "pages" | "whole" => single(19., 32.),
        "strip" => strip(24., 19., 20.),
        "split" => pair(21., 29.),
        "rotate" => format!(
            r#"<g transform="rotate(90,32,20)">{}</g>"#,
            single(27., 36.)
        ),
        "fit" => single(49., 25.),
        "portrait" => single(22., 34.),
        "landscape" => single(40., 26.),
        "rtl" | "ltr" => pair(19., 32.),
        "trim" => {
            single(19., 32.)
                + r##"<rect x="26" y="7.5" width="12" height="25" fill="none" stroke="#3b2f2a" stroke-width="3"/>"##
        }
        "manual" => {
            single(19., 32.)
                + r##"<rect x="20" y="2.5" width="24" height="35" fill="none" stroke="black" stroke-opacity=".6" stroke-width="4"/><rect x="23" y="5.5" width="18" height="29" fill="none" stroke="white" stroke-width="2"/>"##
        }
        "cutquiet" => strip(30., 20., 20.),
        "cutrepeat" => {
            let page = single(30., 17.);
            let above = page.replace("paper", "above");
            let below = page.replace("paper", "below");
            format!(
                r##"<g transform="translate(0 -14)">{above}</g><g transform="translate(0 -3)">{page}</g><g transform="translate(0 14)">{below}</g><rect x="17.5" y="8.5" width="29" height="6" fill="#e4b341"/>"##
            )
        }
        _ => unreachable!(),
    }
}

fn page_art(name: &str) -> Arc<Image> {
    static CACHE: OnceLock<HashMap<&'static str, Arc<Image>>> = OnceLock::new();
    CACHE.get_or_init(|| ["auto","pages","whole","strip","split","rotate","fit","portrait","landscape","rtl","ltr","trim","manual","cutquiet","cutrepeat"].into_iter().map(|key| {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="192" height="120" viewBox="0 0 64 40">{}</svg>"#, pages(key));
        (key, Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())))
    }).collect())[name].clone()
}

pub(super) fn diagram(name: &str) -> Div {
    let mut preview = div()
        .relative()
        .flex_none()
        .h(px(40.))
        .w(px(64.))
        .max_w_full()
        .overflow_hidden()
        .child(
            img(page_art(name))
                .size_full()
                .object_fit(ObjectFit::Contain),
        );
    if matches!(name, "rtl" | "ltr") {
        preview = preview.child(
            div()
                .absolute()
                .bottom(px(-2.))
                .w_full()
                .bg(rgb(SUB))
                .text_size(px(19.))
                .line_height(px(17.))
                .font_weight(FontWeight::BOLD)
                .child(if name == "rtl" { "2 ← 1" } else { "1 → 2" }),
        );
    }
    preview
}
/// For color pages the converter bypasses dithering. Show the four
/// illustrative patterns then, as well as during the first page render.
pub(super) fn shading(name: &str) -> Div {
    static ART: [OnceLock<Arc<Image>>; 4] = [const { OnceLock::new() }; 4];
    let i = match name {
        "smooth" => 0,
        "atkinson" => 1,
        "ordered" => 2,
        _ => 3,
    };
    let image=ART[i].get_or_init(||{
        let pattern=match i {
            0=>r##"<pattern id="d" width="3" height="3" patternUnits="userSpaceOnUse"><circle cx="1.5" cy="1.5" r=".45" fill="#222"/></pattern>"##,
            1=>r##"<pattern id="d" width="4" height="4" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r=".75" fill="#111"/></pattern>"##,
            2=>r##"<pattern id="d" width="5" height="5" patternUnits="userSpaceOnUse"><rect width="5" height="5" fill="#ddd"/><path d="M0 0h2.5v2.5H0zM2.5 2.5H5V5H2.5z" fill="#222"/></pattern>"##,
            _=>r##"<linearGradient id="d" x2="1" y2="1"><stop offset=".25" stop-color="white"/><stop offset=".25" stop-color="#aaa"/><stop offset=".5" stop-color="#aaa"/><stop offset=".5" stop-color="#555"/><stop offset=".75" stop-color="#555"/><stop offset=".75" stop-color="#111"/></linearGradient>"##,
        };
        let svg=format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="220" height="104" viewBox="0 0 110 52"><defs><linearGradient id="r" x2="1" y2="1"><stop stop-color="white"/><stop offset=".5" stop-color="#999"/><stop offset="1" stop-color="#111"/></linearGradient>{pattern}</defs><rect width="110" height="52" fill="url(#r)"/><rect width="110" height="52" fill="url(#d)"/></svg>"##);
        Arc::new(Image::from_bytes(ImageFormat::Svg,svg.into_bytes()))
    });
    div()
        .rounded(px(3.))
        .w_full()
        .h(px(52.))
        .flex_none()
        .overflow_hidden()
        .child(img(image.clone()).size_full().object_fit(ObjectFit::Cover))
}
