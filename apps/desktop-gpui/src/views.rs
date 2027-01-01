use super::*;
use scene::*;
use shelf::{Tip, poster_tip};
impl Point {
    fn library(&self, width: f32, cx: &Context<Self>) -> Div {
        let content = col().gap(px(8.)).child(self.library_header(cx));
        if self.shelf.empty() {
            let enter = ease((self.time() - 0.04) / 0.38, [0.2, 0.8, 0.2, 1.]);
            let empty=col().items_center().gap_0().pt(px(70.)).pb(px(36.)).text_center()
                .relative().top(px(12.*(1.-enter))).opacity(enter)
                .child(illustrations::shelf(self.sprite_time()))
                .child(div().mt(px(8.)).mb(px(4.)).font_family(PIXEL).text_size(px(16.)).line_height(px(19.)).child("Your library is empty"))
                .child(div().max_w(px(380.)).line_height(px(21.)).text_color(rgb(0x817f7f)).child("Find a series and add it to your library. You can download its chapters now or whenever you like."))
                .child(row().id("empty-actions").mt(px(14.)).gap_0().child(find_series(cx)).child(
                    button_base(cx,"empty-import",false,|s,cx|s.file_dialog(false,false,cx))
                        .h(px(38.)).gap_2().child(illustrations::icon("file-up",INK,16.)).child("Import files")));
            return content.size_full().child(
                div()
                    .id("empty-library")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(empty),
            );
        }
        let indices = self.shelf.displayed().cloned().unwrap_or_default();
        let content = content.child(self.library_filters(cx));
        if indices.is_empty() {
            return content.child(self.empty_filter(cx));
        }
        let cols = (((width + 22.) / 212.) as usize).max(1);
        let width = (width - 22. * (cols - 1) as f32) / cols as f32;
        content.size_full().child(
            uniform_list(
                "books",
                indices.len().div_ceil(cols),
                cx.processor(move |s, range: std::ops::Range<usize>, window, cx| {
                    let files = service::files(&service::paths(), &s.settings);
                    range
                        .map(|line| {
                            let mut cards = row()
                                .items_stretch()
                                .gap(px(22.))
                                .pt(px(8.))
                                .pb(px(18.))
                                .px(px(12.));
                            for (column, &i) in indices
                                [line * cols..((line + 1) * cols).min(indices.len())]
                                .iter()
                                .enumerate()
                            {
                                if i >= s.db.series.len() {
                                    continue;
                                }
                                let slot = line * cols + column;
                                let motion = s.card(i, slot, window, cx);
                                let mut pose = s.shelf.pose(i, slot, cols);
                                pose.scale *= motion.scale;
                                let card = s.book_card(i, width, pose.scale, &motion, &files, cx);
                                let card = motion.apply(card);
                                if pose.scale == 1. && pose.x == 0. && pose.y == 0. && !pose.leaving
                                {
                                    cards = cards.child(card);
                                } else {
                                    let h = width * 337. / 238. + 138.;
                                    let offset_x =
                                        pose.x * (width + 22.) + width * (1. - pose.scale) * 0.5;
                                    let offset_y = pose.y * (h + 26.) + h * (1. - pose.scale) * 0.5;
                                    cards = cards.child(
                                        div().flex_none().w(px(width)).h(px(h)).relative().child(
                                            div()
                                                .absolute()
                                                .left(px(offset_x))
                                                .top(px(offset_y))
                                                .child(card.when(
                                                    pose.alpha < 1. || pose.leaving,
                                                    |card| {
                                                        // A single quad fades the assembled poster. Cascading
                                                        // opacity would expose the backgrounds behind text.
                                                        let pad = if s
                                                            .shelf
                                                            .selected
                                                            .contains(&s.db.series[i].id)
                                                        {
                                                            6.
                                                        } else {
                                                            0.
                                                        };
                                                        card.child(
                                                            div()
                                                                .absolute()
                                                                .inset(px(-pad))
                                                                .rounded(px(
                                                                    (25. + pad) * pose.scale
                                                                ))
                                                                .bg(rgb(BG))
                                                                .opacity(1. - pose.alpha)
                                                                .when(pose.leaving, |d| {
                                                                    d.block_mouse_except_scroll()
                                                                }),
                                                        )
                                                    },
                                                )),
                                        ),
                                    );
                                }
                            }
                            cards
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.shelf.scroll)
            .mx(px(-12.))
            .min_h_0()
            .flex_1(),
        )
    }
    fn book_card(
        &self,
        i: usize,
        width: f32,
        scale: f32,
        motion: &card::Card,
        files: &library::LibraryFiles,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let width = width * scale;
        let b = &self.db.series[i];
        let id = b.id.clone();
        let read = self.db.reading_of(&id);
        let exported = self.shelf.exported(&id).min(b.chapters.len());
        let count = b.chapters.len();
        let resume = reading_progress::read_button(b, read);
        let reading = resume.is_some();
        let action = resume
            .as_ref()
            .map_or_else(|| "Download".to_owned(), |b| b.label.clone());
        let open = id.clone();
        let height = width * 337. / 238.;
        let selected = self.shelf.selected.contains(&id);
        let counter = |icon: &'static [u8], value: String, light: bool| {
            let (bg, fg) = if light { (INK, THIRD) } else { (SUB, INK) };
            row()
                .id(if light { "exported" } else { "downloaded" })
                .tooltip(tip(if light {
                    "Chapters exported"
                } else {
                    "Chapters downloaded"
                }))
                .gap(px(6. * scale))
                .justify_center()
                .flex_1()
                .h(px(26. * scale))
                .bg(rgb(bg))
                .text_color(rgb(fg))
                .text_size(px(12. * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .when(!light, |r| {
                    r.rounded_l_full()
                        .child(svg().data(icon).size(px(10.5 * scale)).text_color(rgb(fg)))
                })
                .when(!light && exported == 0, |r| r.rounded_r_full())
                .child(value)
                .when(light, |r| {
                    r.rounded_r_full()
                        .child(svg().data(icon).size(px(10.5 * scale)).text_color(rgb(fg)))
                })
        };
        col()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || format!("poster-{i}"))
            .gap_0()
            .cursor_pointer()
            .w(px(width))
            .rounded(px(25. * scale))
            .bg(rgb(THIRD))
            .when(selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset(px(-6. * scale))
                        .border(px(3. * scale))
                        .border_color(rgb(INK))
                        .rounded(px(31. * scale)),
                )
            })
            .child(
                div()
                    .px(px(10. * scale))
                    .pt(px(9. * scale))
                    .pb(px(8. * scale))
                    .child(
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
                                    include_bytes!(
                                        "../../../crates/ui/assets/svg/export-small.svg"
                                    ),
                                    format!("{exported}/{count}"),
                                    true,
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .id("art")
                    .tooltip(poster_tip(cx, i, Tip::Open))
                    .w_full()
                    .relative()
                    .h(px(height))
                    .overflow_hidden()
                    .rounded_t(px(25. * scale))
                    .bg(rgb(SUB))
                    .child(card::Cover {
                        path: b
                            .info
                            .as_ref()
                            .filter(|info| info.has_cover)
                            .map(|_| files.cover_path(&id)),
                        ms: self.sprite_time(),
                        zoom: motion.zoom,
                        radius: 25. * scale,
                    })
                    .child(self.poster_controls(i, width, scale, motion, cx))
                    .when_some(
                        resume.as_ref().and_then(|r| r.fraction),
                        |cover, fraction| {
                            cover.child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(3. * scale))
                                    .bg(rgba(0x00000077))
                                    .child(div().h_full().w(relative(fraction)).bg(rgb(INK))),
                            )
                        },
                    ),
            )
            .child(
                col()
                    .px(px(12. * scale))
                    .pt(px(12. * scale))
                    .pb(px(14. * scale))
                    .gap(px(10. * scale))
                    .child(
                        div()
                            .id("title")
                            .tooltip(poster_tip(cx, i, Tip::Title))
                            .truncate()
                            .text_center()
                            .text_color(rgb(INK))
                            .text_size(px(18. * scale))
                            .line_height(px(21. * scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(b.title.clone()),
                    )
                    .when(resume.is_some() || !b.is_imported(), |info| {
                        info.child(
                            button_base(cx, "poster-action", true, move |s, cx| {
                                cx.stop_propagation();
                                if s.shelf.selecting() {
                                    s.shelf.toggle(&open);
                                } else if let Some(choice) = &resume {
                                    s.send(
                                        Command::Read(open.clone(), choice.chapter.clone()),
                                        "Opening…",
                                    )
                                } else {
                                    s.open_download_plan(vec![open.clone()])
                                }
                            })
                            .effect(button::Effect::Poster)
                            .aria_label(if reading {
                                format!("{} {}", action, b.title)
                            } else {
                                format!("Download chapters of {}", b.title)
                            })
                            .tooltip(poster_tip(
                                cx,
                                i,
                                if reading { Tip::Read } else { Tip::Download },
                            ))
                            .debug_selector(move || format!("poster-action-{i}"))
                            .font_weight(FontWeight::MEDIUM)
                            .h(px(38. * scale))
                            .px_1()
                            .whitespace_nowrap()
                            .text_size(px(17. * scale))
                            .text_color(rgb(THIRD))
                            .child(div().min_w_0().truncate().child(action)),
                        )
                    }),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if s.shelf.selecting() {
                    s.shelf.toggle(&id)
                } else {
                    s.select(id.clone())
                }
                cx.notify()
            }))
    }
}
impl Render for Point {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.dialogs.begin();
        let content = self
            .render_page(window, cx)
            .children(self.toast_host(window, cx))
            .children(self.import_dialog(window, cx));
        let content = if let Some(dialog) = self
            .close_dialog(cx)
            .or_else(|| self.drive_confirmation(cx))
            .or_else(|| self.update_dialog(window, cx))
        {
            div().relative().size_full().child(content).child(dialog)
        } else {
            content
        };
        self.dialogs.sync(window, cx);
        // The reading stage handles wheel notches itself so it can interpolate
        // them while preserving one-to-one touch and trackpad motion.
        #[cfg(target_os = "linux")]
        let content = content.when(
            self.page != Reader || self.ui.reader_options || self.ui.reader_chapters,
            |el| el.child(self.wheel.listener()),
        );
        content.capture_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
            let escape = e.keystroke.key == "escape";
            if s.close_prompt.is_some() {
                if escape {
                    s.close_prompt = None;
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if s.delivery.changed.is_some() {
                if escape {
                    s.delivery.changed = None;
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if s.update_open() {
                if escape {
                    s.dismiss_update();
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if s.setup.active() || matches!(s.boot, BootState::Failed(_)) {
                return;
            }
            if s.page == Export && s.picking_series() {
                if escape {
                    s.close_picker();
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if s.page == Export
                && e.keystroke.key == "escape"
                && (s.close_zoom(window, cx)
                    || s.close_drive_menu()
                    || s.close_preset_prompt()
                    || s.close_overview())
            {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if s.page == Settings
                && (s.firmware_key(&e.keystroke.key, cx.background_executor().now())
                    || e.keystroke.key == "escape" && s.close_reader_dialog(window, cx))
            {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if s.manager.showing() {
                if s.source_key(&e.keystroke.key, cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if s.review.active() {
                if s.review
                    .choice_key(&e.keystroke.key, cx.background_executor().now())
                {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if e.keystroke.key == "escape" {
                    if !s.review.dismiss_picker(cx) {
                        s.close_import();
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            if s.table_key(&e.keystroke, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if s.page == Planner && e.keystroke.key == "escape" {
                if s.download_prompt.take().is_none() {
                    s.go(Library);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if s.page == Tasks && e.keystroke.key == "escape" && s.close_task_dialog() {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if matches!(s.page, Book | Chapters)
                && s.chapter_source_key(&e.keystroke.key, cx.background_executor().now())
            {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if matches!(s.page, Book | Chapters) && e.keystroke.key == "escape" && s.shelf.dismiss()
            {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if matches!(s.page, Book | Chapters) && e.keystroke.key == "escape" {
                if s.download_prompt.take().is_none() {
                    s.back_from_series(cx);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if s.page == Library
                && s.shelf
                    .sort_key(&e.keystroke.key, cx.background_executor().now())
            {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if s.page == Library && e.keystroke.key == "escape" && s.shelf.dismiss() {
                cx.stop_propagation();
                cx.notify()
            }
            if s.page == Search
                && (s.search_sort_key(&e.keystroke.key, cx)
                    || e.keystroke.key == "escape" && s.escape_search(window, cx))
            {
                cx.stop_propagation();
            }
            if s.page == Reader {
                s.reader_key(e, window, cx);
            } else if s.search_shortcut(&e.keystroke, window) {
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
        }))
    }
}

impl Point {
    fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let size = window.viewport_size();
        let w = f32::from(size.width);
        self.library_width = w - 72.;
        let h = f32::from(size.height);
        if matches!(self.boot, BootState::Failed(_)) {
            self.sprite_timer = None;
            return self.engine_screen(cx);
        }
        if !self.setup.active()
            && !self.installed
            && matches!(self.boot, BootState::Starting { .. })
        {
            if self.settings.animations == library::Animations::Clean {
                window.request_animation_frame();
            }
            return self.engine_screen(cx);
        }
        if self.setup.active() {
            self.schedule_sprite(cx);
            return self.onboarding(w, h, window, cx);
        }
        if self.page == Library {
            self.project_library(cx);
            self.shelf.focus_menu(&self.dialogs, cx);
            self.shelf.advance(window);
        }
        self.tick(window);
        self.free_editor_images(window, cx);
        self.schedule_sprite(cx);
        self.sync_editor(window, cx);
        let idle = self.page == Search && self.finder.submitted.is_empty();
        if self.page == Search {
            self.sync_query_focus(window, cx);
            self.finder.focus(
                self.query.read(cx).focus_handle(cx).is_focused(window),
                window,
                cx,
            );
            self.search_motion(window)
        }
        if self.settings.animations == library::Animations::Clean
            && ((self.page == Tasks && self.tasks_empty())
                || (matches!(self.page, Search | Sources) && self.boot != BootState::Ready))
        {
            window.request_animation_frame();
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
        let page_changed = std::mem::take(&mut self.focus_page);
        let keep_dock = self.page != Reader && self.dock_focus.iter().any(|f| f.is_focused(window));
        if (page_changed && !keep_dock) || window.focused(cx).is_none() {
            window.focus(&self.page_focus, cx);
        }
        let mut root = div()
            .track_focus(&self.page_focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(BG))
            .font_family("Inter")
            .text_color(rgb(INK))
            .text_size(px(14.5));
        if self.page == Reader {
            return root.child(self.reader(w, h, window, cx));
        }
        if std::mem::take(&mut self.strip.owns_fullscreen) && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.strip.release(cx);
        if self.page == Book {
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
        if self.page == Export {
            self.sync_destination(window, cx);
            self.sync_preset_name(window, cx);
            self.ensure_preview(cx);
            self.sync_panels(w, h, window);
            self.sync_page_editor(w, h, window, cx);
            self.sync_zooms(window, cx);
            self.sync_conversion(window, cx);
            return root
                .child(
                    body.px_0()
                        .pt_0()
                        .pb(px(workspace::DOCK))
                        .child(self.export_view(w, h, cx)),
                )
                .child(self.dock(w, window, cx))
                .children(self.editor_overview(cx))
                .children(self.preset_prompt(cx))
                .children(self.export_picker(h, window, cx));
        }
        if self.page == Library {
            let inner = (w - 72.).min(1560.);
            let cols = (((inner + 22.) / 212.) as usize).max(1);
            let row_height = (inner + 22.) / cols as f32 - 22.;
            let n = self
                .shelf
                .indices
                .as_ref()
                .map_or(0, |v| v.len().div_ceil(cols));
            let reserve = if w <= 1100. && self.shelf.selecting() {
                150.
            } else {
                122.
            };
            let overflow = 175. + (row_height * 337. / 238. + 164.) * n as f32 + reserve > h;
            let gutter = if overflow && n > 0 { 12. } else { 0. };
            let margin = ((w - gutter - 1560.) * 0.5).max(36.);
            body = body
                .pl(px(margin))
                .pr(px(margin + gutter))
                .pb(px(reserve))
                .on_drop(cx.listener(|s, paths: &ExternalPaths, _, cx| {
                    if !s.busy && !paths.paths().is_empty() {
                        s.scan_import(paths.paths().to_vec());
                        cx.notify()
                    }
                }))
                .child(self.library(w - gutter - 2. * margin, cx));
            if gutter > 0. {
                let max = self.shelf.scroll.0.borrow().base_handle.max_offset().y;
                root = root.child(
                    div().absolute().inset_0().child(styled_scrollbar(
                        gpui_component::scroll::Scrollbar::vertical(&self.shelf.scroll)
                            .id("library-scroll")
                            .scroll_size(gpui::size(px(w), px(h) + max)),
                    )),
                );
            }
        } else if self.page == Planner {
            body = body
                .p_0()
                .gap_0()
                .child(self.planner_page(w, h, window, cx));
        } else if self.page == Tasks {
            body = body.p_0().gap_0().child(self.tasks(w, h, window, cx));
        } else if matches!(self.page, Book | Chapters) {
            self.sync_table(window, cx);
            if self.series.loading() && self.settings.animations == library::Animations::Clean {
                window.request_animation_frame();
            }
            let gutter = if self.series_scroll(h) { 12. } else { 0. };
            let margin = (0.5 * (w - gutter - 1560.)).max(36.);
            let content = body
                .h_auto()
                .pl(px(margin))
                .pr(px(margin + gutter))
                .pb(px(140.))
                .child(self.series_view(w, h, window, cx));
            body = div()
                .size_full()
                .relative()
                .child(
                    div()
                        .id("series-page")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.series.outer)
                        .child(content),
                )
                .child(
                    div().absolute().inset_0().child(styled_scrollbar(
                        gpui_component::scroll::Scrollbar::vertical(&self.series.outer)
                            .id("series-scroll"),
                    )),
                );
        } else if self.page == Search && self.boot != BootState::Ready {
            body = body.child(self.engine_starting());
        } else if self.page == Search {
            let gutter = if self.results_scroll(w, h) { 12. } else { 0. };
            let inner = (w - 72. - gutter).min(1560.);
            let pad = (w - gutter - inner) * 0.5;
            body = body
                .gap_0()
                .pl(px(pad))
                .pr(px(pad + gutter))
                .pb_0()
                .child(self.search_bar(idle, w, h, window, cx));
            if !idle {
                body = body.child(self.results_grid(inner, window, cx));
            }
        } else {
            body = body.p_0().gap_0().child(self.settings_view(h, window, cx));
        }
        root.child(body)
            .when(self.page == Search && self.results_scroll(w, h), |r| {
                r.child(self.results_scrollbar(window.viewport_size()))
            })
            .child(self.dock(w, window, cx))
            .when(self.page == Search, |r| {
                r.children(self.search_panel(window, cx))
            })
            .when(
                matches!(self.page, Book | Chapters) && !self.picked.is_empty(),
                |root| root.child(self.selection_bar(w, window, cx)),
            )
            .when(self.page == Planner, |r| {
                r.child(self.planner_actions(w, cx))
            })
            .children(self.reader_prompt(cx))
            .when(self.page == Library, |root| {
                root.children(self.selected_bar(w, cx))
            })
            .children(self.shelf_dialog(cx))
            .children(self.task_dialog(cx))
            .children(self.folder_dialog(cx))
            .children(self.delete_chapter_dialog(cx))
            .children(self.source_dialog(window, cx))
    }
}
