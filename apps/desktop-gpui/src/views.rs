use super::*;
use scene::*;
fn panel() -> Div {
    col().p_5().rounded(px(25.)).bg(rgb(SUB))
}
fn wrap() -> Div {
    row().flex_wrap()
}
impl Point {
    fn library(&self, export: bool, cx: &Context<Self>) -> Div {
        let content = col().gap(px(8.)).child(self.library_header(export, cx));
        if self.db.series.is_empty() {
            let ms = if self.settings.animations == library::Animations::Clean {
                self.started.elapsed().as_millis() as u64
            } else {
                0
            };
            return content.size_full().child(div().id("empty-library").flex_1().min_h_0().overflow_y_scroll().child(col().min_h_full().items_center().justify_center().text_center()
                .child(illustrations::shelf(ms))
                .child(label("Your library is empty"))
                .child(div().max_w(px(500.)).text_color(rgb(0x817f7f)).child("Find a series and add it to your library. You can download its chapters now or whenever you like."))
                .child(row().id("empty-actions").child(button(cx,"Find a series",true,|s,_|s.go(Search))).child(button(cx,"Import files",false,|s,cx|s.file_dialog(false,false,cx))))));
        }
        let indices = self.shelf.indices.clone().unwrap_or_default();
        let content = content.child(self.library_filters(cx));
        if indices.is_empty() {
            return content.child("No matching books");
        }
        let cols = (((self.library_width + 22.) / 212.) as usize).max(1);
        let width = (self.library_width - 22. * (cols - 1) as f32) / cols as f32;
        content.size_full().child(
            uniform_list(
                "books",
                indices.len().div_ceil(cols),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let files = service::files(&service::paths(), &s.settings);
                    range
                        .map(|line| {
                            let mut cards = row().gap(px(22.)).pt(px(8.)).pb(px(18.));
                            for (column, &i) in indices
                                [line * cols..((line + 1) * cols).min(indices.len())]
                                .iter()
                                .enumerate()
                            {
                                if i >= s.db.series.len() {
                                    continue;
                                }
                                let card = s.book_card(i, width, &files, export, cx);
                                cards =
                                    cards.child(s.card_motion(i, line * cols + column, card, cx));
                            }
                            cards
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.shelf.scroll)
            .flex_1(),
        )
    }
    fn book_card(
        &self,
        i: usize,
        width: f32,
        files: &library::LibraryFiles,
        export: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let b = &self.db.series[i];
        let id = b.id.clone();
        let read = self.db.reading_of(&id);
        let exported = self.shelf.exported(&id).min(b.chapters.len());
        let count = b.chapters.len();
        let resume = reading_progress::read_button(b, read);
        let action = if export {
            "Export".to_owned()
        } else {
            resume
                .as_ref()
                .map_or_else(|| "Download".to_owned(), |b| b.label.clone())
        };
        let open = id.clone();
        let height = width * 337. / 238.;
        let zoom = self.cover_zoom(i);
        let counter = |icon: &'static [u8], value: String, light: bool| {
            let (bg, fg) = if light { (INK, THIRD) } else { (SUB, INK) };
            row()
                .gap(px(6.))
                .justify_center()
                .flex_1()
                .h(px(26.))
                .bg(rgb(bg))
                .text_color(rgb(fg))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(svg().data(icon).size(px(13.)).text_color(rgb(fg)))
                .child(value)
        };
        col()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || format!("poster-{i}"))
            .gap_0()
            .cursor_pointer()
            .w(px(width))
            .rounded(px(25.))
            .overflow_hidden()
            .bg(rgb(THIRD))
            .child(
                div().px(px(10.)).pt(px(9.)).pb(px(8.)).child(
                    row()
                        .gap_0()
                        .rounded_full()
                        .overflow_hidden()
                        .child(counter(
                            include_bytes!("../../../crates/ui/assets/svg/download-small.svg"),
                            format!("{count}/{}", b.chapter_total.unwrap_or(count).max(count)),
                            false,
                        ))
                        .when(exported > 0, |r| {
                            r.child(counter(
                                include_bytes!("../../../crates/ui/assets/svg/export-small.svg"),
                                format!("{exported}/{count}"),
                                true,
                            ))
                        }),
                ),
            )
            .child(
                div()
                    .w_full()
                    .relative()
                    .h(px(height))
                    .overflow_hidden()
                    .bg(rgb(SUB))
                    .child(
                        img(files.cover_path(&id))
                            .absolute()
                            .left(px(width * (1. - zoom) / 2.))
                            .top(px(height * (1. - zoom) / 2.))
                            .w(px(width * zoom))
                            .h(px(height * zoom))
                            .object_fit(ObjectFit::Cover),
                    )
                    .when(!export, |el| el.child(self.poster_controls(i, cx)))
                    .when_some(
                        resume.as_ref().and_then(|r| r.fraction),
                        |cover, fraction| {
                            cover.child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(3.))
                                    .bg(rgba(0x00000077))
                                    .child(div().h_full().w(relative(fraction)).bg(rgb(INK))),
                            )
                        },
                    ),
            )
            .child(
                col()
                    .p_3()
                    .gap_2()
                    .child(
                        div()
                            .truncate()
                            .text_center()
                            .text_color(rgb(INK))
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(b.title.clone()),
                    )
                    .child(
                        button(cx, action, true, move |s, cx| {
                            cx.stop_propagation();
                            if export {
                                s.add_series(open.clone());
                            } else if let Some(choice) = &resume {
                                s.send(
                                    Command::Read(open.clone(), choice.chapter.clone()),
                                    "Opening…",
                                )
                            } else {
                                s.library_chapters(&open)
                            }
                        })
                        .occlude()
                        .h(px(35.))
                        .px_1()
                        .truncate()
                        .whitespace_nowrap()
                        .text_size(px(17.))
                        .text_color(rgb(THIRD)),
                    ),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if export {
                    s.add_series(id.clone())
                } else if !s.shelf.selected.is_empty() {
                    s.shelf.toggle(&id)
                } else {
                    s.select(id.clone())
                }
                cx.notify()
            }))
    }
    pub fn sources_view(&self, cx: &Context<Self>) -> Div {
        let mut v = col().child(label("Sources")).child(
            wrap()
                .child(button(cx, "Back to Search", false, |s, _| s.go(Search)))
                .child(button(
                    cx,
                    if self.installed {
                        "Refresh sources"
                    } else {
                        "Install engine and load sources"
                    },
                    true,
                    |s, _| s.send(Command::Sources(None), "Loading sources…"),
                )),
        );
        if self.offers.is_empty() {
            v=v.child(panel().child(label(if self.installed{"Choose your sources"}else{"Install the catalog engine"})).child("MangaPoint uses Suwayomi to search and download chapters. Initial setup downloads the engine (about 340 MB) and adds the Keiyoushi extension store. You choose which extensions to install. You can also read and convert local books without installing anything.").child(wrap().child(button(cx,"Choose your reader",false,|s,_|{s.ui.section=0;s.go(Settings)})).child(button(cx,"Open Library",false,|s,_|s.go(Library)))))
        }
        if !self.offers.is_empty() {
            v = v.child(self.source_choices(false, 0., cx));
        }
        v
    }
    fn tasks(&self, cx: &Context<Self>) -> Div {
        let mut v = col()
            .child(label("Tasks"))
            .child("Downloads and exports, running and finished.")
            .child(
                div()
                    .mt_5()
                    .font_family(PIXEL)
                    .text_color(white())
                    .text_size(px(19.))
                    .child("Downloads"),
            );
        if !self.busy && !self.queue.is_empty() {
            v = v.child(button(cx, "Resume downloads", true, |s, _| s.start_next()));
        }
        for (i, (title, requests)) in self.queue.iter().enumerate() {
            let locked = usize::from(self.downloading);
            v = v.child(
                row()
                    .id(("queued", i))
                    .child(format!("{} · {} remaining", title, requests.len()))
                    .when(i > locked, |r| {
                        r.child(button(cx, "Move up", false, move |s, _| {
                            s.queue.swap(i, i - 1);
                            s.save_queue()
                        }))
                    })
                    .when(i >= locked, |r| {
                        r.child(button(cx, "Remove", false, move |s, _| {
                            s.queue.remove(i);
                            s.save_queue()
                        }))
                    }),
            );
        }
        if self.downloading {
            v = v.child(
                row()
                    .child(button(
                        cx,
                        if self.flag.is_paused() {
                            "Resume"
                        } else {
                            "Pause"
                        },
                        false,
                        |s, _| {
                            if s.flag.is_paused() {
                                s.flag.resume()
                            } else {
                                s.flag.pause()
                            }
                        },
                    ))
                    .child(button(cx, "Cancel", false, |s, _| {
                        s.flag.cancel();
                        s.flag.resume();
                        s.status = "Cancelling…".into()
                    })),
            );
        } else if self.busy && self.cancellable {
            v = v.child(
                row()
                    .child(div().flex_1().truncate().child(self.status.clone()))
                    .child(button(cx, "Cancel", false, |s, _| {
                        s.flag.cancel();
                        s.status = "Cancelling…".into()
                    })),
            );
        } else if !self.busy
            && self.history.is_empty()
            && self.queue.is_empty()
            && self.exports.records.is_empty()
        {
            v = v.child("No tasks yet")
        }
        if !self.exports.records.is_empty() {
            v = v.child(label("Exports"));
            for rec in self.exports.records.iter().rev().take(30) {
                let details = format!(
                    "{} · {} · {} · {}",
                    rec.format.to_uppercase(),
                    quantity(rec.chapters, "chapter"),
                    quantity(rec.pages, "page"),
                    rec.target
                );
                v = v.child(
                    col()
                        .gap_1()
                        .py_2()
                        .child(div().text_color(rgb(LIGHT)).child(rec.title.clone()))
                        .child(div().text_sm().child(details)),
                );
            }
        }
        if !self.history.is_empty() {
            v = v.child(
                div()
                    .mt_5()
                    .font_family(PIXEL)
                    .text_color(white())
                    .text_size(px(19.))
                    .child("Recent activity"),
            )
        }
        for entry in &self.history {
            v = v.child(panel().child(entry.clone()))
        }
        v
    }
}
impl Render for Point {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let w = f32::from(size.width);
        self.library_width = w - 72.;
        let h = f32::from(size.height);
        if self.setup.active() {
            self.schedule_sprite(cx);
            return self.onboarding(w, h, window, cx);
        }
        self.tick(window);
        self.schedule_sprite(cx);
        self.sync_editor(window, cx);
        let idle = self.page == Search && self.finder.submitted.is_empty();
        if self.page == Search {
            self.search_motion(window)
        }
        if idle && self.time() < 1.2 {
            window.request_animation_frame();
            if let Some(times) = &mut self.frames {
                times.push(Instant::now())
            }
        } else if let Some(times) = self.frames.take()
            && times.len() > 1
        {
            let mut gaps: Vec<_> = times
                .windows(2)
                .map(|t| (t[1] - t[0]).as_secs_f64() * 1000.)
                .collect();
            gaps.sort_by(f64::total_cmp);
            eprintln!(
                "Search entrance · {} render intervals over {:.2}s, median {:.2} ms, p95 {:.2} ms",
                gaps.len(),
                (times[times.len() - 1] - times[0]).as_secs_f64(),
                gaps[gaps.len() / 2],
                gaps[gaps.len() * 95 / 100]
            );
        }
        let mut root = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(BG))
            .font_family("Inter")
            .text_color(rgb(INK))
            .text_size(px(14.5))
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                if matches!(s.page, Book | Chapters) && e.keystroke.key == "escape" {
                    s.back_from_series();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if s.page == Library && e.keystroke.key == "escape" && s.shelf.dismiss() {
                    cx.stop_propagation();
                    cx.notify()
                }
                if s.page == Search && e.keystroke.key == "escape" && s.escape_search(cx) {
                    cx.stop_propagation();
                }
                if s.page != Reader {
                    return;
                }
                s.reader_key(e, window, cx);
            }));
        if self.page == Reader {
            if std::mem::take(&mut self.focus_reader_on_entry) {
                window.focus(&self.reader_focus, cx);
            }
            return root
                .track_focus(&self.reader_focus)
                .child(self.reader(w, h, window, cx));
        }
        self.strip.release(cx);
        if self.page == Library || (self.page == Export && self.plan.adding) || self.page == Book {
            self.project_library(cx);
        }
        if idle
            || (self.page == Search
                && self
                    .motion
                    .results
                    .is_some_and(|at| at.elapsed().as_secs_f32() < 0.8)
                && self.settings.animations == library::Animations::Clean)
        {
            root = root.child(self.scenery(w, h))
        }
        let exit = self.motion.exit();
        let enter = ease(self.time() / 0.42, [0.2, 0.8, 0.2, 1.]);
        let mut body = col()
            .relative()
            .top(px(14. * (1. - enter) + exit * 10.))
            .opacity(enter * (1. - exit))
            .size_full()
            .px(px(36.))
            .pt(px(28.))
            .pb(px(96.));
        let notices = (!self.status.is_empty()
            && !(self.page == Tasks && self.busy && self.cancellable))
            .then(|| {
                row()
                    .absolute()
                    .bottom(px(92.))
                    .right(px(24.))
                    .max_w(px((w - 48.).min(570.)))
                    .rounded_xl()
                    .shadow_lg()
                    .bg(rgb(THIRD))
                    .px_4()
                    .py_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_color(rgb(LIGHT))
                            .child(self.status.clone()),
                    )
                    .child(button(cx, "Dismiss", false, |s, _| s.status.clear()))
            });
        if self.page == Export && !self.plan.adding {
            self.sync_destination(window, cx);
            self.ensure_preview(cx);
            return root
                .child(
                    body.px_0()
                        .pt_0()
                        .pb(px(83.))
                        .child(self.export_view(w, h, cx)),
                )
                .child(self.dock(w, cx))
                .children(notices);
        }
        if self.page == Library || self.page == Export {
            body = body
                .on_drop(cx.listener(|s, paths: &ExternalPaths, _, cx| {
                    if !s.busy && !paths.paths().is_empty() {
                        s.send(Command::Import(paths.paths().to_vec()), "Scanning files…");
                        cx.notify()
                    }
                }))
                .child(self.library(self.page == Export, cx));
        } else if matches!(self.page, Book | Chapters) {
            self.sync_table(window, cx);
            body = body.child(self.series_view(w, h, cx));
        } else if self.page == Search {
            body = body.child(self.search_bar(idle, w, h, cx));
            if !idle {
                body = body.child(self.results_grid(w, cx));
            }
        } else {
            let content = match self.page {
                Library => self.library(false, cx),

                Tasks => self.tasks(cx),
                Sources => self.settings_view(cx),
                Settings => self.settings_view(cx),

                _ => unreachable!(),
            };
            body = body.child(
                div()
                    .id(SharedString::from(format!("{:?}", self.page)))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            );
        }
        root.child(body)
            .child(self.dock(w, cx))
            .children(self.reader_prompt(cx))
            .children(notices)
            .when(
                self.page == Library && !self.shelf.selected.is_empty(),
                |root| root.child(self.selected_bar(cx)),
            )
            .children(self.shelf_dialog(cx))
    }
}
