//! Import UI. Chapter inputs are materialized as the list scrolls, while
//! each draft owns its edit state and the height of its expanding panel.
use super::*;

fn small() -> Div {
    div()
        .text_size(px(12.47))
        .line_height(px(18.))
        .text_color(rgb(MUTED))
}

fn warning(msg: impl Into<SharedString>) -> Div {
    row()
        .mt(px(6.))
        .gap(px(6.))
        .flex_none()
        .child(icon("triangle-alert", WARN, 13.).flex_none())
        .child(
            small()
                .min_w_0()
                .flex_1()
                .text_color(rgb(WARN))
                .child(msg.into()),
        )
}

fn error(msg: &str) -> Div {
    row()
        .px(px(14.))
        .py(px(9.))
        .gap(px(10.))
        .rounded(px(13.))
        .flex_none()
        .border_1()
        .border_color(rgba(0xf0787866))
        .bg(rgba(0xf078781a))
        .text_color(rgb(0xf08585))
        .child(icon("circle-alert", 0xf08585, 16.).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.47))
                .line_height(px(18.))
                .child(msg.to_string()),
        )
}

fn ghost(
    cx: &Context<Point>,
    id: &'static str,
    glyph: &'static str,
    size: f32,
    tip: &'static str,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Button {
    button_base(cx, id, false, click)
        .debug_selector(move || id.into())
        .px(px(16.))
        .w(px(size + 32.))
        .h(px(34.))
        .bg(transparent_black())
        .text_color(rgb(MUTED))
        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx))
        .child(icon(glyph, MUTED, size))
}

fn input(text: &Field, label: &'static str, window: &Window, cx: &App) -> Div {
    let number = label == "Chapter number";
    let title = label == "Title";
    let focused = text.read(cx).focus_handle(cx).is_focused(window);
    div()
        .h(px(35.))
        .rounded(px(13.))
        .bg(rgb(SUB))
        .when_else(
            number,
            |v| v.w(px(74.)).flex_none(),
            |v| v.flex_1().min_w_0(),
        )
        .when(focused, |v| v.border_1().border_color(rgb(INK)))
        .child(
            Input::new(text)
                .aria_label(label)
                .appearance(false)
                .focus_bordered(false)
                .text_size(px(14.5))
                .text_color(rgb(INK))
                .when(title, |v| v.font_weight(FontWeight::SEMIBOLD))
                .when_else(number, |v| v.text_center(), |v| v.px(px(14.))),
        )
}

#[derive(IntoElement)]
struct CoverButton(usize, WeakEntity<Point>);

impl RenderOnce for CoverButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = window.use_state(cx, |_, _| false);
        let opacity = animate_value(
            "cover-hover",
            f32::from(*hovered.read(cx)),
            0.16,
            [0.25, 0.1, 0.25, 1.],
            window,
            cx,
        );
        col()
            .id("change-cover")
            .absolute()
            .inset_0()
            .gap(px(6.))
            .items_center()
            .justify_center()
            .debug_selector(|| "import-cover-change".into())
            .cursor_pointer()
            .bg(rgba(0x0000009e))
            .text_color(white())
            .text_size(px(11.89))
            .line_height(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .opacity(opacity)
            .child(icon("image", 0xffffff, 18.))
            .child("Change")
            .tooltip_show_delay(std::time::Duration::from_secs(1))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new("Choose a different cover picture")
                    .build(window, cx)
            })
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |hover, cx| {
                    *hover = *over;
                    cx.notify();
                })
            })
            .on_click(move |_, _, cx| {
                let _ = self.1.update(cx, |s, cx| {
                    s.choose_import_cover(self.0, cx);
                    cx.notify();
                });
            })
    }
}

fn placement(
    id: usize,
    i: usize,
    ch: &import::ImportChapter,
    selected: Option<usize>,
    cx: &Context<Point>,
) -> Div {
    let value = if ch.skip {
        0
    } else {
        match ch.into {
            Placement::Append(_) => 1,
            Placement::Replace(_) => 2,
            Placement::New => 3,
        }
    };
    let field = select::field("import-place", PLACEMENTS[value], selected.is_some()).on_click(
        cx.listener(move |s, _, w, cx| {
            w.focus(&s.page_focus, cx);
            s.review.choice = Some(Choice {
                book: id,
                chapter: i,
                cursor: select::Cursor::new(value),
            });
            cx.notify();
        }),
    );
    let mut control = col()
        .relative()
        .gap_0()
        .flex_none()
        .w(px(190.))
        .child(field);
    if let Some(current) = selected {
        let mut menu = select::surface(190.).on_mouse_down_out(cx.listener(|s, _, _, cx| {
            s.review.choice = None;
            cx.stop_propagation();
            cx.notify();
        }));
        for (j, label) in PLACEMENTS.into_iter().enumerate() {
            menu = menu.child(
                select::option(("place", j), label, j == current)
                    .debug_selector(move || format!("import-placement-{j}"))
                    .on_hover(cx.listener(move |s, over, _, cx| {
                        if *over
                            && let Some(menu) = &mut s.review.choice
                            && menu.cursor.index != j
                        {
                            menu.cursor.index = j;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.review.place(id, i, j);
                        cx.notify();
                    })),
            );
        }
        control = control.child(reader_menu(menu, 0.));
    }
    control
}

impl Point {
    fn import_chapter(
        &mut self,
        id: usize,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = self
            .review
            .choice
            .as_ref()
            .filter(|m| m.book == id && m.chapter == i)
            .map(|m| m.cursor.index);
        let Some(d) = self.review.draft_mut(id) else {
            return div();
        };
        let ch = &d.book.chapters[i];
        let (number, name) = d.chapter_fields.entry(i).or_insert_with(|| {
            let number = field(
                &ch.number.map(import::plain).unwrap_or_default(),
                "No.",
                window,
                cx,
            );
            cx.subscribe(&number, move |s, input, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    s.edit_number(id, i, &input.read(cx).value());
                    cx.notify();
                }
            })
            .detach();
            (number, field(&ch.name, "", window, cx))
        });
        let mut line = row()
            .w_full()
            .gap(px(8.))
            .when(i + 1 < d.book.chapters.len(), |v| v.pb(px(6.)));
        if ch.meets.is_some() {
            line = line.child(placement(id, i, ch, selected, cx));
        } else {
            line = line.child(
                checkbox(!ch.skip)
                    .mx(px(2.))
                    .id(("include", i))
                    .debug_selector(|| "import-include".into())
                    .cursor_pointer()
                    .tooltip(|w, cx| {
                        gpui_component::tooltip::Tooltip::new("Import this chapter").build(w, cx)
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(d) = s.review.draft_mut(id) {
                            d.include(i, d.book.chapters[i].skip);
                        }
                        cx.notify();
                    })),
            );
        }
        let opacity = if ch.meets.is_none() && ch.skip {
            0.5
        } else {
            1.
        };
        line.child(input(number, "Chapter number", window, cx).opacity(opacity))
            .child(input(name, "Chapter name", window, cx).opacity(opacity))
            .child(
                small()
                    .min_w(px(62.))
                    .text_right()
                    .whitespace_nowrap()
                    .child(quantity(ch.pages.len(), "page")),
            )
    }

    fn chapter_rows(&self, d: &Draft, cx: &Context<Self>) -> Div {
        let id = d.id;
        let n = d.book.chapters.len();
        let natural = (n * 41 + d.conflicts * 10).saturating_sub(6) as f32;
        let h = natural.min(202.);
        let rows = list(
            d.rows.clone(),
            cx.processor(move |s, i: usize, w, cx| {
                s.import_chapter(id, i, w, cx)
                    .id(("chapter", i))
                    .into_any_element()
            }),
        )
        .size_full();
        div()
            .mt(px(12.))
            .p(px(8.))
            .bg(rgb(DARK))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(THIRD))
            .relative()
            .flex_none()
            .child(
                div()
                    .h(px(h))
                    .when(h < natural, |v| v.pr(px(12.)))
                    .child(rows),
            )
            .when(h < natural, |v| {
                v.child(page_scrollbar(
                    "import-chapter-scroll",
                    &d.rows,
                    size(px(0.), px(h)),
                ))
            })
    }

    fn draft_card(
        &self,
        d: &Draft,
        first: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = d.id;
        let full = self.settings.animations == library::Animations::Clean;
        let adding = self.review.target.is_some();
        let details = !adding && (!self.review.combine || first);
        let now = cx.background_executor().now();
        let entering = if full {
            ease(
                now.duration_since(d.arrived).as_secs_f32() / 0.28,
                [0.2, 0.8, 0.2, 1.],
            )
        } else {
            1.
        };
        let exiting = d
            .leaving
            .map(|t| {
                ease(
                    now.duration_since(t).as_secs_f32() / 0.2,
                    [0.25, 0.1, 0.25, 1.],
                )
            })
            .unwrap_or(0.);
        let expansion = d.expansion(now, full);
        if entering < 1. || d.leaving.is_some() || expansion != f32::from(d.open) {
            window.request_animation_frame();
        }
        let mut bar = row()
            .py(px(8.))
            .px(px(10.))
            .gap(px(10.))
            .flex_none()
            .child(ghost(
                cx,
                "import-fold",
                if d.open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                15.,
                if d.open { "Fold this up" } else { "Open this" },
                move |s, cx| {
                    if let Some(d) = s.review.draft_mut(id) {
                        let now = cx.background_executor().now();
                        d.folded = Some((now, d.expansion(now, full)));
                        d.open = !d.open;
                    }
                },
            ));
        let title = &d.fields.read(cx).title;
        bar = bar.child(if details {
            input(title, "Title", window, cx).debug_selector(|| "import-title".into())
        } else {
            let text = title.read(cx).value();
            let value = if text.trim().is_empty() {
                d.book.label.clone()
            } else {
                text.to_string()
            };
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::BOLD)
                .truncate()
                .child(value)
        });
        let source = d.book.label.clone();
        bar = bar
            .child(
                small()
                    .id("import-file")
                    .min_w_0()
                    .w(px(200.))
                    .text_right()
                    .truncate()
                    .tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(source.clone()).build(w, cx)
                    })
                    .child(d.book.label.clone()),
            )
            .child(
                div()
                    .bg(rgb(THIRD))
                    .rounded_full()
                    .px(px(8.))
                    .text_size(px(11.31))
                    .line_height(px(16.))
                    .flex_none()
                    .child(d.book.format.label()),
            )
            .child(ghost(
                cx,
                "import-remove",
                "x",
                15.,
                "Leave this out of the import",
                move |s, cx| {
                    if let Some(d) = s.review.draft_mut(id) {
                        d.leaving = Some(cx.background_executor().now());
                    }
                },
            ));
        let card = col()
            .id(("import-book", id))
            .relative()
            .top(px(10. * (1. - entering)))
            .left(px(24. * exiting))
            .opacity(entering * (1. - exiting))
            .when(exiting > 0., |v| {
                v.mx(px(8. * exiting)).block_mouse_except_scroll()
            })
            .gap_0()
            .flex_none()
            .rounded(px(10.))
            .bg(rgb(SUB))
            .border_1()
            .border_color(rgb(THIRD))
            .child(bar);
        if expansion == 0. && !d.open {
            return card;
        }
        let mut body = row()
            .flex_none()
            .gap(px(14.))
            .p(px(12.))
            .pt(px(4.))
            .items_start();
        if !adding {
            let cover = div()
                .relative()
                .flex_none()
                .w(px(112.))
                .h(px(168.))
                .rounded(px(6.))
                .overflow_hidden()
                .bg(rgb(THIRD))
                .when_some(d.image.clone(), |v, image| {
                    v.child(
                        img(image)
                            .size_full()
                            .rounded(px(6.))
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .when(d.image.is_none(), |v| v.child(illustrations::placeholder()))
                .when(details, |v| v.child(CoverButton(id, cx.weak_entity())));
            body = body.child(cover);
        }
        let main=col().gap_0().flex_1().min_w_0()
            .child(small().mt(px(2.)).h(px(19.)).child(format!("{} · {}",quantity(d.book.chapters.len(),"chapter"),quantity(d.page_count,"page"))))
            .children(d.book.warnings.iter().map(|msg|warning(msg.clone())))
            .when(details,|v|v.child(div().mt(px(12.)).flex_none().child(d.fields.clone())))
            .child(self.chapter_rows(d,cx))
            .when(!adding,|v|v.child(row().mt(px(4.)).gap(px(10.)).min_h(px(18.))
                .child(small().child("Leave a number empty to give it the next one."))
                .child(field_help("import-number-help","A chapter without a number takes the next free number in the series. A chapter whose number the series already has is left out, unless you choose to add its pages, replace it or keep both."))));
        let height = d.height.clone();
        card.child(
            col()
                .gap_0()
                .flex_none()
                .overflow_hidden()
                .when(expansion < 1., |v| v.h(px(height.get() * expansion)))
                .on_children_prepainted(move |bounds, _, _| {
                    if let Some(b) = bounds.first() {
                        height.set(b.size.height.into());
                    }
                })
                .child(body.child(main)),
        )
    }

    fn review_actions(&self, n: usize, cx: &Context<Self>) -> Div {
        let r = &self.review;
        let pages = quantity(r.pages(), "page");
        let caption = if r.target.is_some() {
            "Add the pages".into()
        } else if r.combine && n > 1 {
            format!("Import as one series ({pages})")
        } else {
            format!("Import {} ({pages})", quantity(n, "book"))
        };
        let mut actions = modal_actions().flex_none().child(
            modal_button(cx, "import-cancel", "Cancel", Tone::Normal, |s, _| {
                s.close_import()
            })
            .bg(transparent_black())
            .text_color(rgb(MUTED)),
        );
        for (folder, id, label, glyph, tip) in [
            (
                false,
                "add-files",
                "Add more files",
                "file-up",
                "Add more books and pictures to this list",
            ),
            (
                true,
                "add-directory",
                "Add a folder",
                "folder-open",
                "Add a folder to this list",
            ),
        ] {
            actions = actions.child(
                button_base(cx, id, false, move |s, cx| s.file_dialog(folder, false, cx))
                    .h(px(38.))
                    .gap(px(8.))
                    .px(px(18.))
                    .text_size(px(13.775))
                    .font_weight(FontWeight::MEDIUM)
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .child(icon(glyph, INK, 16.))
                    .child(label),
            );
        }
        actions.child(
            button_base(cx, "import-commit", true, |s, cx| s.commit_review(cx))
                .h(px(38.))
                .px(px(18.))
                .text_size(px(13.775))
                .font_weight(FontWeight::SEMIBOLD)
                .debug_selector(|| "import-commit".into())
                .disabled(!r.ready() || self.busy)
                .child(caption),
        )
    }

    fn import_result(&self, mut body: Stateful<Div>, cx: &Context<Self>) -> (Stateful<Div>, Div) {
        let mut successes = vec![];
        for report in self.review.reports.iter().filter_map(|r| r.as_ref().ok()) {
            successes.push(report.id.clone());
            let details = col()
                .gap_0()
                .min_w_0()
                .flex_1()
                .child(
                    row()
                        .gap(px(4.))
                        .line_height(px(17.))
                        .flex_wrap()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .child(report.title.clone()),
                        )
                        .when(report.chapters > 0, |v| {
                            v.child(div().text_color(rgb(MUTED)).child(format!(
                                "· {}, {}",
                                quantity(report.chapters, "chapter"),
                                quantity(report.pages, "page")
                            )))
                        }),
                )
                .when(report.already > 0, |v| {
                    v.child(small().child(format!(
                        "{} already in the series, left out.",
                        quantity(report.already, "chapter")
                    )))
                })
                .when(report.skipped > 0, |v| {
                    v.child(warning(format!(
                        "{} could not be read, and left out.",
                        quantity(report.skipped, "page")
                    )))
                });
            body = body.child(
                row()
                    .items_start()
                    .flex_none()
                    .gap(px(10.))
                    .px(px(2.))
                    .py(px(8.))
                    .child(icon("circle-check", 0x7fd18b, 16.))
                    .child(details),
            );
        }
        if self.review.reports.is_empty() {
            body = body.child(
                div()
                    .text_color(rgb(MUTED))
                    .child("There was nothing to add."),
            );
        }
        body = body.children(
            self.review
                .reports
                .iter()
                .filter_map(|r| r.as_ref().err())
                .map(|msg| error(msg)),
        );
        let mut actions = modal_actions().flex_none().child(modal_button(
            cx,
            "import-done",
            "Done",
            Tone::Normal,
            |s, _| s.close_import(),
        ));
        if let [id] = successes.as_slice() {
            let id = id.clone();
            actions = actions.child(modal_button(
                cx,
                "import-open",
                "Open it",
                Tone::Primary,
                move |s, _| {
                    s.close_import();
                    s.select(id.clone());
                },
            ));
        } else if !successes.is_empty() {
            actions = actions.child(modal_button(
                cx,
                "import-library",
                "Go to the library",
                Tone::Primary,
                |s, _| {
                    s.close_import();
                    s.go(Library);
                },
            ));
        }
        (body, actions)
    }

    pub fn import_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.review.active() {
            return None;
        }
        let review = &mut self.review;
        let full = self.settings.animations == library::Animations::Clean;
        let now = cx.background_executor().now();
        review.drafts.retain(|d| {
            d.leaving
                .is_none_or(|t| full && now.duration_since(t).as_secs_f32() < 0.22)
        });
        if review.drafts.len() + review.pending.len() < 2 {
            review.combine = false;
        }
        for book in review.pending.drain(..) {
            review.next_id += 1;
            review
                .drafts
                .push(Draft::new(review.next_id, book, window, cx));
        }
        let r = &self.review;
        let title = if r.finished() {
            "Import finished".into()
        } else if let Some(b) = r.target.as_deref().and_then(|id| self.db.find(id)) {
            format!("Add pages to {}", b.title)
        } else {
            "Import".into()
        };
        let heading = row()
            .gap(px(10.))
            .mb(px(6.))
            .flex_none()
            .child(modal_title(title).mb_0().flex_1().min_w_0().truncate())
            .child(ghost(cx, "close-import", "x", 16., "Close", |s, _| {
                s.close_import()
            }));
        let scroll = &r.scroll;
        let gutter = scroll.max_offset().y > px(0.);
        let mut body = col()
            .id("import-body")
            .min_h_0()
            .gap(px(12.))
            .pt(px(4.))
            .px(px(2.))
            .pb(px(2.))
            .when(gutter, |v| v.pr(px(14.)))
            .track_scroll(scroll)
            .overflow_y_scroll();
        let actions;
        match r.stage {
            Stage::Closed => return None,
            Stage::Scanning => {
                if full {
                    window.request_animation_frame();
                }
                body = body.py(px(30.)).px_0().child(
                    row()
                        .gap(px(6.))
                        .child(illustrations::loader(self.sprite_time(), 44.))
                        .child("Reading what you chose…"),
                );
                actions = div().h_0();
            }
            Stage::Writing => {
                let fraction = (r.done as f32 / r.total.max(1) as f32).min(1.);
                body = body
                    .pt(px(10.))
                    .pb(px(4.))
                    .px_0()
                    .child(
                        div().rounded_full().h(px(6.)).bg(rgb(THIRD)).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(INK))
                                .w(relative(fraction)),
                        ),
                    )
                    .child(div().mt(px(8.)).text_color(rgb(MUTED)).child(format!(
                        "{} of {}",
                        r.done,
                        quantity(r.total, "page")
                    )));
                actions = modal_actions().flex_none().child(modal_button(
                    cx,
                    "import-cancel",
                    "Cancel",
                    Tone::Normal,
                    |s, _| s.flag.cancel(),
                ));
            }
            Stage::Editing => {
                body = body.children(r.warnings.iter().map(|msg| error(msg)));
                let n = r.drafts.iter().filter(|d| d.leaving.is_none()).count();
                if r.target.is_none() && r.drafts.len() > 1 {
                    body = body.child(
                        row()
                            .id("combine")
                            .debug_selector(|| "import-combine".into())
                            .flex_none()
                            .gap(px(10.))
                            .h(px(21.))
                            .mb(px(2.))
                            .cursor_pointer()
                            .text_color(rgb(MUTED))
                            .child(checkbox(r.combine).ml(px(2.)))
                            .child("Make one series of all of these, with the first one's details")
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.review.combine = !s.review.combine;
                                cx.notify();
                            })),
                    );
                }
                for (i, d) in r.drafts.iter().enumerate() {
                    body = body.child(self.draft_card(d, i == 0, window, cx));
                }
                if r.drafts.is_empty() {
                    body = body.child(
                        div()
                            .text_color(rgb(MUTED))
                            .line_height(px(21.))
                            .mb(px(10.))
                            .child("Nothing could be imported from what you chose."),
                    );
                }
                actions = self.review_actions(n, cx);
            }
            Stage::Finished => (body, actions) = self.import_result(body, cx),
        }
        let handle = scroll.clone();
        let view = cx.weak_entity();
        let center = col()
            .gap_0()
            .relative()
            .min_h_0()
            .on_children_prepainted(move |_, window, cx| {
                if (handle.max_offset().y > px(0.)) != gutter {
                    let view = view.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .child(body)
            .when(gutter, |v| {
                v.child(div().absolute().inset_0().child(styled_scrollbar(
                    Scrollbar::vertical(scroll).id("import-scroll"),
                )))
            });
        let panel = col()
            .gap_0()
            .max_h(window.viewport_size().height * 0.9)
            .child(heading)
            .child(center)
            .child(actions);
        let scrim = div()
            .id("import-overlay")
            .on_click(cx.listener(|s, _, _, cx| {
                if !s.busy {
                    s.close_import();
                    cx.notify();
                }
            }));
        Some(self.modal_surface(cx, 860., panel, None, scrim))
    }
}
