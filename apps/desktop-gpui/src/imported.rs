//! Editing locally imported chapters. The reading order belongs to LibraryDb.
//! Row positions can change on commit, so input state follows the stored key.
use super::*;
use service::ChapterEdit;
use std::ops::Range;

type Field = Entity<InputState>;

#[derive(Default)]
pub(super) struct LocalBook {
    pub(super) editor: Option<edit_details::Editor>,
    fields: HashMap<String, [Field; 2]>,
}

fn editor(
    id: String,
    key: String,
    number: bool,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Point>,
) -> Field {
    let field = imports::field(
        value,
        if number { "No." } else { "Chapter name" },
        window,
        cx,
    );
    cx.subscribe_in(
        &field,
        window,
        move |s, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let text = input.read(cx).value();
                let (edit, display) = if number {
                    let parsed = imports::parse_number(&text);
                    (
                        ChapterEdit::Number(parsed),
                        parsed.map(pipeline::import::plain).unwrap_or_default(),
                    )
                } else {
                    let name = text.trim().to_owned();
                    (ChapterEdit::Name(name.clone()), name)
                };
                if text.as_ref() != display {
                    input.update(cx, |field, cx| field.set_value(display, window, cx));
                }
                match edit.apply(&mut s.db, &id, &key) {
                    Ok(false) => return,
                    Ok(true) => {
                        if s.book == id {
                            s.refresh_saved_chapters();
                        }
                        if s.tx
                            .try_send((
                                Command::EditChapter(id.clone(), key.clone(), edit),
                                CancelFlag::new(),
                            ))
                            .is_err()
                        {
                            s.problem("Service unavailable");
                        }
                    }
                    Err(e) => s.problem(e.to_string()),
                }
                cx.notify()
            }
        },
    )
    .detach();
    field
}

fn input(field: &Field, number: bool, idx: usize, window: &Window, cx: &App) -> Div {
    let focused = field.read(cx).focus_handle(cx).is_focused(window);
    div()
        .debug_selector(move || {
            format!("imported-{}-{idx}", if number { "number" } else { "name" })
        })
        .h(px(35.))
        .rounded(px(13.))
        .bg(rgb(SUB))
        .when_else(
            number,
            |v| v.w(px(64.)).flex_none(),
            |v| v.flex_1().min_w_0(),
        )
        .when(focused, |v| v.border_1().border_color(rgb(INK)))
        .child(
            Input::new(field)
                .appearance(false)
                .focus_bordered(false)
                .text_size(px(14.5))
                .text_color(rgb(INK))
                .when_else(number, |v| v.text_center(), |v| v.px(px(14.))),
        )
}

fn line() -> Div {
    row().w_full().px(px(12.)).gap(px(24.))
}
fn heading() -> Div {
    line()
        .flex_none()
        .h(px(30.))
        .rounded_t(px(12.))
        .bg(rgb(SUB))
        .text_color(rgb(0x817f7f))
        .text_size(px(11.89))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().w(px(64.)).flex_none().child("No."))
        .child(div().flex_1().min_w_0().child("Title"))
        .child(div().w(px(106.)).flex_none().child("Status"))
        .child(div().w(px(88.)).flex_none().child("Pages"))
        .child(div().w(px(88.)).flex_none().child("Size"))
        .child(div().w(px(38.)).flex_none())
}

impl Point {
    fn local_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let Some(b) = self.db.find(&self.book) else {
            return vec![];
        };
        let fields = &mut self.series.local.fields;
        // GPUI also measures the first row. Don't grow this cache with the
        // number of chapters scrolled through. Preserve a focused edit.
        if fields.len() > range.len().saturating_mul(4) + 24 {
            fields.retain(|key, inputs| {
                self.series
                    .saved
                    .get(key)
                    .is_some_and(|idx| range.contains(idx))
                    || inputs
                        .iter()
                        .any(|f| f.read(cx).focus_handle(cx).is_focused(window))
            });
        }
        range
            .filter_map(|idx| {
                let c = b.chapters.get(idx)?;
                let [number, name] = fields.entry(c.key.clone()).or_insert_with(|| {
                    [
                        editor(
                            b.id.clone(),
                            c.key.clone(),
                            true,
                            &c.number.map(pipeline::import::plain).unwrap_or_default(),
                            window,
                            cx,
                        ),
                        editor(b.id.clone(), c.key.clone(), false, &c.name, window, cx),
                    ]
                });
                let key = c.key.clone();
                Some(
                    line()
                        .id(("imported-row", idx))
                        .relative()
                        .when(self.series.cursor == Some(idx), |r| {
                            r.child(grid::keyboard_outline())
                        })
                        .h(px(42.))
                        .border_b_1()
                        .border_color(rgb(if self.series.cursor == Some(idx) {
                            INK
                        } else {
                            THIRD
                        }))
                        .hover(|r| r.bg(rgb(BG)))
                        .child(input(number, true, idx, window, cx))
                        .child(input(name, false, idx, window, cx))
                        .child(
                            row()
                                .w(px(106.))
                                .flex_none()
                                .child(overview::chip("imported".into(), true)),
                        )
                        .child(div().w(px(88.)).flex_none().child(c.pages.to_string()))
                        .child(div().w(px(88.)).flex_none().child(human_bytes(c.bytes)))
                        .child(
                            button_base(cx, "delete-chapter", false, move |s, _| {
                                s.series.delete = vec![key.clone()]
                            })
                            .debug_selector(move || format!("imported-delete-{idx}"))
                            .w(px(38.))
                            .h(px(34.))
                            .px_0()
                            .bg(rgba(0))
                            .child(icon("trash", 0x817f7f, 14.))
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(
                                    "Delete the downloaded pages of this chapter",
                                )
                                .build(window, cx)
                            }),
                        ),
                )
            })
            .collect()
    }

    pub(super) fn local_view(
        &self,
        book: &service::Book,
        w: f32,
        h: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let count = book.chapters.len();
        let add = row()
            .w_full()
            .flex_none()
            .mt(px(8.))
            .child(
                div()
                    .flex_1()
                    .text_color(rgb(0x817f7f))
                    .child("Edit a number or a name right in the list."),
            )
            .child(
                button_base(cx, "import-pages", false, |s, cx| {
                    s.file_dialog(false, false, cx)
                })
                .debug_selector(|| "import-pages".into())
                .gap_2()
                .h(px(38.))
                .px(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(13.775))
                .child(icon("file-up", INK, 16.))
                .child("Import pages"),
            );
        let view = col()
            .w_full()
            .flex_none()
            .gap_0()
            .child(self.series_header(w, h, window, cx))
            .child(add);
        if count == 0 {
            return view.child(
                col()
                    .debug_selector(|| "imported-empty".into())
                    .items_center()
                    .pt(px(70.))
                    .pb(px(36.))
                    .gap_1()
                    .child(illustrations::resting(self.sprite_time()))
                    .child(
                        div()
                            .font_family(PIXEL)
                            .text_size(px(16.))
                            .child("No chapters left"),
                    )
                    .child(
                        div()
                            .text_color(rgb(0x817f7f))
                            .child("Use Import pages to add chapters to this series."),
                    ),
            );
        }
        let controls = row()
            .w_full()
            .mt(px(12.))
            .gap_0()
            .flex_none()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(quantity(count, "chapter")),
            )
            .child(
                div()
                    .flex_1()
                    .text_color(rgb(0x817f7f))
                    .child(format!(" · {}", human_bytes(book.bytes()))),
            )
            .child(
                button_base(cx, "export-chapters", true, |s, _| s.export_chapters())
                    .debug_selector(|| "export-chapters".into())
                    .gap_2()
                    .h(px(38.))
                    .px(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.775))
                    .child(icon("file-down", DARK, 16.))
                    .child("Export…"),
            );
        let natural = 30. + 42. * count as f32;
        let height = natural
            .min((h - self.series.table_top - 145.).floor())
            .max(220.);
        let list = uniform_list(
            "imported-chapters",
            count,
            cx.processor(|s, range, window, cx| s.local_rows(range, window, cx)),
        )
        .track_scroll(&self.series.scroll)
        .w_full()
        .flex_1();
        let table = col()
            .relative()
            .debug_selector(|| "imported-chapters".into())
            .gap_0()
            .flex_none()
            .mt(px(14.))
            .h(px(height + 2.))
            .rounded(px(13.))
            .bg(rgb(DARK))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(THIRD))
            .when(natural > height, |t| t.pr(px(12.)))
            .child(heading())
            .child(list)
            .when(natural > height, |t| {
                t.child(
                    div().absolute().inset_0().child(styled_scrollbar(
                        gpui_component::scroll::Scrollbar::vertical(&self.series.scroll)
                            .id("imported-scroll")
                            .scroll_size(size(px(0.), px(natural))),
                    )),
                )
            });
        self.measure_table(view.child(controls).child(table), 1, cx)
    }
}
