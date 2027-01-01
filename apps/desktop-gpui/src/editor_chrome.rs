//! Navigation and the chapter overview share the editor's bounded thumbnail
//! cache. The overview scrolls independently of the narrow thumbnail rail.
use super::*;
use gpui_component::FocusTrapElement;
use std::time::Duration;

fn missing_thumb(i: usize) -> Div {
    col()
        .debug_selector(move || format!("failed-thumbnail-{}", i + 1))
        .relative()
        .size_full()
        .bg(white())
        .text_color(rgb(INK))
        .text_size(px(11.31))
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .child(format!("Page {}", i + 1)),
        )
        .child(icon("image", 0x207ebe, 16.))
}

impl Point {
    fn go_by(&mut self, delta: f32) {
        let n = self.ui.count;
        if n > 0 {
            let page = self
                .ui
                .page
                .saturating_add_signed(delta as isize)
                .min(n - 1);
            self.jump_preview(page);
        }
    }

    pub(super) fn page_jump(&self, cx: &Context<Self>) -> Div {
        let ed = &self.ui.editor;
        let count = self.ui.count;
        let field = row()
            .id("jump-field")
            .aria_label("Go to page")
            .gap_0()
            .debug_selector(|| "page-jump".into())
            .bg(rgb(SUB))
            .pr(px(9.))
            .pl(px(7.))
            .h(px(35.))
            .w(px(72.))
            .rounded(px(13.))
            .when(count == 0, |el| {
                el.child(
                    div()
                        .debug_selector(|| "page-jump-zero".into())
                        .flex_1()
                        .text_center()
                        .text_color(rgb(INK))
                        .child("0"),
                )
            })
            .when_some(ed.jump.as_ref().filter(|_| count != 0), |el, f| {
                el.child(
                    div().flex_1().min_w_0().h(px(30.)).child(
                        Input::new(f)
                            .aria_label("Go to page")
                            .appearance(false)
                            .text_color(rgb(INK))
                            .h(px(30.))
                            .text_align(TextAlign::Center)
                            .relative()
                            .top(px(-1.)),
                    ),
                )
            })
            .child(inspector::stepper(cx, "preview", |s, d, _| s.go_by(d)))
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
                let d = match e.keystroke.key.as_str() {
                    "up" => 1.,
                    "down" => -1.,
                    _ => return,
                };
                s.go_by(d);
                cx.stop_propagation();
                cx.notify()
            }));
        row()
            .gap(px(8.))
            .text_color(rgb(MUTED))
            .child("Page")
            .child(field)
            .child(format!("/ {count}"))
    }

    pub(super) fn editor_toolbar(&self, narrow: bool, cx: &Context<Self>) -> Div {
        row()
            .h(px(TOOLBAR))
            .w_full()
            .px(px(14.))
            .gap(px(12.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(THIRD))
            .bg(rgb(DARK))
            .child(self.page_jump(cx))
            .child(div().flex_1())
            .when(
                narrow && self.ui.compare && self.ui.controls.manual && self.ui.crop_key.is_some(),
                |el| {
                    el.child(button(cx, "Apply crop", true, |s, _| {
                        s.apply_crop(Some(s.crop))
                    }))
                },
            )
            .child(self.zoom_field(zoom::Target::Preview, cx))
    }

    fn thumb(&self, i: usize, large: bool, cx: &Context<Self>) -> Stateful<Div> {
        let (w, h) = if large { (88., 146.) } else { (56., 91.) };
        let active = self.ui.page == i;
        let hidden = self.ui.editor.overview && !large;
        let ed = &self.ui.editor;
        let missing = ed.original.as_ref().is_some_and(|strip| strip.failed(i));
        let image = ed
            .original
            .as_ref()
            .and_then(|strip| strip.full.get(&i))
            .or_else(|| ed.thumbs.get(&i));
        col()
            .id((if large { "grid-thumb" } else { "preview-thumb" }, i))
            .role(Role::Button)
            .aria_label(if missing {
                format!("Retry page {}", i + 1)
            } else {
                format!("Open page {}", i + 1)
            })
            .when(missing, |el| el.tooltip(tip("Retry preview")))
            .aria_selected(active)
            .tab_index(0)
            .focus_visible(button::focus_outline)
            .debug_selector(move || {
                if hidden {
                    format!("rail-thumb-{}", i + 1)
                } else {
                    format!("thumb-{}", i + 1)
                }
            })
            .gap(px(if large { 7. } else { 5. }))
            .w_full()
            .h(px(if large { 186. } else { 128. }))
            .text_size(px(if large { 12.325 } else { 11.31 }))
            .line_height(px(if large { 15. } else { 14. }))
            .text_color(rgb(if active { INK } else { MUTED }))
            .items_center()
            .justify_center()
            .cursor_pointer()
            .rounded(px(8.))
            .border_1()
            .border_color(if active {
                rgb(INK).into()
            } else if large {
                rgb(THIRD).into()
            } else {
                transparent_black()
            })
            .when(active, |el| el.bg(rgb(SUB)))
            .when(!active && large, |el| el.bg(rgb(BG)))
            .hover(move |e| {
                if large && !active {
                    e.border_color(rgb(LINE))
                } else {
                    e.bg(rgb(SUB))
                }
            })
            .child(
                div()
                    .w(px(w))
                    .h(px(h))
                    .bg(rgb(THIRD))
                    .when(!large, |e| e.rounded(px(3.)))
                    .overflow_hidden()
                    .when(missing, |el| el.child(missing_thumb(i)))
                    .when_some(image.filter(|_| !missing), |a, thumb| {
                        a.bg(white()).child(
                            img(thumb.clone())
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                                .with_fallback(move || missing_thumb(i).into_any_element()),
                        )
                    }),
            )
            .child(if large {
                format!("Page {}", i + 1)
            } else {
                (i + 1).to_string()
            })
            .on_click(cx.listener(move |s, _, _, cx| {
                if missing {
                    // A replacement may have a different aspect ratio.
                    // Relist off-thread and return to this page.
                    s.reset_preview();
                    s.ui.editor.retry_page = Some(i);
                } else {
                    s.jump_preview(i);
                }
                cx.notify()
            }))
    }

    pub(super) fn thumbnail_rail(&self, cx: &Context<Self>) -> Div {
        let ed = &self.ui.editor;
        let rows = self.ui.count as f32 * THUMB;
        let has_overview = !device_profiles::is_original(&self.settings.device);
        let footer = if has_overview { 40. } else { 0. };
        let mut rail = div().relative().w_full().h(px(8. + rows + footer + 8.));
        for i in ed.rail_items.clone() {
            rail = rail.child(
                div()
                    .absolute()
                    .left(px(6.))
                    .right(px(6.))
                    .top(px(8. + i as f32 * THUMB))
                    .child(self.thumb(i, false, cx)),
            );
        }
        let overview = button(cx, "Overview", false, |s, _| {
            s.ui.editor.grid.set_offset(point(px(0.), px(0.)));
            s.ui.editor.overview = true;
        })
        .debug_selector(|| "preview-overview".into())
        .tooltip(tip("See every page of the chapter at once"))
        .w_full()
        .px(px(4.))
        .h(px(34.))
        .occlude()
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.7))
        .bg(rgb(SUB));
        div()
            .relative()
            .w(px(RAIL))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(rgb(THIRD))
            .child(
                div()
                    .id("rail")
                    .debug_selector(|| "thumbnail-rail".into())
                    .size_full()
                    .track_scroll(&ed.rail)
                    .overflow_y_scroll()
                    .when(!cfg!(target_os = "linux"), |e| e.line_height(px(46.3)))
                    .child(rail),
            )
            .child(div().absolute().inset_0().child(styled_scrollbar(
                Scrollbar::vertical(&ed.rail).id("rail-scroll"),
            )))
            .when(has_overview, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .right(px(6.))
                        .top(px((8. + rows + 6.).min(ed.area - 42.)))
                        .child(overview),
                )
            })
    }
    pub fn editor_overview(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let ed = &self.ui.editor;
        if !ed.overview {
            return None;
        }
        let count = self.ui.count;
        let columns = ed.columns.max(1);
        let width = ed.grid_width;
        let cell_w = (width - 38. + 12.) / columns as f32;
        let mut tiles = div()
            .relative()
            .w_full()
            .h(px(36. + GRID_ROW * count.div_ceil(columns) as f32 - 12.));
        for i in ed.small.clone() {
            tiles = tiles.child(
                div()
                    .absolute()
                    .w(px(cell_w - 12.))
                    .left(px(18. + (i % columns) as f32 * cell_w))
                    .top(px(18. + (i / columns) as f32 * GRID_ROW))
                    .child(self.thumb(i, true, cx)),
            );
        }
        let close = button_base(cx, "overview-close", false, |s, _| {
            s.close_overview();
        })
        .debug_selector(|| "overview-close".into())
        .aria_label("Close")
        .tooltip(tip("Close"))
        .child(icon("x", INK, 16.));
        let grid = div()
            .relative()
            .min_h_0()
            .child(
                div()
                    .id("overview-grid")
                    .debug_selector(|| "overview-grid".into())
                    .max_h_full()
                    .track_scroll(&ed.grid)
                    .overflow_y_scroll()
                    .child(tiles),
            )
            .child(div().absolute().inset_0().child(styled_scrollbar(
                Scrollbar::vertical(&ed.grid).id("overview-scroll"),
            )));
        let panel = col()
            .id("overview")
            .relative()
            .occlude()
            .debug_selector(|| "overview-panel".into())
            .gap_0()
            .w(px(width))
            .max_h(relative(0.88))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(LINE))
            .overflow_hidden()
            .bg(rgb(DARK))
            .child(
                row()
                    .h(px(63.))
                    .px(px(18.))
                    .justify_between()
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(THIRD))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::BOLD)
                            .child(format!("Chapter overview · {count} reader pages")),
                    )
                    .child(close),
            )
            .child(grid);
        let backdrop = div()
            .id("close-overview")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x000000bf))
            .on_click(cx.listener(|s, _, _, cx| {
                s.close_overview();
                cx.notify()
            }));
        let (index, scope) = self.dialogs.mount(cx);
        let host = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .tab_group()
            .focus_trap(("overview", index), &scope)
            .role(Role::Dialog)
            .aria_label("Chapter page overview");
        if self.settings.animations == library::Animations::Snappy {
            return Some(host.child(backdrop).child(panel));
        }
        Some(
            host.child(
                backdrop.with_animation(
                    "overview-in",
                    Animation::new(Duration::from_millis(200))
                        .with_easing(|t| ease(t, [0., 0., 0.58, 1.])),
                    |e, t| e.opacity(t),
                ),
            )
            .child(
                panel.with_animation(
                    "overview-pop",
                    Animation::new(Duration::from_millis(260))
                        .with_easing(|t| ease(t, [0.2, 0.9, 0.3, 1.])),
                    move |el, t| {
                        el.opacity(t)
                            .top(px(22. * (1. - t)))
                            .w(px(width * (0.97 + 0.03 * t)))
                    },
                ),
            ),
        )
    }

    pub(super) fn comparison_header(&self) -> Div {
        let ed = &self.ui.editor;
        let (w, h) = self.ui.dimensions.unwrap_or_else(|| {
            let device = self.settings.device_profile();
            (device.width, device.height)
        });
        let caption = || {
            div()
                .flex_1()
                .min_w_0()
                .text_center()
                .truncate()
                .text_color(rgb(MUTED))
                .text_size(px(11.6))
                .line_height(px(14.))
        };
        let compare = self.ui.compare;
        let kind = if ed.strip {
            "Source section · joined strip"
        } else {
            "Source artwork"
        };
        let note = if self.ui.controls.manual {
            format!("{kind} · drag the edges to crop")
        } else {
            kind.to_owned()
        };
        row()
            .absolute()
            .top_0()
            .w_full()
            .items_start()
            .gap(px(PAD))
            .h(px(if compare { 36. } else { 62. }))
            .pt(px(if compare { 12. } else { 38. }))
            .px(px(PAD))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(BG), 0.78),
                linear_color_stop(rgba(BG << 8), 1.),
            ))
            .when(compare, |el| {
                el.child(
                    caption()
                        .mr(px(44.))
                        .debug_selector(|| "source-title".into())
                        .child(note),
                )
            })
            .child(
                caption()
                    .when(compare, |e| e.ml(px(44.)))
                    .debug_selector(|| "reader-title".into())
                    .child(format!("Reader result · {w} × {h}")),
            )
    }
    pub(super) fn compare_toggle(&self, cx: &Context<Self>) -> Div {
        let on = self.ui.compare;
        let toggle = button(cx, "Compare", on, |s, _| {
            s.ui.compare ^= true;
            s.ui.editor.work = None;
        })
        .debug_selector(|| "preview-compare".into())
        .effect(Effect::Compare(on))
        .aria_toggled(on.into())
        .tooltip(tip("Show the downloaded artwork beside each reader page"))
        .w(px(84.))
        .px_0()
        .h(px(24.))
        .rounded_t_none()
        .rounded_b(px(11.))
        .occlude()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(11.31))
        .border_1()
        .border_t_0()
        .when(!on, |e| e.bg(rgb(SUB)).text_color(rgb(MUTED)));
        div()
            .absolute()
            .top_0()
            .left(relative(0.5))
            .ml(px(-42.))
            .child(toggle)
    }
}
