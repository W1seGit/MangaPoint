use super::*;
use scene::*;

impl Point {
    pub fn reader_prefs(&self) -> library::ReaderPrefs {
        let mut prefs = self
            .db
            .reading_of(&self.book)
            .map(|r| r.prefs)
            .unwrap_or_default();
        prefs.zoom = Some((self.zoom * 100.).round() as u16);
        prefs.direction = Some(if self.rtl {
            library::PageDirection::RightToLeft
        } else {
            library::PageDirection::LeftToRight
        });
        prefs
    }
    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = z.clamp(0.5, 4.);
        self.remember();
    }
    pub fn jump(&mut self, index: usize) {
        if index < self.pages.len() {
            self.index = index;
            self.remember()
        }
    }
    pub fn reader(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let Some(path) = self.pages.get(self.index) else {
            return col().child(button(cx, "Library", true, |s, _| s.go(Library)));
        };
        let title = self
            .db
            .find(&self.book)
            .and_then(|b| b.chapter(&self.chapter))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| self.chapter.clone());
        let width = w * self.zoom;
        let height = h * self.zoom;
        let page = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
            .id("turn-page")
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                if s.ui.reader_options || s.ui.reader_chapters {
                    s.ui.reader_options = false;
                    s.ui.reader_chapters = false
                } else {
                    let x = f32::from(e.position().x) / w;
                    if (0.3..=0.7).contains(&x) {
                        if !s.settings.reader_bars_always {
                            s.ui.hidden ^= true
                        }
                    } else {
                        s.turn(if (x < 0.3) ^ s.rtl { -1 } else { 1 })
                    }
                }
                cx.notify()
            }));
        let mut root = div().relative().size_full().bg(black()).child(
            div()
                .id(("reader", self.index))
                .size_full()
                .overflow_scroll()
                .child(
                    div()
                        .w(px(width.max(w)))
                        .h(px(height.max(h)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(page),
                ),
        );
        if self.ui.hidden && !self.settings.reader_bars_always {
            return root;
        }
        let header = row()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .p_3()
            .bg(rgba(0x000000a0))
            .child(button(cx, "‹  Book", false, |s, _| s.go(Book)))
            .child(button(cx, "Chapters", self.ui.reader_chapters, |s, _| {
                s.ui.reader_chapters ^= true;
                s.ui.reader_options = false
            }))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_center()
                    .text_color(rgb(LIGHT))
                    .child(title),
            )
            .when(!self.settings.reader_bars_always, |r| {
                r.child(button(cx, "Hide", false, |s, _| {
                    s.ui.hidden = true;
                    s.ui.reader_options = false;
                    s.ui.reader_chapters = false
                }))
            })
            .child(button(cx, "Settings", self.ui.reader_options, |s, _| {
                s.ui.reader_options ^= true;
                s.ui.reader_chapters = false
            }));
        let bottom = row()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .justify_center()
            .p_3()
            .bg(rgba(0x000000a0))
            .child(button(cx, "Previous", false, |s, _| s.turn(-1)))
            .child(format!("{} / {}", self.index + 1, self.pages.len()))
            .child(button(cx, "Next", false, |s, _| s.turn(1)));
        root = root.child(header).child(bottom);
        if self.ui.reader_options {
            root = root.child(
                col()
                    .absolute()
                    .top(px(64.))
                    .right(px(12.))
                    .rounded_2xl()
                    .bg(rgb(DARK))
                    .p_5()
                    .child(label("Reading"))
                    .child(
                        row()
                            .child(button(cx, "Left to right", !self.rtl, |s, _| {
                                s.rtl = false;
                                s.remember()
                            }))
                            .child(button(cx, "Right to left", self.rtl, |s, _| {
                                s.rtl = true;
                                s.remember()
                            })),
                    )
                    .child(
                        row()
                            .child(button(cx, "−", false, |s, _| s.set_zoom(s.zoom - 0.25)))
                            .child(button(
                                cx,
                                format!("{}%", (self.zoom * 100.) as u16),
                                false,
                                |s, _| s.set_zoom(1.),
                            ))
                            .child(button(cx, "+", false, |s, _| s.set_zoom(s.zoom + 0.25))),
                    )
                    .child("F for full screen · H to hide controls")
                    .child("Click the center to toggle controls"),
            );
        }
        if self.ui.reader_chapters
            && let Some(book) = self.db.find(&self.book)
        {
            root = root.child(
                col()
                    .absolute()
                    .top(px(64.))
                    .left(px(12.))
                    .bottom(px(64.))
                    .w(px(315.))
                    .p_3()
                    .bg(rgb(DARK))
                    .rounded_2xl()
                    .child(label("Chapters"))
                    .child(
                        uniform_list(
                            "reader-chapters",
                            book.chapters.len(),
                            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                                let Some(book) = s.db.find(&s.book) else {
                                    return vec![];
                                };
                                range
                                    .filter_map(|i| {
                                        let chapter = book.chapters.get(i)?;
                                        let key = chapter.key.clone();
                                        Some(
                                            div()
                                                .id(("select-chapter", i))
                                                .cursor_pointer()
                                                .truncate()
                                                .h(px(38.))
                                                .p_2()
                                                .rounded_lg()
                                                .when(key == s.chapter, |el| {
                                                    el.bg(rgb(THIRD)).text_color(rgb(LIGHT))
                                                })
                                                .hover(|el| el.bg(rgb(SUB)))
                                                .child(chapter.name.clone())
                                                .on_click(cx.listener(move |s, _, _, cx| {
                                                    s.send(
                                                        Command::Read(
                                                            s.book.clone(),
                                                            key.clone(),
                                                            0,
                                                        ),
                                                        "Opening…",
                                                    );
                                                    cx.notify()
                                                })),
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .flex_1(),
                    ),
            );
        }
        if !self.status.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(70.))
                    .left(px(24.))
                    .p_2()
                    .bg(rgb(DARK))
                    .child(self.status.clone()),
            )
        }
        root
    }
}
