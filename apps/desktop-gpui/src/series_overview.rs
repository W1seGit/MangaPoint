//! Catalog results and library entries have different actions and bylines.
use super::*;

pub(super) fn chip(text: String, accent: bool) -> Div {
    div()
        .bg(rgb(if accent { INK } else { THIRD }))
        .text_color(rgb(if accent { DARK } else { INK }))
        .when(accent, |e| e.font_weight(FontWeight::SEMIBOLD))
        .rounded_full()
        .px_2()
        .py(px(1.))
        .text_size(px(11.31))
        .line_height(px(14.))
        .child(text)
}

fn byline(meta: &library::SeriesInfo, saved: bool) -> String {
    let mut parts = Vec::with_capacity(2);
    if !meta.author.is_empty() {
        parts.push(format!("By {}", meta.author));
    }
    if saved {
        if !meta.artist.is_empty() && meta.author != meta.artist {
            parts.push(format!("Art by {}", meta.artist));
        }
    } else if !meta.status.is_empty() {
        parts.push(meta.status.clone());
    }
    parts.join(" · ")
}

fn exceeds_six_lines(description: &str, width: f32, window: &Window) -> bool {
    if description.lines().take(7).count() > 6 {
        return true;
    }
    let text = SharedString::from(description.to_owned());
    let style = TextRun {
        len: text.len(),
        font: font("Inter"),
        ..Default::default()
    };
    window
        .text_system()
        .shape_text(text, px(14.5), &[style], Some(px(width)), Some(7))
        .is_ok_and(|lines| {
            lines
                .iter()
                .map(|l| 1 + l.wrap_boundaries().len())
                .sum::<usize>()
                > 6
        })
}

impl Point {
    pub(super) fn series_header(&self, w: f32, h: f32, window: &Window, cx: &Context<Self>) -> Div {
        let header = col().gap(px(14.)).flex_none().child(
            row().child(
                button_base(cx, "series-back", false, |s, _| s.go(s.series.origin))
                    .debug_selector(|| "series-back".into())
                    .bg(rgba(0))
                    .gap_2()
                    .text_color(rgb(0x817f7f))
                    .text_size(px(13.05))
                    .font_weight(FontWeight::MEDIUM)
                    .child(button_icon("arrow-left", 16.))
                    .child(if self.series.origin == Search {
                        "Results"
                    } else {
                        "Library"
                    }),
            ),
        );
        if let Some(form) = self.detail_editor(cx) {
            return header.child(form);
        }
        let book = self.db.find(&self.book);
        let saved = book.is_some();
        let imported = book.is_some_and(|b| b.is_imported());
        let metadata = book
            .and_then(|b| b.info.as_ref())
            .or(self.series.info.as_ref());
        let cover = if let Some(image) = &self.series.cover {
            Some(ImageSource::from(image.clone()))
        } else if let Some(book) =
            book.filter(|b| b.info.as_ref().is_some_and(|info| info.has_cover))
        {
            Some(ImageSource::from(
                service::files(&service::paths(), &self.settings).cover_path(&book.id),
            ))
        } else {
            self.chapter_sources.iter().find_map(|s| {
                self.covers
                    .get(s.thumbnail.as_ref()?)?
                    .as_ref()
                    .cloned()
                    .map(ImageSource::from)
            })
        };
        let narrow = w <= 760.;
        let cover_width = if narrow { 140. } else { 150. };
        let art = div()
            .debug_selector(|| "series-cover".into())
            .w(px(cover_width))
            .h(px(cover_width * 1.5))
            .rounded(px(25.))
            .overflow_hidden()
            .bg(rgb(SUB))
            .flex_none()
            .child(
                cover
                    .map(illustrations::cover)
                    .unwrap_or_else(illustrations::placeholder)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded(px(25.)),
            );
        let bookmark = button_base(cx, "series-bookmark", !saved, |s, _| {
            if s.db.find(&s.book).is_some() {
                s.shelf.remove_series(&s.book);
            } else {
                let total = (!s.chapters.is_empty()).then_some(s.chapters.len());
                s.keep_result(s.title.clone(), s.chapter_sources.clone(), total);
            }
        })
        .debug_selector(move || {
            if saved {
                "remove-series".into()
            } else {
                "add-series".into()
            }
        })
        .h(px(38.))
        .px(px(18.))
        .gap_2()
        .text_size(px(13.775))
        .font_weight(if saved {
            FontWeight::MEDIUM
        } else {
            FontWeight::SEMIBOLD
        })
        .child(button_icon(
            if saved {
                "bookmark-check"
            } else {
                "bookmark-plus"
            },
            16.,
        ))
        .tooltip(tip(if saved {
            "Remove it from your library"
        } else {
            "Keep it in your library without downloading anything"
        }))
        .aria_label(if saved {
            "In your library"
        } else {
            "Add to library"
        })
        .child(if saved {
            "In your library"
        } else {
            "Add to library"
        });
        let title = book.map_or_else(|| self.title.clone(), |b| b.title.clone());
        let heading = row()
            .items_start()
            .gap(px(16.))
            .flex_wrap()
            .child(
                label(title)
                    .flex_1()
                    .min_w(px(200.))
                    .text_size(px(26.1))
                    .line_height(px(30.)),
            )
            .child(bookmark)
            .when(imported, |r| {
                r.child(
                    button_base(cx, "edit-details", false, |_, _| {})
                        .with_window(cx.listener(|s, _, window, cx| s.edit_details(window, cx)))
                        .debug_selector(|| "edit-details".into())
                        .aria_label("Edit details")
                        .tooltip(tip("Change its name, description, author and cover"))
                        .h(px(38.))
                        .px(px(18.))
                        .gap_2()
                        .text_size(px(13.775))
                        .font_weight(FontWeight::MEDIUM)
                        .child(button_icon("pencil", 16.))
                        .child("Edit details"),
                )
            });
        let time = self.time();
        let mut order = 0;
        let mut line = |item: Div| {
            let p = ease(
                (time - 0.135 - order as f32 * 0.055) / 0.4,
                [0.2, 0.8, 0.2, 1.],
            );
            order += 1;
            item.relative().top(px(12. * (1. - p))).opacity(p)
        };
        let mut info = col()
            .gap_0()
            .min_w_0()
            .w_full()
            .when(!narrow, |r| r.flex_1())
            .child(line(heading));
        let mut tags = row().flex_wrap().gap(px(10.)).mt_2();
        if saved {
            if imported {
                tags = tags.child(chip("Imported".into(), true));
            }
            if let Some(m) = metadata.filter(|m| !m.status.is_empty()) {
                tags = tags
                    .child(chip(m.status.clone(), true).debug_selector(|| "series-status".into()));
            }
        } else {
            tags = tags.children(
                self.chapter_sources
                    .iter()
                    .take(4)
                    .enumerate()
                    .map(|(i, s)| {
                        if i == 0 {
                            chip(format!("{} · best", s.source_name), true)
                                .debug_selector(|| "best-source".into())
                        } else {
                            chip(s.source_name.clone(), false)
                        }
                    }),
            );
        }
        info = info.child(line(tags));
        let muted = || div().text_color(rgb(0x817f7f)).line_height(px(21.));
        if let Some(meta) = metadata {
            let by = byline(meta, saved);
            if !by.is_empty() {
                info = info.child(line(muted().mt(px(10.)).child(by)))
            }
            if !meta.genres.is_empty() {
                info = info.child(line(
                    row()
                        .flex_wrap()
                        .gap(px(10.))
                        .mt(px(10.))
                        .children(meta.genres.iter().cloned().map(|g| chip(g, false))),
                ));
            }
            if !meta.description.is_empty() {
                let text_width = (w - 72.).min(1560.) - if narrow { 0. } else { 178. };
                let expanded = self.series.expanded;
                let more =
                    saved && (expanded || exceeds_six_lines(&meta.description, text_width, window));
                info = info.child(line(
                    div()
                        .mt(px(if saved { 16. } else { 12. }))
                        .mb(px(6.))
                        .debug_selector(|| "series-description".into())
                        .text_color(rgb(INK))
                        .line_height(px(23.2))
                        .when(!expanded, |el| {
                            el.line_clamp(6).max_h(px(139.2)).overflow_hidden()
                        })
                        .child(meta.description.clone()),
                ));
                if more {
                    info = info.child(
                        row().child(
                            div()
                                .id("read-more")
                                .debug_selector(|| "read-more".into())
                                .cursor_pointer()
                                .text_size(px(13.34))
                                .text_color(rgb(0x6ea8fe))
                                .hover(|b| b.underline().text_color(rgb(0x9cc3ff)))
                                .child(if expanded { "Show less" } else { "Read more" })
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.series.expanded ^= true;
                                    cx.notify()
                                })),
                        ),
                    );
                }
            } else if imported {
                info =
                    info.child(line(muted().mt_3().text_size(px(12.47)).child(
                        "There is no description yet. Use Edit details to write one.",
                    )));
            }
        }
        if saved && metadata.is_none() {
            if imported {
                info =
                    info.child(line(muted().mt_3().text_size(px(12.47)).child(
                        "There is no description yet. Use Edit details to write one.",
                    )));
            } else if self.shelf.loading.contains(&self.book) {
                info = info.child(line(muted().mt_3().child("Loading the details…")));
            } else if !self.series.loading() {
                info=info.child(line(muted().mt_3().text_size(px(12.47))
                    .child("The details of this series haven't been loaded yet. They need the catalog to be running.")))
                    .child(row().child(button_base(cx,"load-details",false,|s,_|{
                        let _=s.tx.try_send((Command::RefreshLibrary(Some(s.book.clone())),CancelFlag::new()));
                    }).debug_selector(||"load-details".into()).gap_2().child(icon("refresh-cw",INK,14.)).child("Load details")));
            }
        }
        if let Some(book) = book {
            if book.chapters.is_empty() {
                info = info.child(line(
                    muted()
                        .debug_selector(|| "not-downloaded".into())
                        .mt(px(14.))
                        .child("Not downloaded yet. Tick chapters below to download them."),
                ));
            } else if !imported
                && self.page == Book
                && let Some(read) =
                    reading_progress::read_button(book, self.db.reading_of(&book.id))
            {
                info = info.child(line(row().mt_2().child(button(
                    cx,
                    read.label,
                    true,
                    move |s, _| {
                        s.send(
                            Command::Read(s.book.clone(), read.chapter.clone()),
                            "Opening…",
                        )
                    },
                ))));
            }
        }
        let rise = ease((time - 0.06) / 0.4, [0.2, 0.8, 0.2, 1.]);
        let overview = if narrow { col() } else { row() };
        header.child(
            overview
                .id("series-overview")
                .overflow_y_scroll()
                .max_h(px((h - 390.).max(150.)))
                .items_start()
                .gap(px(28.))
                .child(art.relative().top(px((1. - rise) * 16.)).opacity(rise))
                .child(info),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::byline;
    #[test]
    fn the_source_and_saved_bylines_use_different_fields() {
        let mut m = library::SeriesInfo {
            author: "A".into(),
            artist: "B".into(),
            status: "Ongoing".into(),
            ..Default::default()
        };
        assert_eq!(byline(&m, false), "By A · Ongoing");
        assert_eq!(byline(&m, true), "By A · Art by B");
        m.artist = "A".into();
        assert_eq!(byline(&m, true), "By A");
        m.author.clear();
        assert_eq!(byline(&m, true), "Art by A");
        assert_eq!(byline(&m, false), "Ongoing");
    }
}
