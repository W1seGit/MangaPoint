//! Export conversion controls. Slider changes are displayed during the drag.
//! Persist and prepare a new conversion once on release.
use super::*;
use converter::{
    Dither,
    process::{CropMode, Layout, PageZoom, SpreadMode, StripCut, ZoomMode},
    xtc::ReadDirection,
};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use library::{ConversionSettings, Orientation};

type Edit = fn(&mut ConversionSettings, u16);
struct Parameter(&'static str, u16, u16, u16, Edit);
fn parameters(c: &ConversionSettings) -> [Parameter; 9] {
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
        Parameter(
            "Zoom",
            match c.zoom {
                PageZoom::Percent(n) => n,
                _ => 100,
            },
            100,
            300,
            |c, n| c.zoom = PageZoom::Percent(n).clamped(),
        ),
        Parameter("Top", c.margins.top.into(), 0, 40, |c, n| {
            c.margins.top = n as u8
        }),
        Parameter("Bottom", c.margins.bottom.into(), 0, 40, |c, n| {
            c.margins.bottom = n as u8
        }),
        Parameter("Left", c.margins.left.into(), 0, 40, |c, n| {
            c.margins.left = n as u8
        }),
        Parameter("Right", c.margins.right.into(), 0, 40, |c, n| {
            c.margins.right = n as u8
        }),
    ]
}
#[derive(Default)]
pub(super) struct Controls {
    fields: Vec<Entity<SliderState>>,
    open: [bool; 4],
    pub(super) manual: bool,
}

impl Point {
    pub fn sync_conversion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.plan.folded[1] || device_profiles::is_original(&self.settings.device) {
            return;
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
                    s.save_edits();
                }
                cx.notify()
            })
            .detach();
            fields.push(field);
        }
    }
    fn slider(&self, index: usize) -> Div {
        let Parameter(name, value, ..) = parameters(&self.edits.conversion)[index];
        let unit = match index {
            0 | 2 => "",
            3 => " px",
            _ => "%",
        };
        col()
            .gap_1()
            .child(
                row()
                    .justify_between()
                    .child(name)
                    .child(format!("{value}{unit}")),
            )
            .child(Slider::new(&self.ui.controls.fields[index]))
    }

    fn choice(
        &self,
        name: &'static str,
        selected: bool,
        edit: fn(&mut ConversionSettings),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        button(cx, name, selected, move |s, _| {
            edit(&mut s.edits.conversion);
            s.save_edits();
        })
        .debug_selector(move || format!("conversion-{name}"))
        .h(px(28.))
        .px(px(6.))
        .text_size(px(12.))
        .rounded_lg()
    }

    fn conversion_layout(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        let mut layout = col().gap_1().child(
            wrap()
                .child(self.choice(
                    "Automatic",
                    c.layout == Layout::Auto,
                    |c| c.layout = Layout::Auto,
                    cx,
                ))
                .child(self.choice(
                    "Manga pages",
                    c.layout == Layout::Manga,
                    |c| c.layout = Layout::Manga,
                    cx,
                ))
                .child(self.choice(
                    "Long strip",
                    c.layout == Layout::Webtoon,
                    |c| c.layout = Layout::Webtoon,
                    cx,
                )),
        );
        if c.layout != Layout::Manga {
            layout = layout.child("Where long strips are cut").child(
                wrap()
                    .child(self.choice(
                        "Repeat rows",
                        c.strip_cut == StripCut::Overlap,
                        |c| c.strip_cut = StripCut::Overlap,
                        cx,
                    ))
                    .child(self.choice(
                        "Quiet rows",
                        c.strip_cut == StripCut::Quiet,
                        |c| c.strip_cut = StripCut::Quiet,
                        cx,
                    )),
            );
            if self.settings.advanced_conversion && c.strip_cut == StripCut::Overlap {
                layout = layout.child(self.slider(1));
            }
        }
        layout
            .child("Reading direction")
            .child(
                wrap()
                    .child(self.choice(
                        "Right to left",
                        c.direction == ReadDirection::RightToLeft,
                        |c| c.direction = ReadDirection::RightToLeft,
                        cx,
                    ))
                    .child(self.choice(
                        "Left to right",
                        c.direction == ReadDirection::LeftToRight,
                        |c| c.direction = ReadDirection::LeftToRight,
                        cx,
                    )),
            )
            .child("Orientation")
            .child(
                wrap()
                    .child(self.choice(
                        "Portrait",
                        c.orientation == Orientation::Portrait,
                        |c| c.orientation = Orientation::Portrait,
                        cx,
                    ))
                    .child(self.choice(
                        "Landscape",
                        c.orientation == Orientation::Landscape,
                        |c| c.orientation = Orientation::Landscape,
                        cx,
                    )),
            )
    }
    fn spreads(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        col()
            .gap_2()
            .child("Double-page spreads")
            .child(
                wrap()
                    .child(self.choice(
                        "Fit",
                        c.spread == SpreadMode::Fit,
                        |c| c.spread = SpreadMode::Fit,
                        cx,
                    ))
                    .child(self.choice(
                        "Split",
                        c.spread == SpreadMode::Split,
                        |c| c.spread = SpreadMode::Split,
                        cx,
                    ))
                    .child(self.choice(
                        "Rotate",
                        c.spread == SpreadMode::Rotate,
                        |c| c.spread = SpreadMode::Rotate,
                        cx,
                    )),
            )
            .child(self.slider(4))
            .child(
                wrap()
                    .child(self.choice("Fit page", c.zoom.is_fit(), |c| c.zoom = PageZoom::Fit, cx))
                    .child(self.choice(
                        "Fit width",
                        c.zoom == PageZoom::Width,
                        |c| c.zoom = PageZoom::Width,
                        cx,
                    )),
            )
            .when(!c.zoom.is_fit(), |el| {
                el.child(
                    wrap()
                        .child(self.choice(
                            "Cut into pieces",
                            c.zoom_mode == ZoomMode::Tile,
                            |c| c.zoom_mode = ZoomMode::Tile,
                            cx,
                        ))
                        .child(self.choice(
                            "Crop to centre",
                            c.zoom_mode == ZoomMode::Crop,
                            |c| c.zoom_mode = ZoomMode::Crop,
                            cx,
                        )),
                )
            })
            .when(c.spread == SpreadMode::Split || !c.zoom.is_fit(), |el| {
                el.child(self.choice(
                    "Guide arrows",
                    c.guide_arrows,
                    |c| c.guide_arrows ^= true,
                    cx,
                ))
            })
    }
    fn crop_panel(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        let manual = self.ui.controls.manual;
        let trim = c.crop == CropMode::Margins;
        let mut opt = col().gap_2().child(
            wrap()
                .child(
                    button(cx, "Keep whole", !trim && !manual, |s, _| {
                        s.ui.controls.manual = false;
                        s.edits.conversion.crop = CropMode::Full;
                        s.save_edits()
                    })
                    .px_2()
                    .text_size(px(12.)),
                )
                .child(
                    button(cx, "Trim margins", trim && !manual, |s, _| {
                        s.ui.controls.manual = false;
                        s.edits.conversion.crop = CropMode::Margins;
                        s.save_edits()
                    })
                    .px_2()
                    .text_size(px(12.)),
                )
                .child(
                    button(cx, "Manual", manual, |s, _| {
                        s.ui.controls.manual = true;
                        s.ui.compare = true;
                        s.ui.tab = 0;
                    })
                    .debug_selector(|| "crop-manual".into())
                    .px_2()
                    .text_size(px(12.)),
                ),
        );
        if manual {
            opt = opt.child(self.manual_crop(cx));
        }
        if self.settings.advanced_conversion {
            if trim {
                opt = opt.child(self.slider(2)).child(self.slider(3));
            }
            opt = opt.child("Edge cuts · all pages");
            for i in 5..=8 {
                opt = opt.child(self.slider(i));
            }
            if !c.margins.is_none() {
                opt =
                    opt.child(self.choice("Clear", false, |c| c.margins = Default::default(), cx));
            }
        }
        opt
    }
    fn look(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        col()
            .gap_2()
            .child(self.slider(0))
            .child("Shading style")
            .child(
                wrap()
                    .child(self.choice(
                        "Smooth",
                        c.dither == Dither::FloydSteinberg,
                        |c| c.dither = Dither::FloydSteinberg,
                        cx,
                    ))
                    .child(self.choice(
                        "High contrast",
                        c.dither == Dither::Atkinson,
                        |c| c.dither = Dither::Atkinson,
                        cx,
                    ))
                    .child(self.choice(
                        "Patterned",
                        c.dither == Dither::Ordered,
                        |c| c.dither = Dither::Ordered,
                        cx,
                    ))
                    .child(self.choice(
                        "No shading",
                        c.dither == Dither::Threshold,
                        |c| c.dither = Dither::Threshold,
                        cx,
                    )),
            )
            .when(self.settings.advanced_conversion, |el| {
                el.child("Tone tuning").child(self.choice(
                    "Make paper white and ink black",
                    c.auto_levels,
                    |c| c.auto_levels ^= true,
                    cx,
                ))
            })
    }

    pub(super) fn options(&self, cx: &Context<Self>) -> Div {
        let c = &self.edits.conversion;
        let layout = match c.layout {
            Layout::Auto => "Automatic",
            Layout::Manga => "Manga pages",
            Layout::Webtoon => "Long strip",
        };
        let direction = if c.direction == ReadDirection::RightToLeft {
            "Right to left"
        } else {
            "Left to right"
        };
        let zoom = match c.zoom {
            PageZoom::Fit => "Fit page".into(),
            PageZoom::Width => "Fit width".into(),
            PageZoom::Percent(p) => format!("{p}%"),
        };
        let crop = if self.ui.controls.manual {
            "Manual crop"
        } else if c.crop == CropMode::Margins {
            "Trim margins"
        } else {
            "Keep whole"
        };
        let shade = match c.dither {
            Dither::FloydSteinberg => "Smooth",
            Dither::Atkinson => "High contrast",
            Dither::Ordered => "Patterned",
            Dither::Threshold => "No shading",
        };
        let notes = [
            format!("{layout} · {:?} · {direction}", c.orientation),
            format!("{:?} · {zoom}", c.spread),
            crop.into(),
            format!("Contrast {} · {shade}", c.contrast),
        ];
        let mut options = col().gap_0().p_2().text_size(px(13.));
        for (i, name) in ["Layout", "Spreads and zoom", "Crop", "Look"]
            .into_iter()
            .enumerate()
        {
            let open = self.ui.controls.open[i];
            let header = button_base(cx, name, false, move |s, _| s.ui.controls.open[i] ^= true)
                .debug_selector(move || format!("edit-{name}"))
                .bg(rgb(DARK))
                .rounded_md()
                .px_1()
                .justify_start()
                .gap_2()
                .child(illustrations::icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    INK,
                    15.,
                ))
                .child(div().flex_none().text_color(rgb(LIGHT)).child(name))
                .when(!open, |el| {
                    el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_size(px(12.))
                            .child(notes[i].clone()),
                    )
                });
            options = options.child(header);
            if open {
                let body = match i {
                    0 => self.conversion_layout(cx),
                    1 => self.spreads(cx),
                    2 => self.crop_panel(cx),
                    _ => self.look(cx),
                };
                options = options.child(body.p_2().flex_none());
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
            .bg(rgb(DARK))
            .border_1()
            .border_color(rgb(THIRD))
            .mt_3(),
        )
    }
}
