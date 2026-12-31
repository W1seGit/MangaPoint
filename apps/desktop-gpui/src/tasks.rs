use super::*;
use crate::queue::BatchStatus;
use illustrations::icon;
use scene::*;
use wording::{ago, human_bytes};

#[derive(Default)]
pub struct TasksView {
    expanded: Option<String>,
    confirm: Option<Confirm>,
    failures: Option<u64>,
}
enum Confirm {
    Cancel,
    Delete(String, String),
}
fn heading(name: &'static str) -> Div {
    div()
        .font_family(PIXEL)
        .text_color(white())
        .text_size(px(19.))
        .child(name)
}
fn meter(fraction: f32) -> Div {
    div()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(rgb(THIRD))
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(rgb(INK))
                .w(relative(fraction.clamp(0., 1.))),
        )
}
fn cover(path: PathBuf, w: f32) -> impl IntoElement {
    illustrations::cover(path)
        .w(px(w))
        .h(px(w * 1.5))
        .rounded(px(10.))
        .flex_none()
}
impl Point {
    fn pause_download(&mut self) {
        if self.flag.is_paused() {
            self.flag.resume()
        } else {
            self.flag.pause()
        }
    }
    fn pause_button(&self, id: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        let paused = self.flag.is_paused();
        button_base(cx, id, false, |s, _| s.pause_download())
            .gap_2()
            .debug_selector(move || id.into())
            .child(icon(if paused { "play" } else { "pause" }, INK, 15.))
            .child(if paused { "Resume" } else { "Pause" })
    }
    pub fn tasks_empty(&self) -> bool {
        self.queue.batches.is_empty()
            && self.history.is_empty()
            && self.exports.records.is_empty()
            && !self.downloading
            && !self.cancellable
            && self.progress.export.is_none()
    }
    fn empty_tasks(&self, cx: &Context<Self>) -> Div {
        let words=col().gap_0().max_w(px(380.)).min_w_0()
            .child(div().font_family(PIXEL).text_size(px(16.)).line_height(px(19.)).mb(px(4.)).child("Nothing to do"))
            .child(div().text_color(rgb(0x817f7f)).line_height(px(21.)).child("Pick chapters in any series and add them to the downloads, or export what you have. They go on in the background while you carry on."))
            .child(row().mt(px(14.)).child(find_series(cx)));
        row()
            .gap(px(36.))
            .mt(px(6.))
            .justify_center()
            .child(illustrations::tea(self.sprite_time()))
            .child(words)
    }
    pub fn tasks(&self, cx: &Context<Self>) -> Div {
        let pending = self.queue.counts().2;
        let files = service::files(&service::paths(), &self.settings);
        let head = row()
            .mt_6()
            .child(heading("Downloads"))
            .when(pending > 0, |r| {
                r.child(
                    div()
                        .text_color(rgb(0x817f7f))
                        .child(format!("{} to go", quantity(pending, "chapter"))),
                )
            })
            .child(div().flex_1())
            .when(pending > 0, |r| {
                let paused = self.queue.paused;
                r.child(
                    button_base(cx, "pause-all", false, |s, _| {
                        s.queue.paused ^= true;
                        s.save_queue();
                        if !s.queue.paused {
                            s.start_next()
                        }
                    })
                    .gap_2()
                    .debug_selector(|| "pause-all".into())
                    .child(icon(if paused { "play" } else { "pause" }, INK, 15.))
                    .child(if paused { "Resume" } else { "Pause" }),
                )
            })
            .when(pending > 0, |r| {
                r.child(
                    button_base(cx, "cancel-all", false, |s, _| {
                        s.tasks_view.confirm = Some(Confirm::Cancel)
                    })
                    .debug_selector(|| "cancel-all".into())
                    .text_color(rgb(0xf08585))
                    .gap_2()
                    .child(icon("x", 0xf08585, 15.))
                    .child("Cancel all"),
                )
            });
        let mut body = col().gap_3().child(
            col().gap_1().child(label("Tasks")).child(
                div()
                    .text_color(rgb(0x817f7f))
                    .child("Downloads and exports, running and finished."),
            ),
        );
        if self.tasks_empty() {
            return body.child(self.empty_tasks(cx));
        }
        body = body.child(head);
        for batch in self.queue.batches.iter().filter(|b| b.status.is_active()) {
            let title = &batch.title;
            let items = &batch.requests;
            let i = batch.id;
            let running = batch.status == BatchStatus::Running;
            let waiting = batch.status == BatchStatus::Waiting;
            let mut details = col().gap_1().flex_1().min_w_0().child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.clone()),
            );
            if running {
                let p = &self.progress;
                let elapsed = p.started.map_or(0., |at| at.elapsed().as_secs_f32());
                let rate = p.pages as f32 / elapsed.max(0.1);
                let mut note = format!("{} of {} chapters done", p.done, p.total);
                if self.flag.is_paused() {
                    note.push_str("    Paused")
                } else if rate > 0. && elapsed > 0.5 {
                    note.push_str(&format!("    about {rate:.1} pages a second"));
                    if p.fraction() > 0.01 {
                        let remaining = (elapsed * (1. - p.fraction()) / p.fraction()) as u64;
                        note.push_str(&format!(
                            "    about {} left",
                            wording::human_duration(remaining)
                        ))
                    }
                }
                let mut active = row().flex_wrap().gap_2();
                for (name, done, total) in p.active.values() {
                    active = active.child(
                        col()
                            .gap_1()
                            .p_2()
                            .w(px(172.))
                            .rounded_lg()
                            .bg(rgb(DARK))
                            .child(
                                row()
                                    .text_size(px(12.))
                                    .child(div().flex_1().truncate().child(name.clone()))
                                    .child(format!("{done}/{total}")),
                            )
                            .child(meter(*done as f32 / (*total).max(1) as f32)),
                    )
                }
                details = details
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(0x817f7f))
                            .child(note),
                    )
                    .child(meter(p.fraction()))
                    .child(active);
            } else {
                details = details.child(format!("{} remaining", quantity(items.len(), "chapter")))
            }
            body = body.child(
                row()
                    .id(("queue", i as usize))
                    .items_start()
                    .gap_4()
                    .py_2()
                    .child(cover(files.cover_path(&library::series_id(title)), 72.))
                    .child(details)
                    .when(running, |r| {
                        let stopping = batch.progress.stopping;
                        r.child(
                            button_base(cx, "pause-batch", false, move |s, _| {
                                if !stopping && s.queue.pause(i) {
                                    s.save_queue();
                                }
                            })
                            .debug_selector(|| "pause-batch".into())
                            .gap_2()
                            .child(icon("pause", INK, 14.))
                            .child(if stopping {
                                "Pausing…"
                            } else {
                                "Pause"
                            }),
                        )
                    })
                    .when(!running, |r| {
                        r.child(button(
                            cx,
                            if waiting { "Pause" } else { "Resume" },
                            false,
                            move |s, _| {
                                if waiting {
                                    s.queue.pause(i);
                                } else {
                                    s.queue.resume(i);
                                }
                                s.save_queue();
                                s.start_next()
                            },
                        ))
                    })
                    .when(waiting, |r| {
                        r.child(button(cx, "Next", false, move |s, _| {
                            s.queue.prioritize(i);
                            s.save_queue()
                        }))
                    })
                    .child(
                        button_base(cx, format!("remove-{i}"), false, move |s, _| {
                            s.queue.cancel(i);
                            if running {
                                s.flag.resume();
                                s.status = "Cancelling…".into()
                            }
                            s.save_queue()
                        })
                        .px_2()
                        .bg(rgb(BG))
                        .child(icon("x", INK, 16.)),
                    ),
            );
        }
        if self.busy && self.cancellable && !self.downloading {
            body = body
                .when_some(self.progress.export.as_ref(), |v, (_, title)| {
                    v.child(
                        col()
                            .gap_2()
                            .child(heading("Exporting"))
                            .child(div().truncate().child(title.clone()))
                            .child(meter(self.progress.fraction())),
                    )
                })
                .child(
                    row()
                        .child(div().flex_1().truncate().child(self.status.clone()))
                        .when(self.progress.export.is_some(), |r| {
                            r.child(
                                self.pause_button("pause-export", cx)
                                    .debug_selector(|| "pause-export".into()),
                            )
                        })
                        .child(button(cx, "Cancel", false, |s, _| {
                            s.flag.cancel();
                            s.flag.resume();
                            s.status = "Cancelling…".into()
                        })),
                );
        } else if pending == 0 {
            body = body.child(
                div()
                    .text_color(rgb(0x817f7f))
                    .child("No downloads in progress."),
            )
        }
        if !self.exports.records.is_empty() {
            body = body.child(heading("Exports").mt_8())
        }
        for rec in self.exports.records.iter().rev() {
            let key = rec.id.clone();
            let title_id = rec.series_id.clone();
            let expanded = self.tasks_view.expanded.as_ref() == Some(&key);
            let bytes = rec.files.iter().map(|f| f.bytes).sum::<u64>();
            let title = row()
                .gap_2()
                .child(
                    div()
                        .id("export-title")
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(rec.title.clone())
                        .when(self.db.find(&title_id).is_some(), |r| {
                            r.cursor_pointer()
                                .hover(|r| r.text_color(rgb(LIGHT)))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.select(title_id.clone());
                                    cx.notify()
                                }))
                        }),
                )
                .child(
                    div()
                        .rounded_full()
                        .bg(rgb(THIRD))
                        .px_2()
                        .text_size(px(12.))
                        .child(rec.format.to_uppercase()),
                );
            let info = col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(title)
                .child(div().text_size(px(13.)).child(format!(
                    "{}    {}    {}",
                    quantity(rec.chapters, "chapter"),
                    quantity(rec.pages, "page"),
                    human_bytes(bytes)
                )))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(0x817f7f))
                        .child(format!("Exported {}", ago(service::now(), rec.at))),
                );
            let mut entry = col()
                .id(SharedString::from(key.clone()))
                .gap_1()
                .py_2()
                .child(
                    row()
                        .gap_4()
                        .child(cover(files.cover_path(&rec.series_id), 54.))
                        .child(info)
                        .child(
                            row()
                                .id("target")
                                .max_w(relative(0.35))
                                .gap_1()
                                .text_size(px(13.))
                                .child(div().truncate().child(rec.target.clone()))
                                .when_some(
                                    rec.files
                                        .first()
                                        .filter(|f| PathBuf::from(&f.path).is_absolute()),
                                    |r, file| {
                                        let path = PathBuf::from(&file.path);
                                        r.cursor_pointer()
                                            .child(icon("external-link", INK, 15.))
                                            .on_click(move |_, _, cx| cx.reveal_path(&path))
                                    },
                                ),
                        )
                        .child(
                            button_base(cx, "export-more", false, move |s, _| {
                                s.tasks_view.expanded = (!expanded).then(|| key.clone())
                            })
                            .px_2()
                            .bg(rgb(BG))
                            .child(icon("ellipsis", INK, 18.)),
                        ),
                );
            if expanded {
                for (index, file) in rec.files.iter().enumerate() {
                    let path = file.path.clone();
                    let id = rec.id.clone();
                    let local = PathBuf::from(&path).is_absolute();
                    entry = entry.child(
                        row()
                            .id(("file", index))
                            .ml_8()
                            .p_2()
                            .bg(rgb(DARK))
                            .rounded_lg()
                            .child(div().flex_1().truncate().child(path.clone()))
                            .child(human_bytes(file.bytes))
                            .child(button(
                                cx,
                                if local {
                                    "Delete file"
                                } else {
                                    "Remove from list"
                                },
                                false,
                                move |s, _| {
                                    if local {
                                        s.tasks_view.confirm =
                                            Some(Confirm::Delete(id.clone(), path.clone()))
                                    } else {
                                        s.send(
                                            Command::ForgetFile(id.clone(), path.clone(), false),
                                            "Updating history…",
                                        )
                                    }
                                },
                            )),
                    );
                }
                if let Some(settings) = &rec.settings {
                    let settings = settings.clone();
                    let name = rec.title.clone();
                    entry = entry.child(row().justify_end().child(button(
                        cx,
                        "Save as preset",
                        false,
                        move |s, _| s.create_preset(&name, settings.clone(), false),
                    )))
                }
            }
            body = body.child(entry);
        }
        if self.queue.batches.iter().any(|b| !b.status.is_active()) {
            body = body.child(
                row()
                    .mt_6()
                    .justify_between()
                    .child(heading("Finished downloads"))
                    .child(button(cx, "Clear finished", false, |s, _| {
                        s.queue.clear_finished();
                        s.save_queue()
                    })),
            );
        }
        for batch in self
            .queue
            .batches
            .iter()
            .rev()
            .filter(|b| !b.status.is_active())
        {
            let id = batch.id;
            let mut info = col()
                .gap_1()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .text_color(rgb(LIGHT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(batch.title.clone()),
                )
                .child(batch.summary.clone().unwrap_or_default());
            if let Some(stats) = batch.stats {
                info = info.child(div().text_xs().child(format!(
                    "{} · {}",
                    quantity(stats.pages, "page"),
                    wording::human_duration(stats.secs)
                )));
            }
            let expanded = self.tasks_view.failures == Some(id);
            if expanded {
                for reason in &batch.skipped {
                    info = info.child(div().text_color(rgb(0xf08585)).child(reason.clone()));
                }
            }
            body = body.child(
                row()
                    .id(("finished", id as usize))
                    .py_2()
                    .items_start()
                    .gap_2()
                    .child(cover(files.cover_path(&batch.series_id), 64.))
                    .child(info)
                    .when(!batch.skipped.is_empty(), |r| {
                        r.child(
                            button(
                                cx,
                                if expanded { "Hide details" } else { "Details" },
                                false,
                                move |s, _| {
                                    s.tasks_view.failures = (!expanded).then_some(id);
                                },
                            )
                            .debug_selector(move || format!("failed-details-{id}")),
                        )
                    })
                    .when(!batch.failed.is_empty(), |r| {
                        r.child(
                            button(
                                cx,
                                format!("Try {} again", quantity(batch.failed.len(), "chapter")),
                                true,
                                move |s, _| {
                                    s.queue.retry(id, service::now());
                                    s.save_queue();
                                    s.start_next()
                                },
                            )
                            .debug_selector(move || format!("retry-failed-{id}")),
                        )
                    })
                    .child(
                        button_base(cx, "remove-download", false, move |s, _| {
                            s.queue.remove(id);
                            s.save_queue()
                        })
                        .px_2()
                        .bg(rgb(BG))
                        .child(icon("x", INK, 16.)),
                    ),
            );
        }
        if !self.history.is_empty() {
            body = body.child(heading("Recent activity").mt_6());
            for entry in &self.history {
                body = body.child(div().py_1().child(entry.clone()))
            }
        }
        body
    }

    pub fn task_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        if self.page != Tasks {
            return None;
        }
        let (title, note, action) = match self.tasks_view.confirm.as_ref()? {
            Confirm::Cancel => (
                "Cancel all downloads?",
                "The download that is running stops, and the ones waiting are taken out of the queue. What was already downloaded is kept.".into(),
                "Cancel all",
            ),
            Confirm::Delete(_, path) => ("Delete this file?", path.clone(), "Delete"),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x00000099))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    col()
                        .w(px(480.))
                        .bg(rgb(BG))
                        .rounded(px(25.))
                        .p_6()
                        .child(label(title))
                        .child(note)
                        .child(
                            row()
                                .justify_end()
                                .child(
                                    button(cx, "Keep", false, |s, _| s.tasks_view.confirm = None)
                                        .debug_selector(|| "keep-tasks".into()),
                                )
                                .child(
                                    button(cx, action, false, |s, _| {
                                        match s.tasks_view.confirm.take() {
                                            Some(Confirm::Cancel) => {
                                                if s.downloading {
                                                    s.flag.cancel();
                                                    s.flag.resume()
                                                }
                                                s.queue.cancel_all();
                                                s.save_queue();
                                            }
                                            Some(Confirm::Delete(id, path)) => s.send(
                                                Command::ForgetFile(id, path, true),
                                                "Deleting…",
                                            ),
                                            None => {}
                                        }
                                    })
                                    .text_color(rgb(0xf08585))
                                    .debug_selector(|| "confirm-tasks".into()),
                                ),
                        ),
                ),
        )
    }
    pub fn close_task_dialog(&mut self) -> bool {
        self.tasks_view.confirm.take().is_some()
    }
}
