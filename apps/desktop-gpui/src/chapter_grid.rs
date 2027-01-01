//! A borrowed view of one chapter table. Both the series workspace and each
//! planner entry use the same virtual rows, column widths and sort controls.
use super::*;

pub struct ChapterGrid<'a> {
    pub app: &'a Point,
    pub slot: Option<usize>,
    pub cursor: Option<usize>,
    pub book: &'a str,
    pub shown: &'a [usize],
    pub picked: &'a BTreeSet<usize>,
    pub locked: &'a [bool],
    pub sort: (SortKey, bool),
    pub saved: &'a HashMap<String, usize>,
    pub merged: &'a [search::MergedChapter],
    pub chapters: &'a [ChapterRequest],
    pub chapter_sources: &'a [library::SavedSource],
    pub scroll: &'a UniformListScrollHandle,
}

fn tabular_numbers() -> FontFeatures {
    static FEATURES: std::sync::LazyLock<FontFeatures> =
        std::sync::LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

fn selector(slot: Option<usize>, name: impl Into<String>) -> String {
    let name = name.into();
    match slot {
        Some(i) => format!("plan-{i}-{name}"),
        None => name,
    }
}

impl Point {
    pub(super) fn workspace_grid(&self) -> ChapterGrid<'_> {
        ChapterGrid {
            app: self,
            slot: None,
            cursor: self.series.cursor,
            book: &self.book,
            shown: &self.series.shown,
            picked: &self.picked,
            locked: &[],
            sort: self.series.sort,
            saved: &self.series.saved,
            merged: &self.series.merged,
            chapters: &self.chapters,
            chapter_sources: &self.chapter_sources,
            scroll: &self.series.scroll,
        }
    }
}

pub(super) fn keyboard_outline() -> Div {
    div()
        .absolute()
        .inset_0()
        .bottom(px(-1.))
        .border_2()
        .border_color(rgb(INK))
        .debug_selector(|| "chapter-cursor".into())
}

impl Point {
    /// Navigate the projected order, including rows beyond the virtual
    /// viewport. An input owns its editing keys until it is blurred.
    pub fn table_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.page, Chapters | Book | Planner)
            || !matches!(
                key.key.as_str(),
                "down" | "up" | "home" | "end" | "space" | "escape"
            )
            || self.download_prompt.is_some()
            || self.series.picker.is_some()
            || !self.series.delete.is_empty()
            || self.series.local.editor.is_some()
            || key.modifiers.control
            || key.modifiers.platform
            || key.modifiers.alt
        {
            return false;
        }
        let contexts = window.context_stack();
        if contexts.iter().any(|v| v.contains("Modal")) {
            return false;
        }
        if contexts.iter().any(|v| v.contains("Input")) {
            if key.key == "escape" {
                window.focus(&self.page_focus, cx);
                return true;
            }
            return false;
        }
        if key.key == "escape" {
            return false;
        }
        if self.page == Planner {
            return self.planner.table_key(&key.key);
        }
        let local = self.db.find(&self.book).filter(|b| b.is_imported());
        let count = if let Some(b) = local {
            b.chapters.len()
        } else if self.series.has_grid() {
            self.series.shown.len()
        } else {
            self.series.offline.as_ref().map_or(0, |d| d.rows.len())
        };
        if count == 0 {
            return false;
        }
        let last = count - 1;
        let current = self.series.cursor.filter(|&row| row < count);
        let row = match key.key.as_str() {
            "home" => 0,
            "end" => last,
            "down" => current.map_or(0, |i| (i + 1).min(last)),
            "up" => current.map_or(last, |i| i.saturating_sub(1)),
            "space"
                if let Some(row) = current
                    && local.is_none()
                    && self.series.has_grid() =>
            {
                self.toggle_chapter(row, false);
                return true;
            }
            _ => return false,
        };
        self.series.cursor = Some(row);
        self.series
            .scroll
            .scroll_to_item(row, ScrollStrategy::Nearest);
        // A wrapped description or small window can put the table itself
        // beneath the fixed action bar. Reveal the table before its row.
        let offset = self.series.outer.offset();
        let top = px(self.series.table_top) + offset.y;
        let limit = window.viewport_size().height - px(96. + 222.);
        if top > limit || top < px(0.) {
            self.series.outer.set_offset(point(
                offset.x,
                offset.y + top.clamp(px(0.), limit.max(px(0.))) - top,
            ));
        }
        true
    }
}

impl Point {
    fn empty_chapters(&self, slot: Option<usize>, filter: &str) -> Stateful<Div> {
        col()
            .id("chapters-empty")
            .debug_selector(move || selector(slot, "chapters-empty"))
            .flex_1()
            .overflow_y_scroll()
            .items_center()
            .text_center()
            .gap_0()
            .px_2()
            .py(px(18.))
            .child(illustrations::resting_on(self.sprite_time(), DARK).mb_2())
            .child(
                div()
                    .font_family(PIXEL)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(15.95))
                    .line_height(px(20.))
                    .mb_1()
                    .child("No chapters match"),
            )
            .child(
                div()
                    .max_w(px(380.))
                    .line_height(px(18.))
                    .text_color(rgb(0x817f7f))
                    .child(format!("Nothing matches “{filter}”. Try fewer words.")),
            )
    }
}
impl ChapterGrid<'_> {
    pub fn natural_height(rows: usize) -> f32 {
        if rows == 0 {
            247.
        } else {
            (36. + 42. * rows as f32).max(220.)
        }
    }
    pub fn render(
        self,
        compact: bool,
        height: f32,
        filter: &Entity<InputState>,
        cx: &Context<Point>,
    ) -> Div {
        let slot = self.slot;
        let rows = self.shown.len();
        let content_height = 36. + 42. * rows as f32;
        let overflow = content_height > height;
        let list = uniform_list(
            "chapter-list",
            rows,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                let grid = match slot {
                    Some(slot) => s.planner.grid(slot, s),
                    None => Some(s.workspace_grid()),
                };
                let Some(grid) = grid else {
                    return Vec::new();
                };
                range
                    .take_while(|i| *i < grid.shown.len())
                    .map(|i| grid.chapter_row(i, compact, cx))
                    .collect()
            }),
        )
        .track_scroll(self.scroll)
        .w_full()
        .flex_1();
        col()
            .relative()
            .debug_selector(move || selector(slot, "chapter-table"))
            .gap_0()
            .flex_none()
            .h(px(height + 2.))
            .rounded(px(13.))
            .bg(rgb(DARK))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(THIRD))
            .when(overflow, |t| t.pr(px(12.)))
            .child(
                self.table_head(compact, cx)
                    .rounded_tl(px(12.))
                    .when(!overflow, |r| r.rounded_tr(px(12.))),
            )
            .when_else(
                rows == 0,
                |t| t.child(self.app.empty_chapters(slot, &filter.read(cx).value())),
                |t| t.child(list),
            )
            .when(overflow, |t| {
                t.child(
                    div().absolute().inset_0().child(styled_scrollbar(
                        gpui_component::scroll::Scrollbar::vertical(self.scroll)
                            .id("chapter-scroll")
                            .scroll_size(size(px(0.), px(content_height))),
                    )),
                )
            })
    }
    fn status_width(&self, compact: bool) -> f32 {
        if compact {
            145.
        } else if self.slot.is_some() || self.saved.is_empty() || self.shown.is_empty() {
            130.
        } else if self
            .app
            .db
            .reading_of(self.book)
            .is_some_and(|p| p.chapters.values().any(|c| c.read))
        {
            236.
        } else {
            190.
        }
    }
    fn table_head(&self, compact: bool, cx: &Context<Point>) -> Stateful<Div> {
        let slot = self.slot;
        let mut available = self
            .shown
            .iter()
            .filter(|&&i| !self.locked.get(i).copied().unwrap_or(false))
            .peekable();
        let all = available.peek().is_some() && available.all(|i| self.picked.contains(i));
        let mut head = row()
            .id("chapter-head")
            .debug_selector(move || selector(slot, "chapter-head"))
            .h(px(36.))
            .border_b_1()
            .border_color(rgb(THIRD))
            .flex_none()
            .px_3()
            .gap_0()
            .bg(rgb(SUB))
            .text_color(rgb(0x817f7f))
            .text_size(px(11.89))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .id("check-all")
                    .debug_selector(move || selector(slot, "check-all"))
                    .cursor_pointer()
                    .w(px(44.))
                    .pl(px(2.))
                    .child(
                        checkbox(all)
                            .when(!all, |c| c.border_color(rgb(0x615753)).bg(rgb(0x2d2d2d)))
                            .when(self.shown.is_empty(), |c| c.opacity(0.45)),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(slot) = slot {
                            s.planner.set_visible(slot, !all);
                        } else {
                            for &i in &s.series.shown {
                                if all {
                                    s.picked.remove(&i);
                                } else {
                                    s.picked.insert(i);
                                }
                            }
                        }
                        cx.notify()
                    })),
            );
        for (name, key, width) in [
            ("No.", Some(SortKey::Number), 84.),
            ("Title", Some(SortKey::Name), 0.),
            ("Status", None, self.status_width(compact)),
            ("Size", None, 90.),
            ("Sources", Some(SortKey::Sources), 210.),
            ("Updated", Some(SortKey::Date), 94.),
        ] {
            if compact && matches!(name, "Sources" | "Size") {
                continue;
            }
            let mut cell = row()
                .id(name)
                .gap(px(5.))
                .when(name == "Size", |c| c.justify_end().pr(px(24.)))
                .child(name)
                .map(|r| {
                    if width > 0. {
                        r.w(px(width)).flex_none()
                    } else {
                        r.flex_1().min_w_0()
                    }
                });
            if let Some(key) = key {
                let current = self.sort;
                let glyph = if current.0 != key {
                    "chevrons-up-down"
                } else if current.1 {
                    "chevron-down"
                } else {
                    "chevron-up"
                };
                cell = cell
                    .debug_selector(move || selector(slot, format!("sort-{name}")))
                    .cursor_pointer()
                    .hover(|r| r.text_color(rgb(INK)))
                    .child(icon(
                        glyph,
                        if current.0 == key { INK } else { 0x817f7f },
                        13.,
                    ))
                    .when(current.0 == key, |el| el.text_color(rgb(INK)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(slot) = slot {
                            s.planner.sort(slot, next_sort(current, key), cx);
                        } else {
                            s.series.sort = next_sort(current, key);
                            s.sort_chapters(cx);
                        }
                        cx.notify()
                    }))
            }
            head = head.child(cell)
        }
        head
    }
    fn chapter_row(&self, row_index: usize, compact: bool, cx: &Context<Point>) -> Stateful<Div> {
        let i = self.shown[row_index];
        let c = &self.merged[i];
        let slot = self.slot;
        let locked = self.locked.get(i).copied().unwrap_or(false);
        let saved = self.chapters[i].key.as_deref().and_then(|key| {
            let n = *self.saved.get(key)?;
            self.app
                .db
                .find(self.book)?
                .chapters
                .get(n)
                .filter(|c| c.key == key)
        });
        let checked = self.picked.contains(&i);
        let mut status = row().w(px(self.status_width(compact))).flex_none().gap_0();
        let mut bytes = String::new();
        let chip = |text: String, fg| {
            div()
                .rounded_full()
                .px_2()
                .py(px(1.))
                .text_size(px(11.31))
                .line_height(px(14.))
                .bg(rgb(THIRD))
                .text_color(rgb(fg))
                .child(text)
        };
        if let Some(local) = saved {
            bytes = human_bytes(local.bytes);
            if slot.is_some() {
                status = status.child(chip("Downloaded".into(), 0x7fd18b));
            } else {
                let key = local.key.clone();
                let read = self
                    .app
                    .db
                    .reading_of(self.book)
                    .and_then(|p| p.chapters.get(&key))
                    .is_some_and(|c| c.read);
                let from = self
                    .chapter_sources
                    .iter()
                    .find(|s| s.source_id == local.source_id)
                    .map(|s| s.source_name.as_str())
                    .or_else(|| {
                        self.app
                            .db
                            .find(self.book)?
                            .info
                            .as_ref()?
                            .source_name(&local.source_id)
                    });
                let tip = from.map_or_else(
                    || "Downloaded".to_owned(),
                    |name| format!("Downloaded from {name}"),
                );
                status = status
                    .when(!compact, |r| {
                        r.child(
                            chip("Downloaded".into(), 0x7fd18b)
                                .id(("source-used", i))
                                .tooltip(move |w, cx| {
                                    gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                                }),
                        )
                    })
                    .when(read, |r| r.child(chip("Read".into(), INK)))
                    .child(
                        button_base(cx, format!("read-{i}"), false, move |s, cx| {
                            cx.stop_propagation();
                            s.send(Command::Read(s.book.clone(), key.clone()), "Opening…")
                        })
                        .debug_selector(move || selector(slot, format!("read-{i}")))
                        .ml(px(8.))
                        .h(px(28.))
                        .px(px(9.))
                        .gap_2()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(11.89))
                        .child(icon("book-open", INK, 14.))
                        .child("Read"),
                    );
            }
        } else if let Some(state) = self.chapters[i].key.as_ref().and_then(|key| match slot {
            None => self.app.current_download(&self.app.series.queue, key),
            Some(_) => self.app.queue.chapter_state(self.book, key),
        }) {
            status = status.child(match state {
                _ if slot.is_some() => chip("Queued".into(), INK),
                queue::QueuedChapter::Failed => chip("Couldn't download".into(), 0xf08585),
                queue::QueuedChapter::Waiting => chip("Queued".into(), INK),
                queue::QueuedChapter::Downloading {
                    pages_done,
                    pages_total,
                } => chip(
                    if pages_total > 0 {
                        format!("{pages_done} / {pages_total} pages")
                    } else {
                        "Starting…".into()
                    },
                    DARK,
                )
                .bg(rgb(INK))
                .font_weight(FontWeight::SEMIBOLD),
            })
        }
        let names = c
            .options
            .iter()
            .filter_map(|o| self.chapter_sources.get(o.member))
            .filter(|s| !s.source_name.is_empty())
            .collect::<Vec<_>>();
        let tag = |name: String, used: bool| {
            div()
                .flex_none()
                .rounded_full()
                .px(px(9.))
                .py(px(2.))
                .border_1()
                .line_height(px(14.))
                .text_size(px(11.31))
                .text_color(rgb(if used { 0x7fd18b } else { 0x817f7f }))
                .border_color(if used {
                    rgba(0x7fd18b73)
                } else {
                    rgb(0x5a4739)
                })
                .child(name)
        };
        let sources = row()
            .gap(px(6.))
            .w(px(210.))
            .pr(px(24.))
            .flex_none()
            .overflow_hidden()
            .children(names.iter().take(3).map(|s| {
                tag(
                    s.source_name.clone(),
                    slot.is_none() && saved.is_some_and(|ch| ch.source_id == s.source_id),
                )
            }))
            .when(names.len() > 3, |r| {
                r.child(tag(format!("+{}", names.len() - 3), false))
            })
            .id(("chapter-sources", i))
            .when(!names.is_empty(), |r| {
                let tip = names
                    .iter()
                    .map(|s| s.source_name.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                r.tooltip(move |w, cx| {
                    gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                })
            });
        let name = c.name.clone();
        row()
            .id(("chapter-row", i))
            .relative()
            .when(self.cursor == Some(row_index) && !locked, |v| {
                v.child(keyboard_outline())
            })
            .w_full()
            .debug_selector(move || selector(slot, format!("chapter-row-{i}")))
            .h(px(42.))
            .px_3()
            .gap_0()
            .when(!locked, |el| el.cursor_pointer().hover(|r| r.bg(rgb(SUB))))
            .when(locked, |el| el.opacity(0.6))
            .border_b_1()
            .border_color(rgb(if !locked && self.cursor == Some(row_index) {
                INK
            } else {
                THIRD
            }))
            .when(checked, |r| r.bg(rgb(SUB)))
            .child(
                div().w(px(44.)).pl(px(2.)).flex_none().child(
                    checkbox(checked)
                        .when(!checked, |c| {
                            c.border_color(rgb(0x43403e)).bg(rgb(0x2d2d2d))
                        })
                        .when(locked, |c| c.opacity(0.45)),
                ),
            )
            .child(
                div()
                    .w(px(84.))
                    .font_features(tabular_numbers())
                    .flex_none()
                    .truncate()
                    .child(c.number.map(format_number).unwrap_or_else(|| "–".into())),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .pr_3()
                    .truncate()
                    .id(("chapter-name", i))
                    .tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(name.clone()).build(w, cx)
                    })
                    .child(c.name.clone()),
            )
            .child(status)
            .when(!compact, |r| {
                r.child(
                    div()
                        .w(px(90.))
                        .font_features(tabular_numbers())
                        .text_color(rgb(0x817f7f))
                        .pr(px(24.))
                        .text_right()
                        .flex_none()
                        .child(bytes),
                )
                .child(sources)
            })
            .child(
                div()
                    .w(px(94.))
                    .font_features(tabular_numbers())
                    .flex_none()
                    .whitespace_nowrap()
                    .child(format_date(latest_upload(c))),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                if let Some(slot) = slot {
                    s.planner.toggle(slot, i);
                } else {
                    s.toggle_chapter(row_index, e.modifiers().shift);
                }
                cx.notify()
            }))
    }
}
