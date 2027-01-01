//! Downloaded and queued chapters stay accessible without a catalog response.
//! Share the virtual table with imports, keeping saved columns read-only.
use super::*;
use crate::queue::{QueuedChapter, SeriesQueueView};
use std::ops::Range;

pub(super) fn banner(bad: bool) -> Div {
    row()
        .items_start()
        .gap(px(10.))
        .rounded(px(13.))
        .border_1()
        .px(px(14.))
        .py(px(10.))
        .flex_none()
        .when_else(
            bad,
            |r| {
                r.bg(rgba(0xf078781a))
                    .border_color(rgba(0xf0787866))
                    .text_color(rgb(0xf07878))
                    .child(icon("circle-x", 0xf07878, 18.))
            },
            |r| {
                r.bg(rgba(0xe3b3411a))
                    .border_color(rgba(0xe3b34166))
                    .text_size(px(12.47))
                    .line_height(px(16.))
                    .child(icon("triangle-alert", INK, 16.))
            },
        )
}

pub(super) fn delete(key: String, kind: &'static str, idx: usize, cx: &Context<Point>) -> Button {
    button_base(cx, "delete-chapter", false, move |s, _| {
        s.series.delete = vec![key.clone()]
    })
    .debug_selector(move || format!("{kind}-delete-{idx}"))
    .w(px(38.))
    .h(px(34.))
    .px_0()
    .bg(rgba(0))
    .child(icon("trash", 0x817f7f, 14.))
    .tooltip(|window, cx| {
        gpui_component::tooltip::Tooltip::new("Delete the downloaded pages of this chapter")
            .build(window, cx)
    })
}

impl Point {
    /// Rebuild on a library, queue or listing change. Individual progress
    /// events update only the active page counters used by visible rows.
    pub fn refresh_downloads(&mut self) {
        let Some((_, id)) = &self.series.workspace else {
            return;
        };
        let book = self.db.find(id);
        let fallback = match &self.series.state {
            LoadState::Failed(_) | LoadState::Unlinked => true,
            LoadState::Ready { unreachable } => *unreachable > 0 && self.chapters.is_empty(),
            LoadState::Loading(_) => false,
        };
        self.series.offline = book
            .filter(|b| fallback && !b.chapters.is_empty())
            .map(|b| self.queue.series_downloads(id, &b.chapters));
        self.series.queue = if self.series.has_grid() && !book.is_some_and(|b| b.is_imported()) {
            self.queue.view_of(id)
        } else {
            Default::default()
        };
        let view = &self.series.queue;
        self.series.failed = if view.retry_ids.is_empty() {
            0
        } else {
            self.chapters
                .iter()
                .filter_map(|c| c.key.as_ref())
                .filter(|key| {
                    !self.series.saved.contains_key(*key)
                        && view.states.get(*key) == Some(&QueuedChapter::Failed)
                })
                .count()
        };
    }

    pub(super) fn current_download(
        &self,
        view: &SeriesQueueView,
        key: &str,
    ) -> Option<QueuedChapter> {
        let state = view.states.get(key)?;
        if *state == QueuedChapter::Failed {
            return Some(QueuedChapter::Failed);
        }
        if let Some(batch) = self.queue.running().filter(|b| b.series_id == self.book)
            && let Some((_, p)) = batch
                .progress
                .active
                .iter()
                .find(|(i, _)| batch.plan.get(**i).is_some_and(|k| k == key))
        {
            return Some(QueuedChapter::Downloading {
                pages_done: p.pages_done,
                pages_total: p.pages_total,
            });
        }
        Some(QueuedChapter::Waiting)
    }

    pub(super) fn queue_controls(
        &self,
        mut row: Div,
        view: &SeriesQueueView,
        failed: usize,
        cx: &Context<Self>,
    ) -> Div {
        if view.working || failed > 0 {
            row = row.child(
                button_base(cx, "series-downloads", false, |s, _| s.go(Tasks))
                    .debug_selector(|| "series-downloads".into())
                    .h(px(38.))
                    .gap_2()
                    .child(icon("download", INK, 16.))
                    .child("All downloads"),
            );
        }
        if failed > 0 {
            let ids = view.retry_ids.clone();
            row = row.child(
                button_base(cx, "series-retry", false, move |s, _| {
                    for &id in &ids {
                        s.queue.retry(id, service::now());
                    }
                    s.save_queue();
                    s.start_next();
                })
                .debug_selector(|| "series-retry".into())
                .h(px(38.))
                .gap_2()
                .child(icon("rotate-cw", INK, 16.))
                .child(format!("Try {} again", quantity(failed, "chapter"))),
            );
        }
        row
    }

    pub(super) fn series_progress(&self) -> Option<Div> {
        let batch = self.queue.running().filter(|b| b.series_id == self.book)?;
        let mut line = batch.progress.label();
        if let Some(v) = batch.progress.pages_per_second() {
            line.push_str(&format!(" · about {v:.1} pages a second"));
        }
        if let Some(note) = &batch.progress.note {
            line.push_str(&format!(" · {note}"));
        }
        Some(
            col()
                .gap(px(6.))
                .child(tasks::meter(batch.progress.fraction()))
                .child(
                    div()
                        .text_color(rgb(0x817f7f))
                        .text_size(px(12.47))
                        .child(line),
                ),
        )
    }

    pub(super) fn download_rows(
        &self,
        range: Range<usize>,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let Some(items) = self.series.offline.as_ref() else {
            return vec![];
        };
        range
            .filter_map(|idx| {
                let data = items.rows.get(idx)?;
                let chip = if data.pages.is_some() {
                    overview::chip("downloaded".into(), false).text_color(rgb(0x7fd18b))
                } else {
                    match self.current_download(&items.queue, &data.key) {
                        Some(QueuedChapter::Downloading {
                            pages_done,
                            pages_total,
                        }) => {
                            let text = if pages_total > 0 {
                                format!("{pages_done} / {pages_total} pages")
                            } else {
                                "starting…".into()
                            };
                            overview::chip(text, true)
                        }
                        Some(QueuedChapter::Failed) => {
                            overview::chip("couldn't download".into(), false)
                                .text_color(rgb(0xf07878))
                        }
                        _ => overview::chip("waiting".into(), false),
                    }
                };
                let mark = self.series.cursor == Some(idx);
                Some(
                    imported::line()
                        .id(("downloaded-row", idx))
                        .debug_selector(move || format!("downloaded-row-{idx}"))
                        .relative()
                        .when(mark, |r| r.child(grid::keyboard_outline()))
                        .h(px(42.))
                        .border_b_1()
                        .border_color(rgb(if mark { INK } else { THIRD }))
                        .hover(|r| r.bg(rgb(BG)))
                        .child(
                            div().w(px(64.)).flex_none().truncate().child(
                                data.number.map(format_number).unwrap_or_else(|| "–".into()),
                            ),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(data.name.clone()))
                        .child(row().w(px(106.)).flex_none().child(chip))
                        .child(
                            div()
                                .w(px(88.))
                                .flex_none()
                                .child(data.pages.map(|p| p.to_string()).unwrap_or_default()),
                        )
                        .child(
                            div()
                                .w(px(88.))
                                .flex_none()
                                .child(data.bytes.map(human_bytes).unwrap_or_default()),
                        )
                        .when_else(
                            data.pages.is_some(),
                            |r| r.child(delete(data.key.clone(), "downloaded", idx, cx)),
                            |r| r.child(div().w(px(38.)).flex_none()),
                        ),
                )
            })
            .collect()
    }

    fn unlinked_series(&self, cx: &Context<Self>) -> Div {
        col()
            .gap_0()
            .items_center()
            .pt(px(44.))
            .text_center()
            .child(
                illustrations::resting(self.sprite_time())
                    .w(px(190.))
                    .h(px(196.))
                    .mb_2(),
            )
            .child(
                div()
                    .font_family(PIXEL)
                    .text_size(px(15.95))
                    .font_weight(FontWeight::BOLD)
                    .mb_1()
                    .child("This series is in your Library"),
            )
            .child(
                div()
                    .max_w(px(380.))
                    .mb(px(36.))
                    .text_color(rgb(0x817f7f))
                    .child("Its chapters come from your sources. Search for it to download more."),
            )
            .child(
                button_base(cx, "find-more-chapters", true, |_, _| {})
                    .with_window(cx.listener(|s, _, window, cx| {
                        let title = s.title.clone();
                        s.query
                            .update(cx, |q, cx| q.set_value(title.clone(), window, cx));
                        s.run_search(title, cx);
                        cx.notify()
                    }))
                    .debug_selector(|| "find-more-chapters".into())
                    .h(px(38.))
                    .gap_2()
                    .child(icon("search", DARK, 16.))
                    .child("Search for more chapters"),
            )
    }

    pub(super) fn offline_view(&self, view: Div, h: f32, cx: &Context<Self>) -> Div {
        let view = match &self.series.state {
            LoadState::Failed(msg) => view.child(
                banner(true)
                    .debug_selector(|| "chapters-failed".into())
                    .child(msg.clone()),
            ),
            LoadState::Unlinked => view.child(self.unlinked_series(cx)),
            _ => view,
        };
        let (Some(items), Some(book)) = (&self.series.offline, self.db.find(&self.book)) else {
            return view;
        };
        let controls = row()
            .w_full()
            .gap(px(5.))
            .flex_wrap()
            .flex_none()
            .mt(px(-2.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(format!("{} downloaded", book.chapters.len())),
            )
            .child(
                div()
                    .text_color(rgb(0x817f7f))
                    .child(format!("· {} on this computer", human_bytes(book.bytes()))),
            )
            .when(items.on_the_way > 0, |r| {
                r.child(overview::chip(
                    format!("{} on the way", items.on_the_way),
                    true,
                ))
            })
            .child(div().flex_1())
            .child(
                button_base(cx, "export-chapters", true, |s, _| {
                    s.export_only(s.book.clone())
                })
                .debug_selector(|| "export-chapters".into())
                .gap_2()
                .h(px(38.))
                .px(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.775))
                .child(icon("file-down", DARK, 16.))
                .child("Export…"),
            );
        let controls = self.queue_controls(controls, &items.queue, items.failed_count, cx);
        let view = view.child(controls)
            .children(self.series_progress())
            .when(items.failed_count>0,|v|v.child(
                banner(false).child(col().gap_0().child(format!("{} could not be downloaded from any source.",quantity(items.failed_count,"chapter")))
                    .children(items.notes.iter().map(|note|div().text_color(rgb(0x817f7f)).child(note.clone()))))
            ))
            .child(self.download_table(items.rows.len(),h,false,cx).mt(px(4.)))
            .child(div().mt(px(-2.)).text_color(rgb(0x817f7f)).text_size(px(12.47)).line_height(px(18.)).child(match self.settings.page_quality {
                library::PageQuality::Ultra=>"Pages are saved as small as possible (ultra). Change it in Settings → Downloads.",
                library::PageQuality::Save=>"Tall pages are shrunk as they download to save space. Change it in Settings → Downloads.",
                library::PageQuality::Full=>"Pages are saved exactly as downloaded, for the best quality. Change it in Settings → Downloads.",
            }));
        self.measure_table(view, 2, cx)
    }
}
