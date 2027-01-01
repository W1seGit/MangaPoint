//! The export history contains both local files and Wi-Fi destinations.
//! Presence checks run off the UI thread while Tasks is open.

use super::*;
use gpui_component::FocusTrapElement;
use std::{cell::Cell, rc::Rc};

const MENU_WIDTH: f32 = 260.;
const MENU_HEIGHT: f32 = 86.;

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
        // Mouse clicks report the release point and keyboard clicks report
        // the bottom left corner. Anchor both to the measured button instead.
        let anchor = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let measurement = anchor.clone();
        let open = self
            .tasks_view
            .menu
            .as_ref()
            .is_some_and(|(id, _)| id == &key);
        let menu = button_base(cx, "export-more", false, |_, _| {})
            .aria_label(format!("More actions for {}", rec.title))
            .aria_expanded(open)
            .debug_selector(move || selector.clone())
            .size(px(48.))
            .px_0()
            .bg(transparent_black())
            .tooltip(scene::tip("More actions"))
            .hover_background(THIRD)
            .text_color(rgb(MUTED))
            .child(ActionGlyph {
                name: "ellipsis",
                size: 18.,
                selector: format!("export-menu-{key}"),
            })
            .with_window(cx.listener(move |s, _, window, cx| {
                let size = window.viewport_size();
                let bounds = anchor.get();
                let left = (bounds.right() - px(MENU_WIDTH))
                    .clamp(px(8.), size.width - px(MENU_WIDTH + 8.));
                let top = if bounds.bottom() + px(MENU_HEIGHT + 14.) <= size.height {
                    bounds.bottom() + px(6.)
                } else {
                    bounds.top() - px(MENU_HEIGHT + 10.)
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
                        .on_children_prepainted(move |bounds, _, _| {
                            if let Some(button) = bounds.last() {
                                measurement.set(*button);
                            }
                        })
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
            .flex_1()
            .text_color(rgb(MUTED))
            .text_size(px(12.47))
            .line_height(px(15.))
            .min_w_0()
            .truncate()
            .child(name)
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
        let mut entry = row().min_w_0().py(px(3.)).gap(px(12.)).child(label);
        let button = if self.output_present(&path) {
            entry = entry.child(small(human_bytes(file.bytes)));
            action(
                cx,
                format!("delete-export-{id}-{index}"),
                "trash",
                "Delete this file",
                ActionSize::Small,
                move |s, _| s.tasks_view.confirm = Some(Confirm::File(id.clone(), path.clone())),
            )
        } else {
            entry = entry.child(chip("missing", WARN));
            action(
                cx,
                format!("forget-export-{id}-{index}"),
                "x",
                "Take it off this list",
                ActionSize::Small,
                move |s, _| {
                    s.send(
                        Command::ForgetFile(id.clone(), path.clone(), false),
                        "Updating history…",
                    );
                },
            )
        };
        entry.child(button)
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
        .text_size(px(14.5))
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
        .disabled(!enabled)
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
        .text_size(px(14.5))
        .gap(px(10.))
        .rounded(px(13.))
        .px(px(12.))
        .bg(transparent_black())
        .text_color(rgb(BAD))
        .child(icon("trash", BAD, 15.))
        .child("Delete");
        let menu = menu_surface()
            .debug_selector(|| "export-record-actions".into())
            .absolute()
            .left(position.x)
            .w(px(MENU_WIDTH))
            .child(save)
            .child(delete);
        let (index, scope) = self.dialogs.mount(cx);
        Some(
            div().absolute().inset_0().child(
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
                    ))
                    .tab_group()
                    .focus_trap(("task-actions", index), &scope)
                    .role(Role::Menu),
            ),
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
                        ActionSize::Small,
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
                    .child(action(
                        cx,
                        format!("drop-waiting-{index}"),
                        "x",
                        "Take it out of the line",
                        ActionSize::Small,
                        move |s, _| s.remove_delivery(&id),
                    )),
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
                el.child(action(
                    cx,
                    "remove-export".into(),
                    "x",
                    "Stop it for good",
                    ActionSize::Small,
                    move |s, _| s.remove_delivery(&key),
                ))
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
