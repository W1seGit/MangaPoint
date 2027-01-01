//! Shared chrome for the five resizable panels and the pinned chapter controls.
use super::*;
use gpui_component::scroll::Scrollbar;

#[derive(IntoElement)]
pub(super) struct Heading(Stateful<Div>);
impl Styled for Heading {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}
impl RenderOnce for Heading {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.0.interactivity().element_id.clone().unwrap();
        window.with_id(id, |window| {
            let (heading, over) = track_hover(self.0, window, cx);
            let t = animate_value(
                "highlight",
                f32::from(over),
                0.18,
                [0.25, 0.1, 0.25, 1.],
                window,
                cx,
            );
            heading
                .bg(mix_color(THIRD, 0x52413a, t))
                .text_color(mix_color(INK, LIGHT, t))
        })
    }
}

pub(super) fn bar(s: &Point, i: usize, cx: &Context<Point>) -> Heading {
    let (title, asset) = [
        ("PRESETS", "layers"),
        ("EDIT", "sliders-horizontal"),
        ("SERIES", "book-open"),
        ("CHAPTERS", "list-checks"),
        ("SEND TO", "file-down"),
    ][i];
    let direction = if s.plan.folded[i] {
        "chevron-right"
    } else {
        "chevron-down"
    };
    Heading(
        row()
            .id(("panel-heading", i))
            .gap_0()
            .border_t_1()
            .border_color(rgb(0x5a4739))
            .h(px(40.))
            .flex_none()
            .w_full()
            .child(
                row()
                    .id(("panel", i))
                    .button_role(title)
                    .aria_expanded(!s.plan.folded[i])
                    .debug_selector(move || format!("panel-{i}"))
                    .px(px(12.))
                    .h_full()
                    .flex_1()
                    .gap(px(8.))
                    .min_w_0()
                    .cursor_pointer()
                    .child(button_icon(direction, 15.))
                    .child(button_icon(asset, 15.))
                    .child(
                        div()
                            .font_family(PIXEL)
                            .text_size(px(13.775))
                            .line_height(px(17.))
                            .whitespace_nowrap()
                            .child(title),
                    )
                    .when(i == 3, |el| {
                        el.child(div().flex_1()).child(
                            div()
                                .font_family(PIXEL)
                                .text_size(px(12.47))
                                .text_color(rgb(0x817f7f))
                                .whitespace_nowrap()
                                .child(format!(
                                    "{} of {}",
                                    s.export_keys.len(),
                                    s.export_book().map_or(0, |b| b.chapters.len())
                                )),
                        )
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.toggle_panel(i);
                        cx.notify()
                    })),
            )
            .when(i == 2, |el| {
                el.child(
                    button_base(cx, "add-series", false, |s, _| s.open_picker())
                        .debug_selector(|| "add-series".into())
                        .aria_label("Add another series to this export")
                        .tooltip(tip("Add another series to this export"))
                        .gap(px(8.))
                        .h(px(34.))
                        .px(px(16.))
                        .mr(px(12.))
                        .font_family(PIXEL)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.05))
                        .text_color(rgb(0x817f7f))
                        .bg(rgba(0))
                        .child(button_icon("plus", 14.))
                        .child("Add"),
                )
            }),
    )
}

impl Point {
    pub(super) fn panel_body(&self, i: usize, body: Div, cx: &Context<Self>) -> Div {
        let id = [
            "presets",
            "edit-panel",
            "series-list",
            "chapters",
            "destination",
        ][i];
        let handle = &self.ui.panel_scroll[i];
        let h = self.ui.split.heights[i]
            + if i == 4 && self.ui.split.heights[3] > 0. {
                1.
            } else {
                0.
            };
        let entity = cx.weak_entity();
        let measured = handle.clone();
        let gutter = if handle.max_offset().y > px(0.) {
            12.
        } else {
            0.
        };
        div()
            .relative()
            .h(px(h))
            // Reserve scroll space as soon as the child has been measured.
            // Waiting for pointer input can reflow the button being pressed.
            .on_children_prepainted(move |_, window, cx| {
                if (measured.max_offset().y > px(0.)) != (gutter > 0.) {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .min_h_0()
            .flex_none()
            .overflow_hidden()
            .child(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .size_full()
                    .track_scroll(handle)
                    .overflow_y_scroll()
                    .pr(px(gutter))
                    .child(body.when(i == 1, |e| e.line_height(relative(1.5)))),
            )
            .child(div().absolute().inset_0().child(styled_scrollbar(
                Scrollbar::vertical(handle).id(("panel-scroll", i)),
            )))
    }

    fn export_chapter(&self, i: usize, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let b = self.export_book()?;
        let c = b.chapters.get(i)?;
        let key = c.key.clone();
        let selected = self.export_keys.contains(&key);
        let shown = self.ui.chapter == i;
        let already = self.ui.exported.contains(&key);
        let check = div()
            .id(("include", i))
            .checkbox_role(format!("Include {} in the export", c.name), selected)
            .tooltip(tip("Include this chapter in the export"))
            .ml(px(2.))
            .mr(px(2.))
            .debug_selector(move || format!("include-chapter-{i}"))
            .flex_none()
            .cursor_pointer()
            .child(checkbox(selected))
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                s.toggle_export_key(&key);
                cx.notify();
            }));
        let bytes = if b.is_sample() {
            preview::sample_bytes().unwrap_or(0)
        } else {
            c.bytes
        };
        Some(
            row()
                .id(("export-ch", i))
                .w_full()
                .gap(px(10.))
                .px(px(4.))
                .h(px(33.))
                .rounded(px(6.))
                .text_size(px(14.5))
                .line_height(px(17.))
                .when(shown, |el| el.bg(rgb(THIRD)))
                .when(!shown, |el| el.hover(|e| e.bg(rgb(SUB))))
                .when(!selected, |el| el.opacity(0.5))
                .child(check)
                .child(
                    row()
                        .id(("chapter-preview", i))
                        .button_role(format!("Show {} in the preview", c.name))
                        .aria_selected(shown)
                        .tooltip(tip("Show this chapter in the preview"))
                        .debug_selector(move || format!("show-chapter-{i}"))
                        .gap(px(10.))
                        .min_w_0()
                        .flex_1()
                        .h_full()
                        .cursor_pointer()
                        .child(
                            div().w(px(44.)).truncate().text_color(rgb(0x817f7f)).child(
                                c.number
                                    .map(wording::format_number)
                                    .unwrap_or_else(|| "–".into()),
                            ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .id(("chapter-title", i))
                                .tooltip(tip(c.name.clone()))
                                .min_w_0()
                                .truncate()
                                .when(shown, |el| el.font_weight(FontWeight::SEMIBOLD))
                                .child(c.name.clone()),
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if s.ui.chapter != i {
                                s.ui.chapter = i;
                                s.ui.page = 0;
                                s.reset_preview();
                            }
                            s.ui.tab = 0;
                            cx.notify()
                        })),
                )
                .when(already, |el| {
                    el.child(
                        div()
                            .id(("chapter-exported", i))
                            .tooltip(tip("Already in an export"))
                            .rounded_full()
                            .px(px(6.))
                            .h(px(17.))
                            .bg(rgb(SUB))
                            .text_size(px(10.5))
                            .text_color(rgb(0x817f7f))
                            .child("exported"),
                    )
                })
                .child(
                    div()
                        .text_size(px(12.47))
                        .text_color(rgb(0x817f7f))
                        .whitespace_nowrap()
                        .child(wording::human_bytes(bytes)),
                ),
        )
    }

    pub(super) fn chapters_panel(&self, n: usize, width: f32, cx: &Context<Self>) -> Div {
        let all = self.export_keys.len() == n;
        let h = self.ui.split.heights[3];
        let scroll = &self.ui.chapters_scroll;
        // A validation message can wrap when the column is narrowed.
        // Reserve the gutter only when the measured list actually scrolls.
        let measured = scroll.0.borrow().base_handle.clone();
        let overflow = measured.max_offset().y > px(0.);
        let entity = cx.weak_entity();
        let toggle = row()
            .id("every-chapter")
            .checkbox_role("Every chapter", all)
            .cursor_pointer()
            .debug_selector(|| "select-all-chapters".into())
            .pl(px(6.))
            .pr(px(4.))
            .gap(px(12.))
            .h_full()
            .text_size(px(14.5))
            .font_weight(FontWeight::MEDIUM)
            .child(checkbox(all))
            .child("Every chapter")
            .on_click(cx.listener(move |s, _, _, cx| {
                let keys = if all {
                    BTreeSet::new()
                } else {
                    s.export_book()
                        .into_iter()
                        .flat_map(|b| b.chapters.iter().map(|c| c.key.clone()))
                        .collect()
                };
                s.set_export_keys(keys);
                s.ui.range_error = None;
                cx.notify();
            }));
        let range = div()
            .id("export-range-entry")
            .tooltip(tip("Export only these chapters. Press Enter or Select."))
            .debug_selector(|| "export-range".into())
            .flex_1()
            .min_w_0()
            .h(px(35.))
            .rounded(px(13.))
            .bg(rgb(SUB))
            .relative()
            // The text field normally ellipsizes placeholders. Let the
            // example use all available space as the split pane resizes.
            .when(self.export_range.read(cx).text().len() == 0, |v| {
                v.child(
                    div()
                        .absolute()
                        .debug_selector(|| "export-range-hint".into())
                        .left(px(14.))
                        .right(px(14.))
                        .top(px(9.))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_size(px(14.5))
                        .line_height(px(17.))
                        .text_color(rgb(0x63534a))
                        .child("Range: 1-20, 25, 30-"),
                )
            })
            .child(
                Input::new(&self.export_range)
                    .aria_label("Chapter range")
                    .appearance(false)
                    .relative()
                    .top(px(2.))
                    .px(px(14.))
                    .text_size(px(14.5))
                    .text_color(rgb(INK)),
            );
        let select = button(cx, "Select", false, |s, cx| s.apply_export_range(cx))
            .h(px(34.))
            .px(px(15.5))
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(13.05));
        let fields = row().gap(px(6.)).min_w_0().child(range).child(select);
        let toolbar = if width < 323. {
            col()
                .gap_0()
                .px(px(14.))
                .child(row().h(px(30.)).child(toggle))
                .child(fields.h(px(37.)))
        } else {
            col().gap_0().px(px(14.)).pt(px(8.)).child(
                row()
                    .h(px(37.))
                    .gap(px(10.))
                    .child(toggle)
                    .child(fields.flex_1()),
            )
        };
        let list = uniform_list(
            "send-chapters",
            n,
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| s.export_chapter(i, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .pb(px(14.))
        .track_scroll(scroll);
        col()
            .on_children_prepainted(move |_, window, cx| {
                if (measured.max_offset().y > px(0.)) != overflow {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .h(px(h))
            .relative()
            .gap_0()
            .overflow_hidden()
            .flex_none()
            .child(
                col()
                    .size_full()
                    .gap_0()
                    .when(overflow, |el| el.pr(px(12.)))
                    .child(
                        col()
                            .gap_0()
                            .flex_none()
                            .border_b_1()
                            .border_color(rgb(THIRD))
                            .child(toolbar)
                            .when_some(self.ui.range_error.clone(), |el, msg| {
                                el.child(
                                    div()
                                        .debug_selector(|| "chapter-range-error".into())
                                        .px(px(14.))
                                        .pb(px(8.))
                                        .text_size(px(11.6))
                                        .line_height(px(17.))
                                        .text_color(rgb(0xf08585))
                                        .child(msg),
                                )
                            }),
                    )
                    .child(col().gap_0().flex_1().min_h_0().px(px(14.)).child(list)),
            )
            .when(overflow, |el| {
                let max = scroll.0.borrow().base_handle.max_offset().y;
                el.child(
                    div().absolute().inset_0().child(styled_scrollbar(
                        Scrollbar::vertical(scroll)
                            .id("export-chapter-scroll")
                            .scroll_size(size(px(width), px(h) + max)),
                    )),
                )
            })
    }
}
