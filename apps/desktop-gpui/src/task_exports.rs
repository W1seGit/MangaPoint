//! The export history contains both local files and Wi-Fi destinations.
//! Presence checks run off the UI thread while Tasks is open.

use super::*;

impl Point {
    pub(super) fn check_export_paths(&mut self, cx: &mut Context<Self>) {
        if self.tasks_view.checking.is_some() || self.exports.records.is_empty() {
            return;
        }
        let paths: Arc<Vec<String>> = Arc::new(
            self.exports
                .records
                .iter()
                .flat_map(|r| r.files.iter())
                .filter(|f| !f.path.starts_with("http"))
                .map(|f| f.path.clone())
                .collect(),
        );
        if paths.is_empty() {
            return;
        }
        self.tasks_view.checking = Some(cx.spawn(async move |view, cx| {
            loop {
                let paths = paths.clone();
                let found = cx
                    .background_executor()
                    .spawn(async move {
                        paths
                            .iter()
                            .filter(|path| std::path::Path::new(path).is_file())
                            .cloned()
                            .collect::<HashSet<_>>()
                    })
                    .await;
                if view
                    .update(cx, |s, cx| {
                        if s.tasks_view.presence.as_ref() != Some(&found) {
                            s.tasks_view.presence = Some(found);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
            }
        }));
    }
    fn output_present(&self, path: &str) -> bool {
        path.starts_with("http")
            || self
                .tasks_view
                .presence
                .as_ref()
                .is_none_or(|set| set.contains(path))
    }

    pub(super) fn export_record(
        &self,
        rec: &library::ExportRecord,
        files: &library::LibraryFiles,
        cx: &Context<Self>,
    ) -> Div {
        let key = rec.id.clone();
        let bytes = rec.files.iter().map(|f| f.bytes).sum::<u64>();
        let mut details = col()
            .gap_0()
            .min_w(px(280.))
            .flex_1()
            .child(
                row()
                    .gap(px(10.))
                    .flex_wrap()
                    .child(self.task_title(
                        &rec.series_id,
                        &rec.title,
                        format!("task-export-{key}"),
                        cx,
                    ))
                    .child(chip(rec.format.to_uppercase(), INK)),
            )
            .child(
                stats()
                    .child(format!(
                        "{} · {}",
                        plural(rec.chapters, "chapter"),
                        plural(rec.pages, "page")
                    ))
                    .child(human_bytes(bytes)),
            )
            .child(when_line("Exported", rec.at));
        if rec.files.len() > 1 {
            for (i, f) in rec.files.iter().enumerate() {
                details = details.child(self.export_file(f, &rec.id, i, cx));
            }
        }
        let place = rec
            .target
            .strip_prefix("folder ")
            .unwrap_or(&rec.target)
            .to_owned();
        let local = rec
            .files
            .first()
            .filter(|f| {
                !f.path.is_empty() && !f.path.starts_with("http") && self.output_present(&f.path)
            })
            .map(|f| PathBuf::from(&f.path));
        let tip = if local.is_some() {
            format!("Show the file in its folder: {place}")
        } else {
            "The file is not there any more".into()
        };
        let folder = path_label(place, local.is_some())
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .when_some(local, |el, path| {
                el.on_click(move |_, _, cx| cx.reveal_path(&path))
            });

        let selector = format!("export-menu-{key}");
        let menu = row()
            .id("export-more")
            .debug_selector(move || selector.clone())
            .size(px(48.))
            .justify_center()
            .rounded_full()
            .flex_none()
            .cursor_pointer()
            .hover(|e| e.bg(rgb(THIRD)))
            .tooltip(|w, cx| Tooltip::new("More actions").build(w, cx))
            .child(icon("ellipsis", INK, 18.))
            .on_click(cx.listener(move |s, e: &ClickEvent, window, cx| {
                let size = window.viewport_size();
                let p = e.position();
                let left = (p.x - px(264.)).clamp(px(8.), size.width - px(284.));
                let top = if p.y + px(128.) < size.height {
                    p.y + px(30.)
                } else {
                    p.y - px(119.)
                };
                s.tasks_view.menu = Some((key.clone(), gpui::point(left, top)));
                cx.notify()
            }));
        div().child(
            row()
                .id(SharedString::from(rec.id.clone()))
                .w_full()
                .px(px(4.))
                .py(px(12.))
                .gap(px(16.))
                .child(cover(files, &rec.series_id, 54.))
                .child(details)
                .child(
                    row()
                        .min_w_0()
                        .max_w(relative(0.52))
                        .gap(px(14.))
                        .child(folder)
                        .child(menu),
                ),
        )
    }

    fn export_file(
        &self,
        file: &library::ExportedFileRecord,
        record: &str,
        index: usize,
        cx: &Context<Self>,
    ) -> Div {
        let path = file.path.clone();
        let name = std::path::Path::new(&path)
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
        let id = record.to_string();
        let tip = path.clone();
        let label = div()
            .id(("export-part", index))
            .min_w_0()
            .truncate()
            .child(name)
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
        let mut entry = row().min_w_0().mt(px(4.)).gap(px(10.)).child(label);
        let button = if self.output_present(&path) {
            entry = entry.child(small(human_bytes(file.bytes)));
            action(
                cx,
                format!("delete-export-{id}-{index}"),
                "trash",
                "Delete this file",
                true,
                move |s, _| s.tasks_view.confirm = Some(Confirm::File(id.clone(), path.clone())),
            )
        } else {
            entry = entry.child(chip("missing", WARN));
            action(
                cx,
                format!("forget-export-{id}-{index}"),
                "x",
                "Take it off this list",
                false,
                move |s, _| {
                    s.send(
                        Command::ForgetFile(id.clone(), path.clone(), false),
                        "Updating history…",
                    );
                },
            )
        };
        entry.child(button.w(px(47.)).h(px(34.)))
    }

    pub(super) fn export_task_menu(&self, cx: &Context<Self>) -> Option<Div> {
        let (key, position) = self.tasks_view.menu.as_ref()?;
        let rec = self.exports.records.iter().find(|r| &r.id == key)?;
        let title = rec.title.clone();
        let settings = rec.settings.clone();
        let enabled = settings.is_some();
        let save = button_base(cx, "task-save-preset", false, move |s, _| {
            let Some(settings) = settings.as_ref() else {
                return;
            };
            s.tasks_view.menu = None;
            s.save_export_preset(&title, settings);
        })
        .debug_selector(|| "task-save-preset".into())
        .w_full()
        .justify_start()
        .h(px(35.))
        .gap(px(10.))
        .rounded(px(13.))
        .px(px(12.))
        .bg(transparent_black())
        .tooltip(move |w, cx| {
            Tooltip::new(if enabled {
                "Keep how this series was converted for this export as a preset"
            } else {
                "This export did not keep its settings"
            })
            .build(w, cx)
        })
        .when(!enabled, |el| el.opacity(0.45).cursor_default())
        .child(icon("layers", INK, 15.))
        .child("Save its settings as a preset");
        let (id, title, count) = (key.clone(), rec.title.clone(), rec.files.len());
        let delete = button_base(cx, "task-delete-export", false, move |s, _| {
            s.tasks_view.menu = None;
            s.tasks_view.confirm = Some(Confirm::Export {
                id: id.clone(),
                title: title.clone(),
                count,
            });
        })
        .debug_selector(|| "task-delete-export".into())
        .w_full()
        .justify_start()
        .h(px(35.))
        .gap(px(10.))
        .rounded(px(13.))
        .px(px(12.))
        .bg(transparent_black())
        .text_color(rgb(BAD))
        .child(icon("trash", BAD, 15.))
        .child("Delete");
        let menu = menu_surface()
            .absolute()
            .left(position.x)
            .w(px(276.))
            .child(save)
            .child(delete);
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("close-task-menu")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.tasks_view.menu = None;
                            cx.notify()
                        })),
                )
                .child(menu_in(
                    menu,
                    "task-action-menu",
                    f32::from(position.y),
                    self.settings.animations,
                )),
        )
    }
    fn save_export_preset(&mut self, title: &str, settings: &library::ConversionSettings) {
        let all = self.presets.all();
        let name = (1..=20)
            .map(|n| {
                if n == 1 {
                    title.to_owned()
                } else {
                    format!("{title} {n}")
                }
            })
            .find(|name| {
                !all.iter()
                    .any(|item| item.preset.name.eq_ignore_ascii_case(name))
            })
            .unwrap_or_else(|| title.to_owned());
        self.create_preset(&name, settings.clone(), false);
    }
}
impl Point {
    pub(super) fn delivery_queue(
        &self,
        files: &library::LibraryFiles,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.delivery;
        let mut queue = col().gap_0();
        if let Some((id, title, error)) = &state.error {
            queue = queue.child(
                row()
                    .items_start()
                    .gap(px(16.))
                    .px(px(4.))
                    .py(px(12.))
                    .when(!id.is_empty(), |el| el.child(cover(files, id, 54.)))
                    .child(
                        col()
                            .gap_0()
                            .flex_1()
                            .min_w_0()
                            .child(
                                row()
                                    .child(div().font_weight(FontWeight::BOLD).child(title.clone()))
                                    .child(chip("stopped", BAD)),
                            )
                            .child(small(error.clone())),
                    )
                    .child(action(
                        cx,
                        "dismiss-export-error".into(),
                        "x",
                        "Dismiss",
                        false,
                        |s, _| s.delivery.error = None,
                    )),
            );
        }
        if state.active() {
            let planned = state.plan.items.first();
            let (id, title) = state.current.clone().unwrap_or_else(|| {
                if let Some(item) = planned {
                    let id = item.series_id.clone();
                    let title = self
                        .db
                        .find(&id)
                        .map_or_else(|| id.clone(), |book| book.title.clone());
                    (id, title)
                } else {
                    (String::new(), "Preparing…".into())
                }
            });
            let count = planned.map_or(0, |item| item.keys.len());
            queue = queue.child(self.active_export(&id, title, count, files, width, cx));
        }
        for (index, item) in state.plan.items.iter().enumerate().skip(1) {
            let id = item.series_id.clone();
            let title = self
                .db
                .find(&id)
                .map_or_else(|| id.clone(), |book| book.title.clone());
            queue = queue.child(
                row()
                    .id(("queued-export", index))
                    .items_start()
                    .gap(px(16.))
                    .px(px(4.))
                    .py(px(12.))
                    .child(cover(files, &id, 54.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_0()
                            .child(
                                row()
                                    .child(
                                        div().font_weight(FontWeight::BOLD).truncate().child(title),
                                    )
                                    .child(chip("waiting", INK)),
                            )
                            .child(small(format!(
                                "{} waiting",
                                plural(item.keys.len(), "chapter")
                            ))),
                    )
                    .child(
                        action(
                            cx,
                            format!("drop-waiting-{index}"),
                            "x",
                            "Take it out of the line",
                            false,
                            move |s, _| s.remove_delivery(&id),
                        )
                        .w(px(47.))
                        .h(px(34.)),
                    ),
            );
        }
        queue
    }
    fn active_export(
        &self,
        id: &str,
        title: String,
        count: usize,
        files: &library::LibraryFiles,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let progress = &self.delivery.progress;
        let paused = !self.delivery.running();
        let status = if paused {
            "paused"
        } else if progress.writing.is_some() {
            "writing"
        } else {
            "exporting"
        };
        let mut details = col().flex_1().min_w_0().gap_0().child(
            row()
                .gap(px(10.))
                .child(div().font_weight(FontWeight::BOLD).truncate().child(title))
                .child(chip(status, if paused { WARN } else { INK })),
        );
        let mut info = stats().mt(px(2.)).mb(px(8.));
        if let Some(writing) = &progress.writing {
            info = info.child(
                div()
                    .debug_selector(|| "export-writing".into())
                    .child(format!(
                        "Writing {} of {}",
                        human_bytes(writing.done),
                        human_bytes(writing.total)
                    )),
            );
            if !paused {
                if writing.flushing {
                    info = info.child(
                        div()
                            .debug_selector(|| "export-flushing".into())
                            .child("making sure the drive has all of it"),
                    );
                } else {
                    if let Some(speed) = writing.bytes_per_second() {
                        info = info.child(format!("{} a second", human_bytes(speed as u64)));
                    }
                    if let Some(eta) = writing.eta_secs() {
                        info = info.child(format!("about {} left", human_duration(eta)));
                    }
                }
            }
        } else {
            let total = progress.total().max(count);
            if total > 0 {
                info = info.child(format!(
                    "{} of {} done",
                    progress.done(),
                    plural(total, "chapter")
                ));
            }
            if !paused {
                if let Some(rate) = progress.pages_per_second() {
                    info = info.child(format!("about {rate:.1} pages a second"));
                }
                if let Some(eta) = progress.eta_secs() {
                    info = info.child(format!("about {} left", human_duration(eta)));
                }
            }
        }
        if paused {
            info = info.child("goes on from here when resumed, even after the app is closed");
        }
        details = details.child(info).child(meter(progress.fraction()));
        if !paused && progress.writing.is_none() {
            details = details.children(active_chapters(progress, width - 276., 12));
        }
        if let Some(note) = &progress.note {
            details = details.child(small(note.clone()).mt(px(3.)));
        }
        let key = id.to_owned();
        let actions = row()
            .gap(px(6.))
            .items_start()
            .child(
                button_base(cx, "pause-export", false, |s, _| s.toggle_delivery())
                    .debug_selector(|| "pause-export".into())
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(icon(if paused { "play" } else { "pause" }, INK, 14.))
                    .child(if paused { "Resume" } else { "Pause" }),
            )
            .when(!id.is_empty(), |el| {
                el.child(
                    action(
                        cx,
                        "remove-export".into(),
                        "x",
                        "Stop it for good",
                        false,
                        move |s, _| s.remove_delivery(&key),
                    )
                    .w(px(47.))
                    .h(px(34.)),
                )
            });
        row()
            .items_start()
            .gap(px(16.))
            .pt(px(18.))
            .pb(px(20.))
            .px(px(4.))
            .when(!id.is_empty(), |el| el.child(cover(files, id, 72.)))
            .child(details)
            .child(actions)
    }
}
