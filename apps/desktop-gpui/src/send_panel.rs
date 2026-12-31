//! The Send to panel. Reader selection is independent of how files are
//! delivered. Format and color are applied to the whole export plan.
use super::*;
use illustrations::icon;
use mangapoint_desktop_core::reader_target::{format_help, original_format_help};
use pipeline::OriginalFormat;

const COLOR_NOTE: &str = "Pages saved earlier in black and white stay black and white. Download them again to get color.";
const COLOR_HELP: &str = "Color keeps each page in color, resized to your reader's screen with no tone changes, dithering or sharpening: the reader does the rest. Black & white makes the usual high-contrast gray pages. The preview shows the pages in color too. Pages saved earlier in black and white stay black and white; download them again to get color.";
pub(super) const MUTED: u32 = 0x817f7f;
pub(super) const LINE: u32 = 0x5a4739;

pub(super) fn caption(text: &'static str) -> Div {
    div()
        .flex_none()
        .mt(px(16.))
        .mb(px(6.))
        .text_color(rgb(MUTED))
        .text_size(px(11.6))
        .line_height(px(14.))
        .child(text)
}

pub(super) fn stack() -> Div {
    col().gap(px(3.)).p(px(3.)).flex_none()
}

pub(super) fn segments() -> Div {
    row().gap(px(3.)).p(px(3.)).flex_none()
}

pub(super) fn segment(
    cx: &Context<Point>,
    id: &'static str,
    active: bool,
    action: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(29.))
        .gap(px(6.))
        .flex_1()
        .min_w_0()
        .justify_center()
        .cursor_pointer()
        .rounded_full()
        .text_size(px(14.5))
        .line_height(px(17.))
        .text_color(rgb(MUTED))
        .when(active, |el| {
            el.bg(rgb(INK))
                .text_color(rgb(DARK))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!active, |el| {
            el.hover(|e| e.bg(rgb(THIRD)).text_color(rgb(INK)))
        })
        .active(|e| e.relative().top(px(1.)))
        .on_click(cx.listener(move |s, _, _, cx| {
            action(s, cx);
            cx.notify()
        }))
}

pub(super) fn option(
    cx: &Context<Point>,
    id: &'static str,
    title: &'static str,
    glyph: &'static str,
    active: bool,
    action: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    segment(cx, id, active, action)
        .flex_none()
        .justify_start()
        .h(px(33.))
        .px(px(14.))
        .child(icon(glyph, if active { DARK } else { MUTED }, 16.).flex_none())
        .child(div().min_w_0().truncate().child(title))
}

pub(super) fn new_button(
    cx: &Context<Point>,
    id: &'static str,
    title: &'static str,
    action: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .debug_selector(move || id.into())
        .flex_none()
        .h(px(37.))
        .mt(px(6.))
        .w_full()
        .gap(px(8.))
        .justify_center()
        .cursor_pointer()
        .rounded(px(10.))
        .border_1()
        .border_dashed()
        .border_color(rgb(LINE))
        .text_color(rgb(MUTED))
        .hover(|e| e.bg(rgb(SUB)).border_color(rgb(MUTED)).text_color(rgb(INK)))
        .child(icon("plus", MUTED, 14.))
        .child(title)
        .on_click(cx.listener(move |s, _, _, cx| {
            action(s, cx);
            cx.notify()
        }))
}

fn reader_card(
    cx: &Context<Point>,
    key: String,
    device: String,
    name: String,
    size: Option<String>,
    active: bool,
) -> Stateful<Div> {
    let phone = size.is_none();
    let mut head = row()
        .h(px(26.))
        .gap(px(8.))
        .child(div().flex_1().min_w_0().truncate().child(name));
    if let Some(size) = size {
        head = head.child(
            div()
                .flex_none()
                .text_size(px(11.6))
                .text_color(rgb(MUTED))
                .child(size),
        )
    }
    col()
        .id(SharedString::from(key.clone()))
        .debug_selector(move || key.clone())
        .gap_0()
        .flex_none()
        .px(px(12.))
        .py(px(9.))
        .border_1()
        .border_color(rgb(if active { INK } else { THIRD }))
        .rounded(px(10.))
        .cursor_pointer()
        .when(active, |e| e.bg(rgb(SUB)))
        .hover(|e| e.bg(rgb(SUB)))
        .child(head.when(active, |e| e.child(icon("check", INK, 14.).flex_none())))
        .when(phone, |el| {
            el.child(
                div()
                    .text_color(rgb(MUTED))
                    .text_size(px(12.47))
                    .line_height(px(15.))
                    .child("Color pages exactly as downloaded, as a CBZ or PDF."),
            )
        })
        .on_click(cx.listener(move |s, _, _, cx| {
            if !active {
                s.save_reader_target(cx);
                s.settings.device.clone_from(&device);
                s.reader_changed();
                cx.notify()
            }
        }))
}

impl Point {
    fn reader_picker(&self, original: bool, cx: &Context<Self>) -> Div {
        let chosen = self.settings.device_profile().id;
        let mut cards = col().gap(px(6.)).pr(px(2.)).child(reader_card(
            cx,
            "original-quality".into(),
            device_profiles::PHONE_ORIGINAL_ID.into(),
            "Phone or tablet · original quality".into(),
            None,
            original,
        ));
        for (i, device) in self.settings.devices().into_iter().enumerate() {
            let size = device.inches_label();
            let active = device.id == chosen;
            cards = cards.child(reader_card(
                cx,
                format!("send-device-{i}"),
                device.id,
                device.name,
                Some(size),
                active,
            ));
        }
        let scroll = &self.ui.target.readers;
        let overflow = self.settings.custom_devices.len() > 4;
        col()
            .gap_0()
            .flex_none()
            .child(caption("Reader").mt_0())
            .child(
                div()
                    .relative()
                    .flex_none()
                    .max_h(px(300.))
                    .overflow_hidden()
                    .child(
                        div()
                            .id("reader-list")
                            .debug_selector(|| "reader-list".into())
                            .max_h(px(300.))
                            .track_scroll(scroll)
                            .overflow_y_scroll()
                            .when(overflow, |e| e.pr(px(12.)))
                            .child(cards),
                    )
                    .when(overflow, |el| {
                        el.child(
                            div().absolute().inset_0().child(styled_scrollbar(
                                gpui_component::scroll::Scrollbar::vertical(scroll)
                                    .id("readers-scroll"),
                            )),
                        )
                    }),
            )
            .child(new_button(cx, "send-add-reader", "New device", |s, _| {
                s.ui.section = 0;
                s.ui.add_device = false;
                s.go(Settings);
            }))
    }

    fn format_choices(&self, original: bool, width: f32, cx: &Context<Self>) -> Div {
        let mut body = col().gap_0().flex_none().child(caption("Format"));
        if original {
            let mut formats = segments();
            for format in OriginalFormat::ALL {
                let pdf = format == OriginalFormat::Pdf;
                let id = if pdf { "original-pdf" } else { "original-cbz" };
                formats = formats.child(
                    segment(cx, id, self.plan.as_pdf == pdf, move |s, _| {
                        s.plan.as_pdf = pdf
                    })
                    .child(format.label())
                    .child(field_help(format.label(), original_format_help(format)).ml(px(6.))),
                );
            }
            return body.child(formats);
        }
        let outputs = self.reader_outputs();
        let compact = width < outputs.len() as f32 * 78.;
        let mut formats = segments();
        for fmt in outputs {
            let help = format_help(fmt);
            formats = formats.child(
                segment(
                    cx,
                    fmt.label(),
                    self.edits.conversion.output() == fmt,
                    move |s, _| s.edit_outputs(|c| c.set_output(fmt)),
                )
                .when(compact, |e| e.gap(px(2.)).text_size(px(12.)))
                .child(fmt.label())
                .child(field_help(fmt.label(), help).when(!compact, |e| e.ml(px(6.)))),
            );
        }
        body = body.child(formats);
        let conversion = &self.edits.conversion;
        if conversion.offers_color(&self.settings.device_profile()) {
            let gray = conversion.black_and_white;
            body = body
                .child(
                    row()
                        .mt(px(16.))
                        .mb(px(6.))
                        .gap(px(6.))
                        .child(caption("Pages").mt_0().mb_0())
                        .child(field_help("pages-color", COLOR_HELP)),
                )
                .child(
                    segments()
                        .child(
                            segment(cx, "pages-gray", gray, |s, _| {
                                s.edit_outputs(|c| c.black_and_white = true)
                            })
                            .child("Black & white"),
                        )
                        .child(
                            segment(cx, "pages-color", !gray, |s, _| {
                                s.edit_outputs(|c| c.black_and_white = false)
                            })
                            .child("Color"),
                        ),
                )
                .when(!gray, |e| {
                    e.child(
                        div()
                            .mt(px(6.))
                            .text_size(px(12.47))
                            .text_color(rgb(MUTED))
                            .child(COLOR_NOTE),
                    )
                });
        }
        body
    }
    fn grouping(&self, cx: &Context<Self>) -> Div {
        let mut files = stack();
        for (i, (id, name, glyph)) in [
            ("group-0", "One file per series", "book-open"),
            ("group-1", "One file per chapter", "layers"),
            ("group-2", "One file every N chapters", "list-checks"),
        ]
        .into_iter()
        .enumerate()
        {
            files = files.child(option(
                cx,
                id,
                name,
                glyph,
                self.plan.grouping == i,
                move |s, _| s.plan.grouping = i,
            ));
        }
        let invalid = self
            .every_n
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
            .ok()
            .is_none_or(|n| n == 0);
        col()
            .gap_0()
            .flex_none()
            .child(caption("Files"))
            .child(files)
            .when(self.plan.grouping == 2, |el| {
                el.child(
                    row()
                        .flex_wrap()
                        .mt(px(8.))
                        .gap(px(10.))
                        .text_size(px(12.47))
                        .text_color(rgb(MUTED))
                        .child("Every")
                        .child(
                            div()
                                .debug_selector(|| "group-size".into())
                                .w(px(64.))
                                .h(px(35.))
                                .px_2()
                                .bg(rgb(SUB))
                                .rounded(px(13.))
                                .child(
                                    Input::new(&self.every_n)
                                        .appearance(false)
                                        .text_color(rgb(INK)),
                                ),
                        )
                        .child("chapters")
                        .when(invalid, |e| {
                            e.child(
                                div()
                                    .debug_selector(|| "invalid-group".into())
                                    .text_color(rgb(0xf08585))
                                    .child("Type a number"),
                            )
                        }),
                )
            })
    }
    pub(super) fn send_panel(&self, width: f32, original: bool, cx: &Context<Self>) -> Div {
        let inner = width - 41.;
        col()
            .w_full()
            .gap_0()
            .pt(px(4.))
            .px(px(14.))
            .pb(px(14.))
            .child(self.reader_picker(original, cx))
            .child(self.destination_picker(inner, cx))
            .child(self.format_choices(original, inner, cx))
            .child(self.grouping(cx))
    }
}
