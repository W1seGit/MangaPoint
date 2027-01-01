use super::*;

impl Point {
    fn info_sheet(&self, book: &service::Book, cx: &Context<Self>) -> Div {
        let close = row()
            .id("shelf-done")
            .role(Role::Button)
            .aria_label("Close")
            .tooltip(tip("Close"))
            .tab_index(0)
            .focus_visible(button::focus_outline)
            .debug_selector(|| "shelf-done".into())
            .cursor_pointer()
            .justify_center()
            .rounded_full()
            .w(px(48.))
            .h(px(34.))
            .hover(|e| e.bg(rgb(THIRD)))
            .child(icon("x", 0x817f7f, 16.))
            .on_click(cx.listener(|s, _, _, cx| {
                s.shelf.dialog = None;
                cx.notify()
            }));
        let header = row()
            .gap(px(10.))
            .mb(px(6.))
            .child(
                label(book.title.clone())
                    .text_size(px(20.3))
                    .line_height(px(25.))
                    .flex_1()
                    .min_w_0(),
            )
            .child(close);
        let fact = |name: &'static str, value: String| {
            row()
                .justify_between()
                .gap(px(18.))
                .px(px(12.))
                .py(px(8.))
                .line_height(px(17.))
                .child(div().text_color(rgb(0x817f7f)).child(name))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_right()
                        .child(value),
                )
        };
        let count = book.chapters.len();
        let downloaded = if count == 0 {
            "Nothing yet".into()
        } else {
            format!(
                "{} · {}",
                quantity(count, "chapter"),
                wording::human_bytes(book.bytes())
            )
        };
        let facts = col()
            .gap(px(8.))
            .mb(px(16.))
            .when_some(book.chapter_total, |e, total| {
                e.child(fact("Chapters in the series", total.to_string()))
            })
            .child(fact("Downloaded", downloaded))
            .child(fact(
                "Exported",
                format!("{} of {count}", self.shelf.exported(&book.id).min(count)),
            ));
        let mut content = col()
            .gap_0()
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.shelf.dialog = None;
                cx.stop_propagation();
                cx.notify();
            }))
            .child(header)
            .child(facts)
            .child(
                label("Exported files")
                    .text_size(px(15.225))
                    .line_height(px(19.))
                    .mb(px(8.)),
            );
        let small = || {
            div()
                .text_size(px(12.47))
                .text_color(rgb(0x817f7f))
                .line_height(px(15.))
        };
        let mut files = col()
            .id("info-files")
            .max_h(px(240.))
            .overflow_y_scroll()
            .gap(px(8.));
        let mut i = 0usize;
        for record in self
            .exports
            .records
            .iter()
            .rev()
            .filter(|r| r.series_id == book.id)
        {
            for f in &record.files {
                let path = std::path::Path::new(&f.path);
                let name = path
                    .file_name()
                    .map_or_else(|| f.path.clone(), |n| n.to_string_lossy().into_owned());
                let place = path
                    .parent()
                    .map_or_else(|| record.target.clone(), |p| p.display().to_string());
                let note = format!(
                    "{} · {} · {}",
                    record.format.to_uppercase(),
                    quantity(record.chapters, "chapter"),
                    wording::human_bytes(f.bytes)
                );
                files = files.child(
                    col()
                        .flex_none()
                        .gap_0()
                        .px(px(12.))
                        .py(px(8.))
                        .debug_selector(move || format!("info-export-file-{i}"))
                        .child(
                            div()
                                .id(("info-file", i))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(px(17.))
                                .truncate()
                                .child(name.clone())
                                .tooltip(move |w, cx| {
                                    gpui_component::tooltip::Tooltip::new(name.clone()).build(w, cx)
                                }),
                        )
                        .child(small().child(note))
                        .child(
                            small()
                                .id(("info-place", i))
                                .truncate()
                                .child(place.clone())
                                .tooltip(move |w, cx| {
                                    gpui_component::tooltip::Tooltip::new(place.clone())
                                        .build(w, cx)
                                }),
                        ),
                );
                i += 1;
            }
        }
        content = if i == 0 {
            content.child(small().line_height(px(18.)).child("Nothing exported yet."))
        } else {
            content.child(files)
        };
        self.modal(cx, 460., content)
    }

    pub fn shelf_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let (ids, downloads, bulk) = match self.shelf.dialog.as_ref()? {
            Dialog::Info(id) => return Some(self.info_sheet(self.db.find(id)?, cx)),
            Dialog::Delete(ids, downloads) => (ids, *downloads, false),
            Dialog::Bulk(ids, downloads) => (ids, *downloads, true),
        };
        let books = ids.iter().filter_map(|id| self.db.find(id));
        let count: usize = books.clone().map(|b| b.chapters.len()).sum();
        let size = wording::human_bytes(books.map(|b| b.bytes()).sum());
        let title = if bulk {
            format!("{} series", ids.len())
        } else {
            self.db.find(ids.first()?)?.title.clone()
        };
        let heading = if downloads {
            format!("Delete the downloads of {title}?")
        } else {
            format!("Remove {title} from your library?")
        };
        let detail = if downloads {
            let (stay, object) = if bulk {
                ("stay", "them")
            } else {
                ("stays", "it")
            };
            format!(
                "The downloaded chapters ({size}) will be deleted from this computer. The series {stay} in your library, so you can download {object} again later. Files you already exported are kept."
            )
        } else if bulk {
            if count == 0 {
                "They will be taken off your list. Nothing is stored on this computer for them."
                    .into()
            } else {
                format!(
                    "Their downloaded chapters ({size}) will be deleted from this computer too. Files you already exported are kept. To keep them in the library, delete only the downloads instead."
                )
            }
        } else if self.page == Library {
            if count == 0 {
                "It will be taken off your list. Nothing is stored on this computer for it.".into()
            } else {
                format!(
                    "Its downloaded chapters ({size}) will be deleted from this computer too. Files you already exported are kept."
                )
            }
        } else if count == 0 {
            format!(
                "{title} will be taken off your list. Nothing is stored on this computer for it."
            )
        } else {
            format!(
                "{title} and its {count} downloaded chapters ({size}) will be deleted from this computer. Files you already exported are kept. To keep it in the library, delete just the chapters from the list."
            )
        };
        let action = if downloads {
            "Delete downloads"
        } else {
            "Remove"
        };
        Some(
            self.confirmation(
                cx,
                heading,
                detail,
                modal_actions()
                    .child(modal_button(
                        cx,
                        "keep-selection",
                        "Keep",
                        Tone::Normal,
                        |s, _| s.shelf.dialog = None,
                    ))
                    .child(modal_button(
                        cx,
                        "confirm-library-delete",
                        action,
                        Tone::Danger,
                        |s, _| {
                            if (!s.busy || s.downloading)
                                && let Some(
                                    Dialog::Delete(ids, downloads) | Dialog::Bulk(ids, downloads),
                                ) = s.shelf.dialog.take()
                            {
                                s.shelf.selected.clear();
                                s.shelf.chosen = None;
                                s.send(Command::Delete(ids, downloads), "Deleting…")
                            }
                        },
                    )),
            ),
        )
    }
}
