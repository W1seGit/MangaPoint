//! The controls for how pages are converted (the Edit panel of the Export screen, in both apps).
//! The "advanced" switch is kept in the settings, and the groups that are open in `UiState`.

use crate::host::use_ui;
use crate::widgets::{Help, Icon, ZoomDropdown, ZoomPick};
use crate::logic::conversion::*;
use converter::process::{CropMode, Layout, Margins, PageZoom, SpreadMode, StripCut, ZoomMode, ZOOM_FIT, ZOOM_MAX};
use dioxus::prelude::*;
use library::{ConversionSettings, Orientation};
use std::rc::Rc;

type Edit = fn(&mut ConversionSettings, String);

/// A percentage typed or dragged by the user, held to what the converter allows.
fn percent(raw: &str) -> u8 {
    raw.trim()
        .parse::<u8>()
        .unwrap_or(0)
        .min(Margins::MAX_PERCENT)
}

/// A zoom choice as the text the change handlers pass around, and back.
fn zoom_code(pick: ZoomPick) -> String {
    match pick {
        ZoomPick::Fit => "fit".to_string(),
        ZoomPick::Width => "width".to_string(),
        ZoomPick::Percent(p) => p.to_string(),
    }
}

fn zoom_from_code(code: &str) -> PageZoom {
    match code {
        "fit" => PageZoom::Fit,
        "width" => PageZoom::Width,
        percent => PageZoom::Percent(percent.parse().unwrap_or(ZOOM_FIT)).clamped(),
    }
}

fn number(raw: &str, fallback: u8, max: u8) -> u8 {
    raw.trim().parse::<u8>().unwrap_or(fallback).min(max)
}

#[component]
pub fn ConversionControls(
    value: ConversionSettings,
    onchange: EventHandler<ConversionSettings>,
    compact: Option<bool>,
    shading_samples: Option<Vec<String>>,
    on_manual_crop: Option<EventHandler<()>>,
    manual_crop_active: Option<bool>,
    on_crop_mode: Option<EventHandler<CropMode>>,
    /// The manual crop's own controls, shown in the Crop group when a manual
    /// crop is in use.
    crop_section: Option<Element>,
) -> Element {
    let compact = compact.unwrap_or(false);
    let state = use_ui();
    let advanced = state.settings.read().advanced_conversion;
    let c = value.clone();
    // Apply one edit to a copy of the settings and report the result.
    let change = Rc::new(move |edit: Edit, raw: String| {
        let mut v = value.clone();
        edit(&mut v, raw);
        onchange.call(v);
    });
    // A handler that feeds the control's value to `edit`.
    let on = |edit: Edit| {
        let ch = change.clone();
        move |e: Event<FormData>| ch(edit, e.value())
    };
    let on_check = |edit: Edit| {
        let ch = change.clone();
        move |e: Event<FormData>| ch(edit, e.checked().to_string())
    };

    let ch = change.clone();
    let on_zoom = move |pick: ZoomPick| {
        ch(|s, code| s.zoom = zoom_from_code(&code), zoom_code(pick))
    };
    let ch = change.clone();
    let zoom_pieces = move |_| ch(|s, _| s.zoom_mode = ZoomMode::Tile, String::new());
    let ch = change.clone();
    let zoom_crop = move |_| ch(|s, _| s.zoom_mode = ZoomMode::Crop, String::new());
    let on_overlap = on(|s, v| s.overlap_percent = number(&v, 8, 30));
    let on_contrast = on(|s, v| s.contrast = number(&v, 55, 100));
    let on_levels = on_check(|s, v| s.auto_levels = v == "true");
    let on_arrows = on_check(|s, v| s.guide_arrows = v == "true");
    let on_sensitivity = on(|s, v| s.trim_sensitivity = number(&v, 50, 100));
    let on_padding = on(|s, v| s.trim_padding = number(&v, 4, 40));
    let on_top = on(|s, v| s.margins.top = percent(&v));
    let on_bottom = on(|s, v| s.margins.bottom = percent(&v));
    let on_left = on(|s, v| s.margins.left = percent(&v));
    let on_right = on(|s, v| s.margins.right = percent(&v));
    let ch = change.clone();
    let clear_margins = move |_| ch(|s, _| s.margins = Margins::default(), String::new());

    let class = if compact {
        "controls compact"
    } else {
        "controls"
    };
    let trimming = c.crop == CropMode::Margins;
    let strips = c.layout != Layout::Manga;
    let mut manual_local = use_signal(|| false);
    let manual = manual_crop_active.unwrap_or(*manual_local.read()) || !c.margins.is_none();
    let choices = |items: &[Tile],
                   edit: fn(&mut ConversionSettings, &str),
                   samples: Option<Vec<String>>| {
        items.iter().copied().enumerate().map(|(i,(label,hint,diagram,selected))| {
            let mut updated = c.clone();
            edit(&mut updated, diagram);
            let sample = samples.as_ref().and_then(|s| s.get(i)).cloned();
            rsx! { VisualChoice { label, hint, diagram, selected, sample, onclick: move |_| onchange.call(updated.clone()) } }
        }).collect::<Vec<Element>>()
    };
    let layout_tiles = choices(&layout_tiles(&c), select_layout, None);
    let cut_tiles = choices(&cut_tiles(&c), select_cut, None);
    let spread_tiles = choices(&spread_tiles(&c), select_spread, None);
    let direction_tiles = choices(&direction_tiles(&c), select_direction, None);
    let orientation_tiles = choices(&orientation_tiles(&c), select_orientation, None);
    let shade_tiles = choices(&shade_tiles(&c), select_shade, shading_samples);
    let keep = change.clone();
    let trim = change.clone();
    let reset = change.clone();

    let layout_note = layout_summary(&c);
    let spreads_note = spreads_summary(&c);
    let crop_note = crop_summary(&c, manual);
    let look_note = look_summary(&c);
    // Arrows only make sense where a page can carry on onto another.
    let arrows_apply = c.spread == SpreadMode::Split || !c.zoom.is_fit();

    rsx! {
        div { class: "{class} mp-conversion",
            ConversionGroup { title: "Layout", summary: layout_note,
                div { class: "mp-choice-grid", role: "group", aria_label: "Page layout", {layout_tiles.into_iter()} }
                if strips {
                    h4 { class: "mp-control-heading",
                        "Where long strips are cut"
                        Help { text: if c.strip_cut == StripCut::Quiet {
                            help::QUIET
                        } else {
                            help::REPEAT
                        } }
                    }
                    div { class: "mp-choice-grid two", role: "group", aria_label: "Where long strips are cut", {cut_tiles.into_iter()} }
                }
                if advanced && strips && c.strip_cut == StripCut::Overlap {
                    details { class: "mp-tuning",
                        summary { "Strip tuning" }
                        div { class: "field",
                            label { "Strip overlap ({c.overlap_percent}%)"
                                Help { text: help::OVERLAP }
                            }
                            input { aria_label: "Strip overlap", r#type: "range", min: "0", max: "30", value: "{c.overlap_percent}", oninput: on_overlap }
                        }
                    }
                }
                h4 { class: "mp-control-heading", "Reading direction" }
                div { class: "mp-choice-grid two", role: "group", aria_label: "Reading direction", {direction_tiles.into_iter()} }
                h4 { class: "mp-control-heading",
                    "Orientation"
                    Help { text: if c.orientation == Orientation::Landscape {
                        help::LANDSCAPE
                    } else {
                        help::PORTRAIT
                    } }
                }
                div { class: "mp-choice-grid two", role: "group", aria_label: "Orientation", {orientation_tiles.into_iter()} }
            }
            ConversionGroup { title: "Spreads and zoom", summary: spreads_note,
                h4 { class: "mp-control-heading", "Double-page spreads" }
                div { class: "mp-choice-grid", role: "group", aria_label: "Double-page spreads", {spread_tiles.into_iter()} }
                h4 { class: "mp-control-heading",
                    "Zoom"
                    Help { text: help::ZOOM }
                }
                div { class: "mp-zoom",
                    ZoomDropdown {
                        selected: zoom_pick(c.zoom),
                        percents: vec![125u16, 150, 200, 250, 300],
                        min: ZOOM_FIT,
                        max: ZOOM_MAX,
                        onpick: on_zoom,
                    }
                    if !c.zoom.is_fit() {
                        div { class: "seg", role: "tablist", aria_label: "What zooming does",
                            button { r#type: "button", role: "tab", class: if c.zoom_mode == ZoomMode::Tile { "on" } else { "" }, aria_selected: c.zoom_mode == ZoomMode::Tile, onclick: zoom_pieces, "Cut into pieces" }
                            button { r#type: "button", role: "tab", class: if c.zoom_mode == ZoomMode::Crop { "on" } else { "" }, aria_selected: c.zoom_mode == ZoomMode::Crop, onclick: zoom_crop, "Crop to centre" }
                        }
                    }
                }
                if arrows_apply {
                    h4 { class: "mp-control-heading",
                        "Guide arrows"
                        Help { text: help::ARROWS }
                    }
                    label { class: "check-line",
                        input { r#type: "checkbox", checked: c.guide_arrows, onchange: on_arrows }
                        span { class: "muted", "Arrow to the next part" }
                    }
                }
            }
            ConversionGroup { title: "Crop", summary: crop_note, reveal: manual && manual_crop_active.unwrap_or(false),
                h4 { class: "mp-control-heading",
                    "Cropping"
                    Help { text: help::CROP }
                }
                div { class: "mp-choice-grid", role: "group", aria_label: "Cropping",
                    VisualChoice { label: "Keep whole", hint: "All original artwork", diagram: "whole", selected: !trimming && !manual,
                        onclick: move |_| {
                            manual_local.set(false);
                            if let Some(on_mode) = on_crop_mode { on_mode.call(CropMode::Full); }
                            keep(|s, _| { s.crop = CropMode::Full; s.margins = Margins::default(); }, String::new());
                        } }
                    VisualChoice { label: "Trim margins", hint: "Find blank borders", diagram: "trim", selected: trimming && !manual,
                        onclick: move |_| {
                            manual_local.set(false);
                            if let Some(on_mode) = on_crop_mode { on_mode.call(CropMode::Margins); }
                            trim(|s, _| { s.crop = CropMode::Margins; s.margins = Margins::default(); }, String::new());
                        } }
                    VisualChoice { label: "Manual", diagram: "manual", selected: manual,
                        hint: if on_manual_crop.is_some() { "Edit on the canvas" } else { "Set edge percentages" },
                        onclick: move |_| {
                            manual_local.set(true);
                            if let Some(open) = on_manual_crop { open.call(()); }
                        } }
                }
                if manual {
                    if let Some(section) = crop_section {
                        div { class: "mp-manual-crop", {section} }
                    }
                }
                if advanced && trimming {
                    details { class: "mp-tuning",
                        summary { "Automatic trim tuning" }
                        div { class: "field",
                            label { "Sensitivity ({c.trim_sensitivity})"
                                Help { text: help::SENSITIVITY }
                            }
                            input { aria_label: "Trim sensitivity", r#type: "range", min: "0", max: "100", value: "{c.trim_sensitivity}", oninput: on_sensitivity }
                        }
                        div { class: "field",
                            label { "Border kept ({c.trim_padding} px)"
                                Help { text: help::BORDER }
                            }
                            input { aria_label: "Border kept", r#type: "range", min: "0", max: "40", value: "{c.trim_padding}", oninput: on_padding }
                        }
                    }
                }
                if advanced || (manual && on_manual_crop.is_none()) {
                    details { class: "mp-tuning", open: manual,
                        summary { "Edge cuts - all pages" }
                        div { class: "field",
                            label { "Cut from the edges (%)"
                                Help { text: help::MARGINS }
                            }
                            div { class: "margins",
                                label { span { "Top" } input { r#type: "number", min: "0", max: "40", value: "{c.margins.top}", oninput: on_top } }
                                label { span { "Bottom" } input { r#type: "number", min: "0", max: "40", value: "{c.margins.bottom}", oninput: on_bottom } }
                                label { span { "Left" } input { r#type: "number", min: "0", max: "40", value: "{c.margins.left}", oninput: on_left } }
                                label { span { "Right" } input { r#type: "number", min: "0", max: "40", value: "{c.margins.right}", oninput: on_right } }
                            }
                            if !c.margins.is_none() {
                                button { class: "btn ghost small", onclick: clear_margins, "Clear" }
                            }
                        }
                    }
                }
            }
            ConversionGroup { title: "Look", summary: look_note,
                div { class: "field",
                    label { "Contrast ({c.contrast})"
                        Help { text: help::CONTRAST }
                    }
                    div { class: "mp-contrast-track",
                        input { aria_label: "Contrast", r#type: "range", min: "0", max: "100", value: "{c.contrast}", oninput: on_contrast }
                        span { class: "mp-neutral-marker", title: "Neutral: 50" }
                    }
                    div { class: "mp-contrast-labels", span { "Softer" } span { "50 neutral" } span { "Stronger" } }
                    button { class: "btn ghost small", disabled: c.contrast == 50, onclick: move |_| reset(|s,_| s.contrast = 50, String::new()), "Reset to neutral" }
                }
                h4 { class: "mp-control-heading",
                    "Shading style"
                    Help { text: help::SHADING }
                }
                div { class: "mp-choice-grid two", role: "group", aria_label: "Shading style", {shade_tiles.into_iter()} }
                if advanced {
                    details { class: "mp-tuning",
                        summary { "Tone tuning" }
                        div { class: "field",
                            label { "Adjust tones" }
                            label { class: "check-line",
                                input { r#type: "checkbox", checked: c.auto_levels, onchange: on_levels }
                                span { class: "muted", "Make paper white and ink black" }
                            }
                        }
                    }
                }
            }
            button { class: "btn ghost small advanced-toggle",
                onclick: move |_| {
                    let mut settings = state.settings;
                    let on = !settings.peek().advanced_conversion;
                    settings.write().advanced_conversion = on;
                    state.save_settings();
                },
                if advanced { "Hide advanced settings" } else { "Show advanced settings" }
            }
        }
    }
}

/// One folded part of the controls: a header that opens it, and when it is
/// closed a line saying what is chosen inside. Any number can be open; which
/// are is kept in the app's state, so it survives leaving the screen. `reveal`
/// opens it when something outside asks to (a crop being edited).
#[component]
fn ConversionGroup(
    title: &'static str,
    summary: String,
    reveal: Option<bool>,
    children: Element,
) -> Element {
    let state = use_ui();
    let mut open_groups = state.open_groups;
    let reveal = reveal.unwrap_or(false);
    use_effect(use_reactive!(|reveal| {
        if reveal && !open_groups.peek().contains(&title) {
            open_groups.write().push(title);
        }
    }));
    let shown = open_groups.read().contains(&title);
    rsx! {
        section { class: if shown { "mp-group open" } else { "mp-group" },
            button { class: "mp-group-head", r#type: "button", "aria-expanded": "{shown}",
                onclick: move |_| {
                    let mut groups = open_groups.write();
                    if let Some(at) = groups.iter().position(|g| *g == title) {
                        groups.remove(at);
                    } else {
                        groups.push(title);
                    }
                },
                Icon { name: "chevron-down", size: 15 }
                span { class: "mp-group-title", "{title}" }
                if !shown {
                    span { class: "mp-group-summary", title: "{summary}", "{summary}" }
                }
            }
            // Always drawn, so its height can ease open and shut.
            div { class: "mp-group-fold",
                div { class: "mp-group-fold-inner", "aria-hidden": "{!shown}",
                    div { class: "mp-group-body", {children} }
                }
            }
        }
    }
}

#[component]
fn VisualChoice(
    label: String,
    hint: String,
    diagram: String,
    selected: bool,
    onclick: EventHandler<MouseEvent>,
    sample: Option<String>,
) -> Element {
    rsx! {
        button { r#type: "button", class: if selected { "mp-choice selected" } else { "mp-choice" }, aria_pressed: selected, onclick,
            if let Some(src) = sample { img { class: "mp-shading-sample", src, alt: "" } }
            else { span { class: "mp-diagram {diagram}", aria_hidden: "true", i {} i {} i {} } }
            strong { "{label}" }
            span { class: "mp-choice-hint", "{hint}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zoom_menu_and_the_converter_agree_on_every_choice() {
        for zoom in [PageZoom::Fit, PageZoom::Width, PageZoom::Percent(150)] {
            assert_eq!(zoom_from_code(&zoom_code(zoom_pick(zoom))), zoom);
        }
        // A hundred percent is Fit, and a zoom past the limit is held to it.
        assert_eq!(zoom_from_code("100"), PageZoom::Fit);
        assert_eq!(zoom_from_code("900"), PageZoom::Percent(ZOOM_MAX));
        assert_eq!(zoom_pick(PageZoom::Percent(100)), ZoomPick::Fit);
    }
}
