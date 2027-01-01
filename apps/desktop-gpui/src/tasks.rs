//! Download and export history share a scrollable page. The backing records
//! stay with the worker. Render just the rows at the viewport, including when
//! an active job is producing frequent progress events.
use super::*;
use crate::queue::{Batch, BatchStatus};
use gpui_component::scroll::ScrollbarHandle;
use gpui_component::tooltip::Tooltip;
use illustrations::icon;
use scene::*;
use std::{collections::HashSet, time::Duration};
use wording::{ago, human_bytes, human_duration, plural};

#[path = "task_exports.rs"]
mod exports;

const MUTED: u32 = 0x817f7f;
const BAD: u32 = 0xf08585;
const WARN: u32 = 0xe3b341;
const OK: u32 = 0x7fd18b;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Title,
    Empty,
    Downloads,
    Download(usize),
    Exports,
    Delivery,
    Record(usize),
}
pub struct TasksView {
    items: Vec<Row>,
    list: ListState,
    width: f32,
    presence: Option<HashSet<String>>,
    checking: Option<Task<()>>,
    confirm: Option<Confirm>,
    menu: Option<(String, gpui::Point<Pixels>)>,
}
impl Default for TasksView {
    fn default() -> Self {
        Self {
            items: vec![],
            list: ListState::new(0, ListAlignment::Top, px(160.)),
            width: 0.,
            presence: None,
            checking: None,
            confirm: None,
            menu: None,
        }
    }
}
impl TasksView {
    pub fn invalidate(&mut self) {
        self.checking = None;
        self.presence = None;
    }
    pub fn leave(&mut self) {
        self.invalidate();
        self.confirm = None;
        self.menu = None;
        self.list.reset(0);
        self.items.clear();
    }
}
enum Confirm {
    Cancel,
    Clear(usize),
    Downloads {
        id: String,
        title: String,
        bytes: u64,
    },
    File(String, String),
    Export {
        id: String,
        title: String,
        count: usize,
    },
}
fn heading(name: &'static str) -> Div {
    div()
        .font_family(PIXEL)
        .text_color(white())
        .text_size(px(19.575))
        .line_height(px(24.))
        .child(name)
}
fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.47))
        .line_height(px(15.))
        .text_color(rgb(MUTED))
        .child(text.into())
}
fn stats() -> Div {
    row()
        .gap_x(px(14.))
        .gap_y(px(4.))
        .mt(px(4.))
        .flex_wrap()
        .text_color(rgb(MUTED))
        .text_size(px(11.89))
        .line_height(px(14.))
}
fn when_line(what: &str, at: u64) -> Div {
    small(format!("{what} {}", ago(service::now(), at)))
        .mt(px(3.))
        .text_size(px(11.6))
        .line_height(px(14.))
}
fn chip(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .rounded_full()
        .px(px(8.))
        .py(px(1.))
        .text_size(px(11.31))
        .line_height(px(14.))
        .bg(rgb(SUB))
        .text_color(rgb(color))
        .child(text.into())
}
/// Keep each row's animation with its GPUI element. Starting a chapter
/// slides a 35% bar until the page count is available. Measured progress
/// follows the same quarter-second ease and percent rounding as the reader.
#[derive(IntoElement)]
struct ProgressFill {
    fraction: Option<f32>,
    chapter: bool,
}

impl RenderOnce for ProgressFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (width, left, selector) = match self.fraction {
            Some(value) => {
                let target = (100. * value.clamp(0., 1.)).round() / 100.;
                let fill = animate_value(
                    "progress-width",
                    target,
                    0.25,
                    [0.25, 0.1, 0.25, 1.],
                    window,
                    cx,
                );
                (
                    fill,
                    0.,
                    if self.chapter {
                        "chapter-fill"
                    } else {
                        "meter-fill"
                    },
                )
            }
            None => {
                let now = cx.background_executor().now();
                let t = window.with_global_id("progress-start".into(), |id, window| {
                    window.with_element_state(id, |start: Option<Instant>, window| {
                        let start = start.unwrap_or(now);
                        window.request_animation_frame();
                        (
                            (now.duration_since(start).as_secs_f32() / 1.1).fract(),
                            start,
                        )
                    })
                });
                let left = lerp(-0.35, 1., ease(t, [0.42, 0., 0.58, 1.]));
                (0.35, left, "chapter-busy")
            }
        };
        div()
            .absolute()
            .h_full()
            .rounded_full()
            .bg(rgb(INK))
            .debug_selector(move || selector.into())
            .left(relative(left))
            .w(relative(width))
    }
}

fn track(fill: ProgressFill) -> Stateful<Div> {
    div()
        .id("progress-track")
        .relative()
        .role(Role::ProgressIndicator)
        .when_some(fill.fraction, |bar, n| {
            bar.aria_value(format!("{:.0}%", 100. * n))
        })
        .w_full()
        .h(px(if fill.chapter { 3. } else { 6. }))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(THIRD))
        .child(fill)
}

pub fn meter(fraction: f32) -> Stateful<Div> {
    track(ProgressFill {
        fraction: Some(fraction),
        chapter: false,
    })
}

fn cover(files: &library::LibraryFiles, id: &str, w: f32) -> Div {
    div()
        .w(px(w))
        .h(px(w * 1.5))
        .flex_none()
        .overflow_hidden()
        .rounded(px(8.))
        .child(
            illustrations::cover(files.cover_path(id))
                .size_full()
                .rounded(px(8.)),
        )
}
enum ActionSize {
    Small,
    Large,
}

/// GPUI's SVG element takes an explicit tint. Use the button's current
/// animated color so the icon brightens along with the hover background.
#[derive(IntoElement)]
struct ActionGlyph {
    name: &'static str,
    size: f32,
    selector: String,
}

impl RenderOnce for ActionGlyph {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        icon(self.name, MUTED, self.size)
            .text_color(window.text_style().color)
            .debug_selector(move || format!("{}-glyph", self.selector))
    }
}

fn action(
    cx: &Context<Point>,
    id: String,
    glyph: &'static str,
    tip: &'static str,
    size: ActionSize,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Button {
    let (width, height, side) = match size {
        ActionSize::Large => (48., 48., 18.),
        ActionSize::Small => (47., 34., 14.),
    };
    let selector = id.clone();
    button_base(cx, id.clone(), false, click)
        .debug_selector(move || id.clone())
        .aria_label(tip)
        .w(px(width))
        .h(px(height))
        .px_0()
        .bg(transparent_black())
        .text_color(rgb(MUTED))
        .tooltip(scene::tip(tip))
        .hover_background(THIRD)
        .child(ActionGlyph {
            name: glyph,
            size: side,
            selector,
        })
}

impl Point {
    pub fn tasks_empty(&self) -> bool {
        self.queue.batches.is_empty()
            && self.exports.records.is_empty()
            && !self.downloading
            && !self.cancellable
            && self.delivery.error.is_none()
            && !self.delivery.active()
    }
    fn task_items(&self) -> Vec<Row> {
        if self.tasks_empty() {
            return vec![Row::Title, Row::Empty];
        }
        let batches = &self.queue.batches;
        let mut rows = Vec::with_capacity(4 + batches.len() + self.exports.records.len());
        rows.extend([Row::Title, Row::Downloads]);
        rows.extend(
            batches
                .iter()
                .enumerate()
                .filter(|(_, b)| b.status == BatchStatus::Running)
                .map(|(i, _)| Row::Download(i)),
        );
        rows.extend(
            batches
                .iter()
                .enumerate()
                .filter(|(_, b)| matches!(b.status, BatchStatus::Waiting | BatchStatus::Paused))
                .map(|(i, _)| Row::Download(i)),
        );
        rows.extend(
            batches
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, b)| !b.status.is_active())
                .map(|(i, _)| Row::Download(i)),
        );
        rows.push(Row::Exports);
        if self.delivery.active() || self.delivery.error.is_some() {
            rows.push(Row::Delivery);
        }
        rows.extend((0..self.exports.records.len()).rev().map(Row::Record));
        rows
    }
    pub fn tasks(&mut self, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.check_export_paths(cx);
        let rows = self.task_items();
        let count = rows.len();
        let view = &mut self.tasks_view;
        let list_state = view.list.clone();
        if rows != view.items || w != view.width {
            view.items = rows;
            view.width = w;
            finder::seed_page(&list_state, count, px(105.), window, cx);
        }
        let files = service::files(&service::paths(), &self.settings);
        let overflow = list_state.content_size().height > px(h);
        let gutter = if overflow { 12. } else { 0. };
        let margin = ((w - gutter - 1560.) * 0.5).max(36.);
        let entries = list(list_state.clone(), cx.processor(move |s, i: usize, _, cx| {
            let width = w - gutter - 2. * margin;
            let item = s.tasks_view.items[i];
            let content = match item {
                Row::Title => col().gap(px(4.)).pt(px(28.)).pb(px(12.))
                    .child(label("Tasks").text_size(px(27.55)).line_height(px(35.)))
                    .child(div().text_color(rgb(MUTED)).line_height(px(17.)).child("Downloads and exports, running and finished.")),
                Row::Empty => s.empty_tasks(cx),
                Row::Downloads => s.downloads_header(cx),
                Row::Download(index) => s.download_row(&s.queue.batches[index], &files, width, cx),
                Row::Exports => heading("Exports").mt(px(52.)),
                Row::Delivery => s.delivery_queue(&files, width, cx),
                Row::Record(index) => s.export_record(&s.exports.records[index], &files, cx),
            };
            let mut entry = div().w_full().pl(px(margin)).pr(px(margin+gutter)).child(content);
            if i+1 == count {
                if matches!(item, Row::Exports | Row::Delivery) && s.exports.records.is_empty() {
                    let hint="Files you export for your reader are listed here, so you can find or delete them later.";
                    entry = entry.child(small(hint).debug_selector(|| "task-export-hint".into()).mt(px(4.)));
                }
                entry=entry.pb(px(140.));
            }
            entry.into_any_element()
        })).size_full();
        div()
            .relative()
            .size_full()
            .child(entries)
            .child(page_scrollbar(
                "task-scrollbar",
                &list_state,
                window.viewport_size(),
            ))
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
    fn downloads_header(&self, cx: &Context<Self>) -> Div {
        let (_, waiting, left) = self.queue.counts();
        let paused = self.queue.paused;
        let finished = self
            .queue
            .batches
            .iter()
            .filter(|b| !b.status.is_active())
            .count();
        let busy = finished < self.queue.batches.len();
        let mut head = row().gap(px(12.)).child(heading("Downloads"));
        if busy {
            let mut text = format!("{} to go", plural(left, "chapter"));
            if waiting > 0 {
                text.push_str(&format!(" · {waiting} more in line"));
            }
            if paused {
                text.push_str(" · paused");
            }
            head = head.child(
                div()
                    .flex_shrink(1.)
                    .min_w_0()
                    .text_color(rgb(MUTED))
                    .child(text),
            );
        }
        head = head.child(div().flex_1());
        if finished > 0 {
            head = head.child(
                button_base(cx, "clear-downloads", false, move |s, _| {
                    s.tasks_view.confirm = Some(Confirm::Clear(finished));
                })
                .debug_selector(|| "clear-downloads".into())
                .h(px(38.))
                .text_size(px(14.5))
                .child("Clear all"),
            );
        }
        if busy {
            head = head
                .child(
                    button_base(cx, "pause-all", false, |s, _| {
                        s.queue.paused ^= true;
                        s.save_queue();
                        if !s.queue.paused {
                            s.start_next();
                        }
                    })
                    .debug_selector(|| "pause-all".into())
                    .gap(px(8.))
                    .h(px(38.))
                    .text_size(px(14.5))
                    .child(icon(if paused { "play" } else { "pause" }, INK, 15.))
                    .child(if paused { "Resume" } else { "Pause" }),
                )
                .child(
                    button_base(cx, "cancel-all", false, |s, _| {
                        s.tasks_view.confirm = Some(Confirm::Cancel)
                    })
                    .debug_selector(|| "cancel-all".into())
                    .h(px(38.))
                    .text_size(px(14.5))
                    .text_color(rgb(BAD))
                    .gap(px(8.))
                    .child(icon("x", BAD, 15.))
                    .child("Cancel all"),
                );
        }
        col()
            .gap_0()
            .pt(px(30.))
            .child(head)
            .when(self.queue.batches.is_empty(), |body| {
                body.child(
            small("Chapters you add from any series are downloaded here, one series after another.")
                .mt(px(8.)).debug_selector(||"task-download-hint".into()))
            })
    }
    fn task_title(
        &self,
        id: &str,
        title: &str,
        selector: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let in_library = self.db.find(id).is_some();
        let book = id.to_owned();
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::BOLD)
            .text_size(px(14.5))
            .line_height(px(17.))
            .child(title.to_owned())
            .tooltip(move |w, cx| {
                Tooltip::new(if in_library {
                    "Open this series"
                } else {
                    "This series is no longer in your library"
                })
                .build(w, cx)
            })
            .when(in_library, |e| {
                e.role(Role::Button)
                    .tab_index(0)
                    .focus_visible(button::focus_outline)
                    .cursor_pointer()
                    .hover(|e| e.underline())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.select(book.clone());
                        cx.notify()
                    }))
            })
    }
    fn download_row(
        &self,
        b: &Batch,
        files: &library::LibraryFiles,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let id = b.id;
        let running = b.status == BatchStatus::Running;
        let total = b.chapter_count();
        let mut title = row().gap(px(10.)).flex_wrap().child(self.task_title(
            &b.series_id,
            &b.title,
            format!("task-book-{id}"),
            cx,
        ));
        title = match b.status {
            BatchStatus::Done if b.failed.is_empty() => title.child(
                row()
                    .id("done")
                    .size(px(22.))
                    .rounded_full()
                    .bg(rgba(0x7fd18b26))
                    .justify_center()
                    .child(icon("check", OK, 14.))
                    .tooltip(|w, cx| Tooltip::new("Done").build(w, cx)),
            ),
            BatchStatus::Done => title.child(chip("partly done", WARN)),
            BatchStatus::Failed(_) => title.child(chip("failed", BAD)),
            BatchStatus::Cancelled => title.child(chip("stopped", WARN)),
            BatchStatus::Paused => title.child(chip("paused", WARN)),
            _ => title,
        };
        if b.choice != pipeline::SourceChoice::Adaptive {
            title = title.child(chip("one source", INK));
        }
        let mut details = col().gap_0().flex_1().min_w_0().child(title);
        if running {
            let progress = &b.progress;
            let mut line = stats().mt(px(2.)).mb(px(8.)).child(format!(
                "{} of {} done",
                b.chapters_done(),
                plural(total, "chapter")
            ));
            if let Some(rate) = progress.pages_per_second() {
                line = line.child(format!("about {rate:.1} pages a second"));
            }
            if let Some(secs) = progress.eta_secs() {
                line = line.child(format!("about {} left", human_duration(secs)));
            }
            details = details
                .child(line)
                .child(meter(progress.fraction()))
                .children(active_chapters(progress, width - 276., 12));
            if let Some(note) = &progress.note {
                details = details.child(small(note.clone()).mt(px(3.)));
            }
        } else if b.status.is_active() {
            let label = if b.status == BatchStatus::Paused {
                "left · paused"
            } else {
                "waiting"
            };
            details = details.child(small(format!("{} {label}", plural(total, "chapter"))));
        } else {
            if let Some(summary) = &b.summary {
                details = details.child(small(summary.clone()));
            }
            if let Some(stat) = b.stats {
                let mut line = stats()
                    .child(format!("took {}", human_duration(stat.secs)))
                    .child(plural(stat.pages, "page"));
                if stat.secs > 0 && stat.pages > 0 {
                    line = line.child(format!(
                        "{:.1} pages a second",
                        stat.pages as f32 / stat.secs as f32
                    ));
                }
                details = details.child(line);
            }
            if b.finished_at > 0 {
                details = details.child(when_line("Completed", b.finished_at));
            }
            for (i, reason) in b.skipped.iter().take(3).enumerate() {
                details = details.child(
                    small(reason.clone())
                        .mt(px(3.))
                        .debug_selector(move || format!("failed-detail-{id}-{i}")),
                );
            }
        }
        let actions = if b.status.is_active() {
            self.active_actions(b, cx)
        } else {
            self.finished_actions(b, files, cx)
        };
        div().child(
            div()
                .id(("queue", id as usize))
                .w_full()
                .flex()
                .items_start()
                .gap(px(16.))
                .px(px(4.))
                .pt(px(if running { 18. } else { 12. }))
                .pb(px(if running { 20. } else { 12. }))
                .child(
                    cover(files, &b.series_id, if running { 72. } else { 54. })
                        .debug_selector(move || format!("task-cover-{id}")),
                )
                .child(details)
                .child(actions),
        )
    }

    fn active_actions(&self, b: &Batch, cx: &Context<Self>) -> Div {
        let id = b.id;
        let paused = b.status == BatchStatus::Paused;
        let waiting = b.status == BatchStatus::Waiting;
        let stopping = b.progress.stopping;
        let key = if b.status == BatchStatus::Running {
            "pause-batch".into()
        } else {
            format!("pause-batch-{id}")
        };
        row()
            .gap(px(6.))
            .flex_none()
            .items_start()
            .when(waiting, |r| {
                r.child(
                    button_base(cx, "next-batch", false, move |s, _| {
                        s.queue.prioritize(id);
                        s.save_queue();
                    })
                    .debug_selector(move || format!("prioritize-{id}"))
                    .text_size(px(13.05))
                    .tooltip(tip("Download this next"))
                    .gap(px(8.))
                    .child(icon("arrow-up-to-line", INK, 14.))
                    .child("Next"),
                )
            })
            .child(
                button_base(cx, key.clone(), false, move |s, _| {
                    if stopping {
                        return;
                    }
                    if paused {
                        s.queue.resume(id);
                    } else {
                        s.queue.pause(id);
                    }
                    s.save_queue();
                    if paused {
                        s.start_next();
                    }
                })
                .debug_selector(move || key.clone())
                .text_size(px(13.05))
                .when(waiting, |el| el.tooltip(tip("Set it aside for now")))
                .gap(px(8.))
                .disabled(stopping)
                .child(icon(if paused { "play" } else { "pause" }, INK, 14.))
                .child(if stopping {
                    "Pausing…"
                } else if paused {
                    "Resume"
                } else {
                    "Pause"
                }),
            )
            .child(
                action(
                    cx,
                    format!("remove-{id}"),
                    "x",
                    if waiting || paused {
                        "Take it out of the queue"
                    } else {
                        "Stop it for good"
                    },
                    ActionSize::Small,
                    move |s, _| {
                        if stopping {
                            return;
                        }
                        s.queue.cancel(id);
                        s.save_queue();
                    },
                )
                .disabled(stopping),
            )
    }
    fn finished_actions(
        &self,
        b: &Batch,
        files: &library::LibraryFiles,
        cx: &Context<Self>,
    ) -> Div {
        let id = b.id;
        let mut actions = row().gap(px(14.)).min_w_0().max_w(relative(0.59));
        if !b.failed.is_empty() {
            actions = actions.child(
                button_base(cx, "retry-failed", false, move |s, _| {
                    let queued = s.queue.retry(id, service::now());
                    s.save_queue();
                    if queued > 0 {
                        s.start_next();
                        s.success(format!("Trying {} again.", plural(queued, "chapter")));
                    }
                })
                .debug_selector(move || format!("retry-failed-{id}"))
                .text_size(px(13.05))
                .gap(px(8.))
                .child(icon("rotate-cw", INK, 14.))
                .child(format!("Try {} again", plural(b.failed.len(), "chapter"))),
            );
        }
        if b.status == BatchStatus::Done {
            let folder = files
                .cover_path(&b.series_id)
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let book = b.series_id.clone();
            let tip = format!("Open the folder this series is kept in: {folder}");
            actions = actions.child(
                path_label(folder, true)
                    .debug_selector(move || format!("task-folder-{id}"))
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.send(Command::OpenSeriesFolder(book.clone()), "Opening…");
                        cx.notify()
                    })),
            );
        }
        if let Some(book) = self
            .db
            .find(&b.series_id)
            .filter(|b| !b.chapters.is_empty())
        {
            let series = book.id.clone();
            let title = b.title.clone();
            let bytes = book.bytes();
            actions = actions.child(action(
                cx,
                format!("delete-downloads-{id}"),
                "trash",
                "Delete the downloaded chapters of this series",
                ActionSize::Large,
                move |s, _| {
                    s.tasks_view.confirm = Some(Confirm::Downloads {
                        id: series.clone(),
                        title: title.clone(),
                        bytes,
                    })
                },
            ));
        }
        actions.child(action(
            cx,
            format!("dismiss-download-{id}"),
            "x",
            "Take it off the list",
            ActionSize::Large,
            move |s, _| {
                s.queue.remove(id);
                s.save_queue();
            },
        ))
    }
    pub fn task_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        if self.page != Tasks {
            return None;
        }
        let Some(confirmation) = &self.tasks_view.confirm else {
            return self.export_task_menu(cx);
        };
        let (title,note,keep,action) = match confirmation {
            Confirm::Cancel => (
                String::from("Cancel all downloads?"),
                "The download that is running stops, and the ones waiting are taken out of the queue. What was already downloaded is kept.".into(),
                "Keep downloading", "Cancel all",
            ),
            Confirm::Clear(n) => (
                "Clear the finished downloads?".into(),
                format!("{} will be taken off this list. The chapters stay downloaded.",plural(*n,"finished download")),
                "Keep", "Clear",
            ),
            Confirm::Downloads {title,bytes,..} => (
                format!("Delete the downloads of {title}?"),
                format!("The downloaded chapters ({}) will be deleted from this computer. The series stays in your library, so you can download it again later. Files you already exported are kept.",human_bytes(*bytes)),
                "Keep","Delete downloads",
            ),
            Confirm::File(_,path) => (
                "Delete this file?".into(),
                format!("{path} will be deleted from your computer. Your downloaded chapters are not affected."),
                "Keep","Delete file",
            ),
            Confirm::Export {title,count,..} => (
                format!("Delete the export of {title}?"),
                format!("{} will be deleted from your computer. Your downloaded chapters are not affected.",plural(*count,"file")),
                "Keep","Delete",
            ),
        };
        Some(
            self.confirmation(
                cx,
                title,
                note,
                modal_actions()
                    .child(modal_button(
                        cx,
                        "keep-tasks",
                        keep,
                        Tone::Normal,
                        |s, _| s.tasks_view.confirm = None,
                    ))
                    .child(modal_button(
                        cx,
                        "confirm-tasks",
                        action,
                        Tone::Danger,
                        |s, _| s.confirm_task(),
                    )),
            ),
        )
    }
    fn confirm_task(&mut self) {
        match self.tasks_view.confirm.take() {
            Some(Confirm::Cancel) => {
                if self.downloading {
                    self.flag.cancel();
                    self.flag.resume();
                }
                self.queue.cancel_all();
                self.save_queue();
            }
            Some(Confirm::Clear(_)) => {
                self.queue.clear_finished();
                self.save_queue();
            }
            Some(Confirm::Downloads { id, .. }) => {
                self.send(Command::Delete(vec![id], true), "Deleting downloads…")
            }
            Some(Confirm::File(id, path)) => {
                self.send(Command::ForgetFile(id, path, true), "Deleting…")
            }
            Some(Confirm::Export { id, .. }) => {
                self.send(Command::DeleteExportedFiles(id), "Deleting…")
            }
            None => {}
        }
    }
    pub fn close_task_dialog(&mut self) -> bool {
        self.tasks_view.confirm.take().is_some() || self.tasks_view.menu.take().is_some()
    }
}

fn path_label(path: String, enabled: bool) -> Stateful<Div> {
    row()
        .id("folder")
        .gap(px(7.))
        .min_w_0()
        .py(px(4.))
        .px(px(2.))
        .when(enabled, |e| {
            e.role(Role::Button)
                .tab_index(0)
                .focus_visible(button::focus_outline)
                .cursor_pointer()
                .hover(|e| e.text_color(white()))
        })
        .when(!enabled, |e| e.text_color(rgb(MUTED)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(!enabled, |e| e.line_through())
                .child(path),
        )
        .child(icon("external-link", MUTED, 15.).flex_none())
}
pub fn active_chapters(progress: &logic::JobProgress, width: f32, limit: usize) -> Option<Div> {
    if progress.active.is_empty() {
        return None;
    }
    let columns = ((width + 8.) / 178.).floor().max(1.);
    let card_width = ((width + 8.) / columns - 8.).max(88.);
    let mut grid = row().w_full().flex_wrap().gap(px(8.)).mt(px(10.));
    for (index, chapter) in progress.active.iter().take(limit) {
        let total = chapter.pages_total;
        let done = chapter.pages_done;
        grid = grid.child(
            col()
                .id(("active", *index))
                .gap(px(5.))
                .pt(px(7.))
                .pb(px(8.))
                .px(px(10.))
                .w(px(card_width))
                .border_1()
                .border_color(rgb(THIRD))
                .rounded(px(8.))
                .bg(rgb(DARK))
                .text_size(px(11.6))
                .line_height(px(14.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(
                            div()
                                .id("chapter-name")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .tooltip({
                                    let name = chapter.name.clone();
                                    move |w, cx| Tooltip::new(name.clone()).build(w, cx)
                                })
                                .child(chapter.name.clone()),
                        )
                        .child(div().text_color(rgb(MUTED)).child(if total > 0 {
                            format!("{done}/{total}")
                        } else {
                            "starting".into()
                        })),
                )
                .child(track(ProgressFill {
                    fraction: (total > 0).then(|| done as f32 / total as f32),
                    chapter: true,
                })),
        );
    }
    let more = progress.active.len().saturating_sub(limit);
    if more > 0 {
        grid = grid.child(
            small(format!("and {more} more"))
                .w(px(card_width))
                .text_center(),
        );
    }
    Some(grid)
}
