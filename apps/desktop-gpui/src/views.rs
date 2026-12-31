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
        let content = col().child(
            wrap()
                .child(label(if export { "Add series" } else { "Library" }))
                .when(export, |el| {
                    el.child(button(cx, "Back to export", false, |s, _| {
                        s.plan.adding = false
                    }))
                })
                .child(div().flex_1())
                .child(button(cx, "Import files", true, |s, cx| {
                    s.file_dialog(false, false, cx)
                }))
                .child(button(cx, "Import folder", false, |s, cx| {
                    s.file_dialog(true, false, cx)
                })),
        );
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
        let term = self.filter.read(cx).value().to_lowercase();
        let mut indices: Vec<_> = self
            .db
            .series
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                let matches = match self.shelf {
                    1 => !b.is_imported() && !b.chapters.is_empty(),
                    2 => b.is_imported(),
                    3 => self.db.reading_of(&b.id).is_some(),
                    _ => true,
                };
                matches && (term.is_empty() || b.title.to_lowercase().contains(&term))
            })
            .map(|(i, _)| i)
            .collect();
        if self.alphabetical {
            indices.sort_by_cached_key(|i| self.db.series[*i].title.to_lowercase())
        } else {
            indices.sort_by_key(|i| std::cmp::Reverse(self.db.series[*i].added_at))
        }
        let mut filters = wrap().gap(px(10.)).mb(px(14.));
        for (i, name) in ["All", "Downloaded", "Imported", "Reading"]
            .into_iter()
            .enumerate()
        {
            filters = filters.child(button(cx, name, self.shelf == i as u8, move |s, _| {
                s.shelf = i as u8
            }));
        }
        filters = filters
            .child(div().flex_1())
            .child(
                div()
                    .w(px(240.))
                    .child(Input::new(&self.filter).cleanable(true)),
            )
            .child(button(
                cx,
                if self.alphabetical {
                    "A–Z"
                } else {
                    "Recently added"
                },
                false,
                |s, _| s.alphabetical ^= true,
            ));
        let content = content
            .child(format!(
                "{} · {:.1} MB on disk",
                quantity(self.db.series.len(), "book"),
                self.db.total_bytes() as f64 / 1048576.
            ))
            .child(filters);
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
        let progress = read.map_or(0, |p| p.chapters.values().filter(|c| c.read).count());
        let key = read
            .and_then(|r| r.chapter.clone())
            .or_else(|| b.chapters.first().map(|c| c.key.clone()));
        let page = read.map_or(0, |p| p.page);
        let action = if export {
            "Export"
        } else if read.is_some() {
            "Continue"
        } else {
            "Read"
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
                            b.chapters.len().to_string(),
                            false,
                        ))
                        .child(counter(
                            include_bytes!("../../../crates/ui/assets/svg/reading.svg"),
                            format!("{progress}/{}", b.chapters.len()),
                            true,
                        )),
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
                            } else if let Some(key) = &key {
                                s.send(Command::Read(open.clone(), key.clone(), page), "Opening…")
                            }
                        })
                        .h(px(35.))
                        .text_size(px(17.))
                        .text_color(rgb(THIRD)),
                    ),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if export {
                    s.add_series(id.clone())
                } else {
                    s.select(id.clone())
                }
                cx.notify()
            }))
    }
    fn book_view(&self, cx: &Context<Self>) -> Div {
        let Some(book) = self.db.find(&self.book) else {
            return self.library(false, cx);
        };
        let mut view =
            col()
                .gap_5()
                .child(row().child(button(cx, "‹  Library", false, |s, _| s.go(Library))));
        let cover = service::files(&service::paths(), &self.settings).cover_path(&book.id);
        let rise = |delay: f32| ease((self.time() - delay) / 0.4, [0.2, 0.8, 0.2, 1.]);
        let mut details = col()
            .relative()
            .top(px(12. * (1. - rise(0.135))))
            .opacity(rise(0.135))
            .flex_1()
            .min_w_0()
            .child(label(book.title.clone()).truncate());
        if let Some(info) = &book.info {
            let credits = [&info.author, &info.artist, &info.status]
                .into_iter()
                .filter(|v| !v.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" · ");
            if !credits.is_empty() {
                details = details.child(credits);
            }
            if !info.genres.is_empty() {
                let mut tags = wrap().gap_1();
                for genre in &info.genres {
                    tags = tags.child(
                        div()
                            .rounded_full()
                            .px_2()
                            .text_xs()
                            .bg(rgb(THIRD))
                            .child(genre.clone()),
                    );
                }
                details = details.child(tags);
            }
            if !info.description.is_empty() {
                details = details.child(div().line_clamp(4).child(info.description.clone()));
            }
        }
        details = details.child(format!(
            "{} · {} · {:.1} MB",
            quantity(book.chapters.len(), "chapter"),
            quantity(book.page_count(), "page"),
            book.chapters.iter().map(|c| c.bytes).sum::<u64>() as f64 / 1048576.
        ));
        let progress = self.db.reading_of(&self.book);
        let resume = progress
            .and_then(|p| p.chapter.clone())
            .or_else(|| book.chapters.first().map(|c| c.key.clone()));
        let page = progress.map_or(0, |p| p.page);
        details = details.child(
            wrap()
                .when_some(resume, |el, key| {
                    el.child(button(
                        cx,
                        if progress.is_some() {
                            "Continue reading"
                        } else {
                            "Read"
                        },
                        true,
                        move |s, _| {
                            s.send(Command::Read(s.book.clone(), key.clone(), page), "Opening…")
                        },
                    ))
                })
                .child(button(cx, "Export book", false, |s, _| {
                    s.export_only(s.book.clone());
                }))
                .child(button(
                    cx,
                    if self.confirm {
                        "Confirm permanent deletion"
                    } else {
                        "Delete book"
                    },
                    false,
                    |s, _| {
                        if s.confirm {
                            s.go(Library);
                            s.send(Command::Delete(s.book.clone()), "Deleting…")
                        } else {
                            s.confirm = true
                        }
                    },
                ))
                .when(self.confirm, |r| {
                    r.child(button(cx, "Keep book", false, |s, _| s.confirm = false))
                }),
        );
        view = view.child(
            row()
                .items_start()
                .gap_6()
                .child(
                    div()
                        .flex_none()
                        .relative()
                        .top(px(12. * (1. - rise(0.06))))
                        .opacity(rise(0.06))
                        .w(px(200.))
                        .h(px(300.))
                        .rounded(px(24.))
                        .overflow_hidden()
                        .bg(rgb(SUB))
                        .child(img(cover).size_full().object_fit(ObjectFit::Cover)),
                )
                .child(details),
        );
        let mut table = col()
            .gap_0()
            .rounded_xl()
            .overflow_hidden()
            .bg(rgb(DARK))
            .child(
                row()
                    .bg(rgb(SUB))
                    .px_4()
                    .py_2()
                    .child(div().w(px(50.)).child("No."))
                    .child(div().flex_1().child("Title"))
                    .child(div().w(px(96.)).child("Progress"))
                    .child(div().w(px(90.)).child("Size"))
                    .child(div().w(px(90.)).child("Pages")),
            );
        for (i, c) in book.chapters.iter().enumerate() {
            let key = c.key.clone();
            let reading = progress.and_then(|p| p.chapters.get(&key));
            let state = if reading.is_some_and(|r| r.read) {
                "Read"
            } else if reading.is_some() {
                "Reading"
            } else {
                "Unread"
            };
            table = table.child(
                row()
                    .id(("chapter", i))
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(SUB))
                    .cursor_pointer()
                    .hover(|e| e.bg(rgb(THIRD)))
                    .child(
                        div().w(px(50.)).truncate().child(
                            c.number
                                .map_or_else(|| (i + 1).to_string(), |n| n.to_string()),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(LIGHT))
                            .child(c.name.clone()),
                    )
                    .child(div().w(px(96.)).child(state))
                    .child(
                        div()
                            .w(px(90.))
                            .child(format!("{:.1} MB", c.bytes as f64 / 1048576.)),
                    )
                    .child(div().w(px(90.)).child(quantity(c.pages, "page")))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.send(Command::Read(s.book.clone(), key.clone(), 0), "Opening…");
                        cx.notify()
                    })),
            );
        }
        view.child(
            table
                .relative()
                .top(px(12. * (1. - rise(0.245))))
                .opacity(rise(0.245)),
        )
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
    fn chapters_view(&self, cx: &Context<Self>) -> Div {
        col()
            .child(label(self.title.clone()))
            .child(
                row()
                    .child(div().flex_1().child(Input::new(&self.range)))
                    .child(button(cx, "Select range", false, |s, cx| {
                        let nums = s.chapters.iter().map(|c| c.number).collect::<Vec<_>>();
                        match chapter_rules::select_by_text(&s.range.read(cx).value(), &nums) {
                            Ok(indices) => {
                                s.picked = indices.into_iter().collect();
                                s.status.clear()
                            }
                            Err(msg) => s.status = msg,
                        }
                    })),
            )
            .child(
                wrap()
                    .child(button(cx, "Back", false, |s, _| s.go(Search)))
                    .child(button(cx, "Select all", false, |s, _| {
                        s.picked = (0..s.chapters.len()).collect()
                    }))
                    .child(button(cx, "Clear", false, |s, _| s.picked.clear()))
                    .child(button(
                        cx,
                        format!("Download ({})", self.picked.len()),
                        true,
                        |s, _| {
                            if s.picked.is_empty() {
                                return;
                            }
                            let requests =
                                s.picked.iter().map(|&i| s.chapters[i].clone()).collect();
                            s.go(Tasks);
                            s.queue.push((s.title.clone(), requests));
                            s.picked.clear();
                            s.save_queue();
                            s.start_next()
                        },
                    )),
            )
    }
    fn chapters_list(&self, cx: &Context<Self>) -> UniformList {
        uniform_list(
            "chapters",
            self.chapters.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let c = &s.chapters[i];
                        row()
                            .id(("pick", i))
                            .cursor_pointer()
                            .h(px(46.))
                            .px_3()
                            .rounded_xl()
                            .hover(|el| el.bg(rgb(THIRD)))
                            .child(if s.picked.contains(&i) { "✓" } else { "○" })
                            .child(div().flex_1().truncate().child(c.name.clone()))
                            .child(format!("{} sources", c.options.len()))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if !s.picked.insert(i) {
                                    s.picked.remove(&i);
                                }
                                cx.notify()
                            }))
                    })
                    .collect()
            }),
        )
        .flex_1()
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
        let idle = self.page == Search && self.hits.is_empty();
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
                if s.page != Reader {
                    return;
                }
                let direction = if s.rtl { -1 } else { 1 };
                match e.keystroke.key.as_str() {
                    "left" => s.turn(-direction),
                    "right" => s.turn(direction),
                    "escape" if s.ui.reader_options || s.ui.reader_chapters => {
                        s.ui.reader_options = false;
                        s.ui.reader_chapters = false;
                    }
                    "escape" => s.go(Book),
                    "home" => s.jump(0),
                    "end" => s.jump(s.pages.len().saturating_sub(1)),
                    "up" | "pageup" => s.turn(-1),
                    "down" | "pagedown" => s.turn(1),
                    "h" => s.ui.hidden ^= true,
                    "0" => s.set_zoom(1.),
                    "-" => s.set_zoom(s.zoom - 0.25),
                    "=" | "+" => s.set_zoom(s.zoom + 0.25),
                    "space" => s.turn(1),
                    "f" => window.toggle_fullscreen(),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }));
        if self.page == Reader {
            if std::mem::take(&mut self.focus_reader_on_entry) {
                window.focus(&self.reader_focus, cx);
            }
            return root
                .track_focus(&self.reader_focus)
                .child(self.reader(w, h, cx));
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
            body = body.child(self.library(self.page == Export, cx));
        } else if self.page == Chapters {
            body = body
                .child(self.chapters_view(cx))
                .child(self.chapters_list(cx));
        } else if self.page == Search {
            body = body.child(self.search_bar(idle, w, h, cx));
            if !idle {
                let columns = (((w - 72.) / 212.) as usize).max(1);
                let width = (w - 72.) / columns as f32 - 12.;
                body = body.child(
                    uniform_list(
                        "results",
                        self.hits.len().div_ceil(columns),
                        cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|line| {
                                    let mut cards = row().gap(px(12.)).pb_4();
                                    for i in
                                        line * columns..((line + 1) * columns).min(s.hits.len())
                                    {
                                        let hit = &s.hits[i];
                                        let mut picture = div()
                                            .bg(rgb(THIRD))
                                            .w_full()
                                            .h(px(width * 1.28))
                                            .overflow_hidden();
                                        if let Some(url) =
                                            hit.members.iter().find_map(|m| m.thumbnail.as_ref())
                                        {
                                            if !s.covers.contains_key(url) {
                                                if s.covers.len() >= 96
                                                    && let Some(old) =
                                                        s.covers.keys().next().cloned()
                                                    && let Some(Some(data)) = s.covers.remove(&old)
                                                {
                                                    ImageSource::from(data).remove_asset(cx);
                                                }
                                                s.covers.insert(url.clone(), None);
                                                let _ = s.tx.try_send((
                                                    Command::Cover(url.clone()),
                                                    CancelFlag::new(),
                                                ));
                                            }
                                            if let Some(Some(image)) = s.covers.get(url) {
                                                picture = picture.child(
                                                    img(image.clone())
                                                        .size_full()
                                                        .object_fit(ObjectFit::Cover),
                                                );
                                            }
                                        }
                                        cards = cards.child(
                                            s.card_motion(
                                                i,
                                                i,
                                                col()
                                                    .id(("result", i))
                                                    .gap_0()
                                                    .w(px(width))
                                                    .cursor_pointer()
                                                    .rounded(px(25.))
                                                    .overflow_hidden()
                                                    .bg(rgb(SUB))
                                                    .hover(|el| el.bg(rgb(THIRD)))
                                                    .child(picture)
                                                    .child(
                                                        col()
                                                            .p_3()
                                                            .gap_1()
                                                            .child(
                                                                div()
                                                                    .truncate()
                                                                    .text_color(rgb(LIGHT))
                                                                    .child(hit.title.clone()),
                                                            )
                                                            .child(quantity(
                                                                hit.members.len(),
                                                                "source",
                                                            )),
                                                    )
                                                    .on_click(cx.listener(move |s, _, _, cx| {
                                                        if let Some(hit) = s.hits.get(i) {
                                                            s.send(
                                                                Command::Chapters(hit.clone()),
                                                                "Loading chapters…",
                                                            );
                                                            cx.notify()
                                                        }
                                                    })),
                                                cx,
                                            ),
                                        );
                                    }
                                    cards
                                })
                                .collect()
                        }),
                    )
                    .flex_1(),
                );
            }
        } else {
            let content = match self.page {
                Library => self.library(false, cx),
                Book => self.book_view(cx),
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
    }
}
