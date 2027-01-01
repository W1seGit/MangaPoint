//! Export conversion controls. Slider changes are displayed during the drag.
//! Persist and prepare a new conversion once on release.
use super::*;
use converter::process::{CropMode, Layout, SpreadMode, StripCut, ZoomMode};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use library::{ConversionSettings, Orientation};

use conversion_rules::{self as rules, Tile, help};
use illustrations::icon;
use send_panel::{LINE, MUTED, segment, segments};
use std::{cell::Cell, rc::Rc};

type Edit = fn(&mut ConversionSettings, u16);
struct Parameter(&'static str, u16, u16, u16, Edit);
fn parameters(c: &ConversionSettings) -> [Parameter; 4] {
    [
        Parameter("Contrast", c.contrast.into(), 0, 100, |c, n| {
            c.contrast = n as u8
        }),
        Parameter("Strip overlap", c.overlap_percent.into(), 0, 30, |c, n| {
            c.overlap_percent = n as u8
        }),
        Parameter(
            "Trim sensitivity",
            c.trim_sensitivity.into(),
            0,
            100,
            |c, n| c.trim_sensitivity = n as u8,
        ),
        Parameter("Border kept", c.trim_padding.into(), 0, 40, |c, n| {
            c.trim_padding = n as u8
        }),
    ]
}
#[derive(Default)]
pub(super) struct Controls {
    fields: Vec<Entity<SliderState>>,
    open: [bool; 4],
    pub(super) manual: bool,
    reveal_crop: bool,
    motion: [Option<(Instant, f32)>; 4],
    progress: [f32; 4],
    heights: [Rc<Cell<f32>>; 4],
    tuning: [bool; 4],
    sample_key: Option<(std::sync::Weak<preview::Sheet>, usize)>,
    samples: Vec<Arc<RenderImage>>,
    sampling: Option<Task<()>>,
}

impl Point {
    pub fn sync_conversion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_samples(cx);
        let duration = if self.settings.animations == library::Animations::Clean {
            0.28
        } else {
            0.08
        };
        let now = cx.background_executor().now();
        let reveal = self.ui.controls.manual
            || self.ui.crop_key.as_ref().is_some_and(|(chapter, key)| {
                self.edits.crops.effective(chapter, key).unwrap_or_default()
                    != library::CropRect::default()
            });
        let controls = &mut self.ui.controls;
        if reveal && !controls.reveal_crop {
            if !controls.open[2] {
                controls.open[2] = true;
                controls.motion[2] = Some((now, controls.progress[2]));
            }
            controls.tuning[2] = true;
        }
        controls.reveal_crop = reveal;
        for i in 0..4 {
            let end = if controls.open[i] { 1. } else { 0. };
            let Some((start, from)) = controls.motion[i] else {
                controls.progress[i] = end;
                continue;
            };
            let t = (now - start).as_secs_f32() / duration;
            controls.progress[i] = from + (end - from) * ease(t, [0.25, 0.1, 0.25, 1.]);
            if t < 1. {
                window.request_animation_frame()
            } else {
                controls.motion[i] = None
            }
        }
        if self.plan.folded[1] || device_profiles::is_original(&self.settings.device) {
            return;
        }
        if controls.open[2] || controls.progress[2] > 0. {
            self.sync_crop_inputs(window, cx);
        }
        let fields = &mut self.ui.controls.fields;
        for (i, Parameter(_, value, min, max, edit)) in
            parameters(&self.edits.conversion).into_iter().enumerate()
        {
            if let Some(field) = fields.get(i) {
                if field.read(cx).value().start().round() as u16 != value {
                    field.update(cx, |s, cx| s.set_value(value as f32, window, cx));
                }
                continue;
            }
            let field = cx.new(|_| {
                SliderState::new()
                    .min(min as f32)
                    .max(max as f32)
                    .step(1.)
                    .default_value(value as f32)
            });
            cx.subscribe(&field, move |s, _, event: &SliderEvent, cx| {
                if s.page != Export {
                    return;
                }
                let (value, released) = match event {
                    SliderEvent::Change(v) => (v, false),
                    SliderEvent::Release(v) => (v, true),
                };
                edit(&mut s.edits.conversion, value.start().round() as u16);
                if released {
                    s.save_conversion();
                }
                cx.notify()
            })
            .detach();
            fields.push(field);
        }
    }
    pub(super) fn clear_samples(&mut self) {
        self.ui.editor.retired.append(&mut self.ui.controls.samples);
        self.ui.controls.sampling = None;
        self.ui.controls.sample_key = None;
    }

    // The page rasterizer already owns the decoded chapter. Only ask it for
    // samples while Look is open and retire them with the other GPU images.
    fn sync_samples(&mut self, cx: &mut Context<Self>) {
        let ed = &mut self.ui.editor;
        let controls = &mut self.ui.controls;
        let active = self.ui.page;
        let visible = (controls.open[3] || controls.progress[3] > 0.) && !self.plan.folded[1];
        if let (Some((sheet, i)), Some(current)) = (&controls.sample_key, &ed.sheet)
            && *i == active
            && std::ptr::eq(sheet.as_ptr(), Arc::as_ptr(current))
            && visible
        {
            return;
        }
        if !visible {
            ed.retired.append(&mut controls.samples);
        }
        controls.sampling = None;
        controls.sample_key = None;
        let Some(sheet) = ed.sheet.clone().filter(|_| visible) else {
            return;
        };
        controls.sample_key = Some((Arc::downgrade(&sheet), active));
        controls.sampling = Some(cx.spawn(async move |this, cx| {
            let images = cx
                .background_executor()
                .spawn(async move { sheet.shading_samples(active) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.ui.editor.retired.append(&mut s.ui.controls.samples);
                s.ui.controls.samples = images;
                cx.notify();
            });
        }));
    }

    fn heading(name: &'static str, tip: Option<&'static str>) -> Div {
        row()
            .flex_none()
            .mt(px(16.))
            .mb(px(8.))
            .gap(px(6.))
            .min_h(px(15.))
            .text_size(px(12.18))
            .line_height(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(MUTED))
            .child(name)
            .when_some(tip, |el, tip| el.child(field_help(name, tip)))
    }
    fn slider(&self, index: usize) -> Div {
        let Parameter(name, value, ..) = parameters(&self.edits.conversion)[index];
        let (label, unit, tip) = match index {
            0 => (name, "", help::CONTRAST),
            1 => (name, "%", help::OVERLAP),
            2 => ("Sensitivity", "", help::SENSITIVITY),
            3 => (name, " px", help::BORDER),
            _ => (name, "%", help::MARGINS),
        };
        col()
            .flex_none()
            .gap(px(6.))
            .mt(px(12.))
            .text_color(rgb(MUTED))
            .child(
                row()
                    .gap(px(6.))
                    .line_height(px(17.))
                    .child(format!("{label} ({value}{unit})"))
                    .child(field_help(name, tip)),
            )
            .child(
                div()
                    .relative()
                    .h(px(25.))
                    .pt(px(1.))
                    .pl(px(2.))
                    .debug_selector(move || format!("conversion-slider-{index}"))
                    .child(
                        Slider::new(&self.ui.controls.fields[index])
                            .accessibility_label(name)
                            .bg(rgb(INK))
                            .text_color(rgb(0xd1d1d1)),
                    )
                    .when(index == 0, |e| {
                        e.child(
                            div()
                                .absolute()
                                .left(relative(0.5))
                                .bottom(px(-2.))
                                .w(px(1.))
                                .h(px(5.))
                                .bg(rgb(0x8a8a8a)),
                        )
                    }),
            )
    }

    fn tune(
        &self,
        i: usize,
        title: &'static str,
        cx: &Context<Self>,
        fields: impl FnOnce() -> Div,
    ) -> Div {
        let open = self.ui.controls.tuning[i];
        col()
            .flex_none()
            .gap_0()
            .mb(px(10.))
            .p(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .id(("conversion-tuning", i))
                    .button_role(title)
                    .aria_expanded(open)
                    .debug_selector(move || format!("conversion-{title}"))
                    .cursor_pointer()
                    .gap(px(4.))
                    .h(px(14.))
                    .text_color(rgb(MUTED))
                    .text_size(px(11.6))
                    .line_height(px(14.))
                    .hover(|e| e.text_color(rgb(INK)))
                    .child(if open { "▼" } else { "▶" })
                    .child(title)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.ui.controls.tuning[i] ^= true;
                        cx.notify()
                    })),
            )
            .when(open, |el| el.child(fields()))
    }

    fn choice(
        &self,
        tile: Tile,
        sample: Option<&Arc<RenderImage>>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (label, hint, name, active) = tile;
        let diagram = if let Some(sample) = sample {
            div()
                .h(px(68.))
                .w_full()
                .flex_none()
                .rounded(px(3.))
                .bg(white())
                .flex()
                .flex_col()
                .justify_center()
                .overflow_hidden()
                .debug_selector(move || format!("sample-{name}"))
                .child(
                    img(sample.clone())
                        .w_full()
                        .flex_none()
                        .aspect_ratio(96. / 160.)
                        .object_fit(ObjectFit::Contain),
                )
        } else if matches!(name, "smooth" | "atkinson" | "ordered" | "none") {
            diagrams::shading(name)
        } else {
            diagrams::diagram(name)
        };
        col()
            .id(name)
            .button_role(label)
            .aria_toggled(active.into())
            .debug_selector(move || {
                if name == "manual" {
                    "crop-manual".into()
                } else {
                    format!("conversion-{label}")
                }
            })
            .flex_1()
            .min_w_0()
            .px(px(if name == "strip" { 5. } else { 6. }))
            .pt(px(10.))
            .pb(px(9.))
            .gap(px(6.))
            .items_center()
            .text_center()
            .cursor_pointer()
            .rounded(px(8.))
            .bg(rgb(if active { THIRD } else { SUB }))
            .border_1()
            .border_color(rgb(if active { INK } else { LINE }))
            .hover(|e| e.bg(rgb(THIRD)).border_color(rgb(INK)))
            .child(diagram)
            .child(
                div()
                    .w_full()
                    .text_size(px(11.31))
                    .line_height(px(14.14))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .child(
                div()
                    .w_full()
                    .text_size(px(9.8))
                    .line_height(px(12.82))
                    .text_color(rgb(MUTED))
                    .child(hint),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                action(s, cx);
                cx.notify()
            }))
    }

    fn cards<const N: usize>(
        &self,
        tiles: [Tile; N],
        edit: fn(&mut ConversionSettings, &str),
        cx: &Context<Self>,
    ) -> Div {
        let mut grid = col().flex_none().gap(px(7.));
        let wide = if N == 4 { 2 } else { N };
        for (i, chunk) in tiles.chunks(wide).enumerate() {
            let mut line = row().flex_none().gap(px(7.)).items_stretch();
            for (j, &tile) in chunk.iter().enumerate() {
                let sample = if N == 4 {
                    self.ui.controls.samples.get(i * wide + j)
                } else {
                    None
                };
                line = line.child(self.choice(
                    tile,
                    sample,
                    move |s, _| {
                        edit(&mut s.edits.conversion, tile.2);
                        s.save_conversion();
                    },
                    cx,
                ));
            }
            grid = grid.child(line);
        }
        grid
    }

    fn conversion_layout(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        let mut layout =
            col()
                .gap_0()
                .child(self.cards(rules::layout_tiles(c), rules::select_layout, cx));
        if c.layout != Layout::Manga {
            layout = layout
                .child(Self::heading(
                    "Where long strips are cut",
                    Some(if c.strip_cut == StripCut::Quiet {
                        help::QUIET
                    } else {
                        help::REPEAT
                    }),
                ))
                .child(self.cards(rules::cut_tiles(c), rules::select_cut, cx));
            if self.settings.advanced_conversion && c.strip_cut == StripCut::Overlap {
                layout = layout.child(
                    self.tune(0, "Strip tuning", cx, || self.slider(1))
                        .mt(px(12.))
                        .mb_0(),
                );
            }
        }
        layout
            .child(Self::heading("Reading direction", None))
            .child(self.cards(rules::direction_tiles(c), rules::select_direction, cx))
            .child(Self::heading(
                "Orientation",
                Some(if c.orientation == Orientation::Landscape {
                    help::LANDSCAPE
                } else {
                    help::PORTRAIT
                }),
            ))
            .child(self.cards(rules::orientation_tiles(c), rules::select_orientation, cx))
            .pb(px(12.))
    }

    fn check_line(
        &self,
        id: &'static str,
        label: &'static str,
        value: bool,
        edit: fn(&mut ConversionSettings),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .checkbox_role(label, value)
            .debug_selector(move || id.into())
            .cursor_pointer()
            .gap(px(9.))
            .text_color(rgb(MUTED))
            .child(checkbox(value))
            .child(div().flex_1().min_w_0().line_height(px(17.)).child(label))
            .on_click(cx.listener(move |s, _, _, cx| {
                edit(&mut s.edits.conversion);
                s.save_conversion();
                cx.notify()
            }))
    }
    fn spreads(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        col()
            .gap_0()
            .child(Self::heading("Double-page spreads", None).mt(px(2.)))
            .child(self.cards(rules::spread_tiles(c), rules::select_spread, cx))
            .child(Self::heading("Zoom", Some(help::ZOOM)))
            .child(self.zoom_field(zoom::Target::Conversion, cx))
            .when(!c.zoom.is_fit(), |el| {
                let mut modes = segments().mt(px(8.)).items_stretch();
                for (label, id, mode) in [
                    (
                        "Cut into pieces",
                        "conversion-Cut into pieces",
                        ZoomMode::Tile,
                    ),
                    (
                        "Crop to centre",
                        "conversion-Crop to centre",
                        ZoomMode::Crop,
                    ),
                ] {
                    modes = modes.child(
                        segment(cx, id, c.zoom_mode == mode, move |s, _| {
                            s.edits.conversion.zoom_mode = mode;
                            s.save_conversion();
                        })
                        .h_auto()
                        .py(px(6.))
                        .text_center()
                        .child(label),
                    );
                }
                el.child(modes)
            })
            .when(c.spread == SpreadMode::Split || !c.zoom.is_fit(), |el| {
                el.child(Self::heading("Guide arrows", Some(help::ARROWS)).mb(px(12.)))
                    .child(self.check_line(
                        "guide-arrows",
                        "Arrow to the next part",
                        c.guide_arrows,
                        |c| c.guide_arrows ^= true,
                        cx,
                    ))
            })
    }
    fn has_manual_crop(&self) -> bool {
        self.ui.controls.manual
            || !self.edits.conversion.margins.is_none()
            || self.ui.crop_key.as_ref().is_some_and(|(chapter, key)| {
                self.edits.crops.effective(chapter, key).unwrap_or_default()
                    != library::CropRect::default()
            })
    }
    fn change_crop_mode(&mut self, mode: CropMode) {
        self.ui.controls.manual = false;
        self.ui.controls.tuning[2] = false;
        if let Some((chapter, key)) = &self.ui.crop_key {
            self.edits.crops.set(
                library::CropScope::Page,
                chapter,
                key,
                Some(library::CropRect::default()),
            );
        }
        // This action overrides even a chapter or series crop on the
        // selected page. Don't send the prior draft to its replacement.
        self.crop = library::CropRect::default();
        self.ui.crop_scope = library::CropScope::Page;
        self.edits.conversion.crop = mode;
        self.edits.conversion.margins = Default::default();
        self.save_conversion();
    }
    fn crop_panel(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        let manual = self.has_manual_crop();
        let trim = c.crop == CropMode::Margins;
        let mut opt = col()
            .gap_0()
            .child(Self::heading("Cropping", Some(help::CROP)).mt(px(2.)))
            .child(
                row()
                    .gap(px(7.))
                    .items_stretch()
                    .mb(px(12.))
                    .child(self.choice(
                        (
                            "Keep whole",
                            "All original artwork",
                            "whole",
                            !trim && !manual,
                        ),
                        None,
                        |s, _| s.change_crop_mode(CropMode::Full),
                        cx,
                    ))
                    .child(self.choice(
                        (
                            "Trim margins",
                            "Find blank borders",
                            "trim",
                            trim && !manual,
                        ),
                        None,
                        |s, _| s.change_crop_mode(CropMode::Margins),
                        cx,
                    ))
                    .child(self.choice(
                        ("Manual", "Edit on the canvas", "manual", manual),
                        None,
                        |s, _| {
                            s.ui.controls.manual = true;
                            s.ui.controls.tuning[2] = true;
                            s.ui.compare = true;
                            s.ui.tab = 0;
                        },
                        cx,
                    )),
            );
        if manual {
            opt = opt.child(self.manual_crop(cx).mb(px(12.)))
        }
        if self.settings.advanced_conversion {
            if trim {
                opt = opt.child(self.tune(1, "Automatic trim tuning", cx, || {
                    col().gap_0().child(self.slider(2)).child(self.slider(3))
                }))
            }
            opt = opt.child(self.tune(2, "Edge cuts - all pages", cx, || self.edge_cuts(cx)));
        }
        opt
    }

    fn look(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        col()
            .gap_0()
            .child(self.slider(0).mt(px(20.)))
            .child(
                row()
                    .h(px(30.))
                    .justify_between()
                    .text_size(px(9.86))
                    .text_color(rgb(MUTED))
                    .child("Softer")
                    .child("50 neutral")
                    .child("Stronger"),
            )
            .child(
                button(cx, "Reset to neutral", false, |s, _| {
                    if s.edits.conversion.contrast != 50 {
                        s.edits.conversion.contrast = 50;
                        s.save_conversion()
                    }
                })
                .debug_selector(|| "conversion-neutral".into())
                .text_size(px(13.05))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(MUTED))
                .bg(rgb(DARK))
                .disabled_on(c.contrast == 50, DARK),
            )
            .child(Self::heading("Shading style", Some(help::SHADING)).mt(px(22.)))
            .child(
                self.cards(rules::shade_tiles(c), rules::select_shade, cx)
                    .mb(px(12.)),
            )
            .when(self.settings.advanced_conversion, |el| {
                el.child(self.tune(3, "Tone tuning", cx, || {
                    col()
                        .mt(px(12.))
                        .gap(px(6.))
                        .text_color(rgb(MUTED))
                        .child("Adjust tones")
                        .child(self.check_line(
                            "auto-levels",
                            "Make paper white and ink black",
                            c.auto_levels,
                            |c| c.auto_levels ^= true,
                            cx,
                        ))
                }))
            })
    }

    pub(super) fn options(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        let notes = [
            rules::layout_summary(c),
            rules::spreads_summary(c),
            rules::crop_summary(c, self.has_manual_crop()),
            rules::look_summary(c),
        ];
        let mut options = col().gap_0().pl(px(16.)).pr(px(12.)).pt(px(4.)).pb(px(14.));
        for (i, name) in ["Layout", "Spreads and zoom", "Crop", "Look"]
            .into_iter()
            .enumerate()
        {
            let controls = &self.ui.controls;
            let open = controls.open[i];
            let fraction = controls.progress[i];
            let arrow = icon("chevron-down", MUTED, 15.)
                .flex_none()
                .with_transformation(Transformation::rotate(radians(
                    -std::f32::consts::FRAC_PI_2 * (1. - fraction),
                )));
            let header = row()
                .id(("edit-group", i))
                .button_role(name)
                .aria_expanded(open)
                .debug_selector(move || format!("edit-{name}"))
                .h(px(40.))
                .gap(px(8.))
                .flex_none()
                .px(px(2.))
                .cursor_pointer()
                .hover(|e| e.text_color(rgb(LIGHT)))
                .child(arrow)
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(13.775))
                        .line_height(px(16.))
                        .child(name),
                )
                .when(!open, |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_right()
                            .text_color(rgb(MUTED))
                            .text_size(px(11.31))
                            .line_height(px(14.))
                            .child(notes[i].clone()),
                    )
                })
                .on_click(cx.listener(move |s, _, _, cx| {
                    let state = &mut s.ui.controls;
                    state.motion[i] = Some((cx.background_executor().now(), state.progress[i]));
                    state.open[i] ^= true;
                    cx.notify()
                }));
            if i > 0 {
                options = options.child(div().h(px(1.)).bg(rgb(THIRD)).flex_none())
            }
            options = options.child(header);
            if open || fraction > 0. {
                let body = match i {
                    0 => self.conversion_layout(cx),
                    1 => self.spreads(cx),
                    2 => self.crop_panel(cx),
                    _ => self.look(cx),
                };
                let measured = controls.heights[i].clone();
                options = options.child(
                    col()
                        .flex_none()
                        .gap_0()
                        .overflow_hidden()
                        .when(fraction < 1., |el| el.h(px(measured.get() * fraction)))
                        .on_children_prepainted(move |bounds, _, _| {
                            if let Some(b) = bounds.first() {
                                measured.set(b.size.height.into());
                            }
                        })
                        .child(
                            body.px(px(2.))
                                .pb(px(if i == 0 { 26. } else { 14. }))
                                .flex_none(),
                        ),
                );
            }
        }
        let advanced = self.settings.advanced_conversion;
        options.child(
            button(
                cx,
                if advanced {
                    "Hide advanced settings"
                } else {
                    "Show advanced settings"
                },
                false,
                |s, _| {
                    s.settings.advanced_conversion ^= true;
                    let _ = s.tx.try_send((
                        Command::Settings(Box::new(s.settings.clone())),
                        CancelFlag::new(),
                    ));
                },
            )
            .debug_selector(|| "conversion-advanced".into())
            .mt(px(15.))
            .text_color(rgb(MUTED))
            .text_size(px(13.05))
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(DARK))
            .border_1()
            .border_color(rgb(LINE)),
        )
    }
}
