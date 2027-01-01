//! Search controls and popovers. The scroll area is inside the panel. Its
//! position follows the sort button even when the search header moves.
use super::*;
use gpui_component::scroll::Scrollbar;

const MUTED: u32 = 0x817f7f;
const EDGE: u32 = 0x5a4739;

#[derive(IntoElement)]
struct Chevron {
    up: bool,
    color: u32,
}

impl RenderOnce for Chevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = animate_value(
            "toggle-chevron",
            f32::from(self.up),
            0.2,
            [0.25, 0.1, 0.25, 1.],
            window,
            cx,
        );
        icon("chevron-down", self.color, 12.)
            .flex_none()
            .with_transformation(Transformation::rotate(radians(t * std::f32::consts::PI)))
    }
}

fn pill(
    cx: &Context<Point>,
    name: &'static str,
    selected: bool,
    apply: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Button {
    button(cx, name, selected, apply)
        .effect(Effect::Pill(selected))
        .h(px(25.))
        .px(px(14.))
        .text_size(px(12.325))
        .line_height(px(15.))
        .when(selected, |v| v.font_weight(FontWeight::SEMIBOLD))
}

impl Point {
    fn open_search_menu(
        &mut self,
        menu: Menu,
        keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = self.finder.menu;
        if prev.is_some() {
            self.close_search_menu(cx);
        }
        if prev != Some(menu) {
            match menu {
                Menu::Sort => {
                    let i = SearchSort::ALL
                        .iter()
                        .position(|v| *v == self.finder.sort)
                        .unwrap_or(0);
                    self.finder.sort_cursor = select::Cursor::new(i);
                }
                Menu::Sources => self.finder.find.update(cx, |f, cx| f.set_value("", w, cx)),
                Menu::Filters => {}
            }
            self.finder.panel_scroll = ScrollHandle::new();
            self.finder.focus_ring = keyboard.then_some(menu);
            w.focus(&self.finder.menu_focus[menu as usize], cx);
            self.finder.set(|f| f.menu = Some(menu));
        }
        cx.notify();
    }

    pub(super) fn menu_button(
        &self,
        id: &'static str,
        text: String,
        menu: Menu,
        reveal: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let source = menu == Menu::Sources;
        let enabled = !source || !self.finder.sources.is_empty();
        let color = if source { INK } else { MUTED };
        let active = self.finder.menu == Some(menu);
        let title = match menu {
            Menu::Sort => "How the results are ordered",
            Menu::Sources => "Choose which sources to search",
            Menu::Filters => "Narrow the results by type, explicit content and genre",
        };
        row()
            .id(id)
            .debug_selector(move || id.into())
            .flex_none()
            .rounded(px(13.))
            .h(px(29.))
            .gap(px(7.))
            .bg(rgb(if source { 0x2a211d } else { THIRD }))
            .text_color(rgb(color))
            .text_size(px(14.))
            .line_height(px(17.))
            .overflow_hidden()
            .whitespace_nowrap()
            .when(menu == Menu::Sort && active, |b| {
                b.bg(rgb(0x52413a)).text_color(rgb(INK))
            })
            .when(self.finder.focus_ring == Some(menu), |v| {
                v.shadow(vec![BoxShadow {
                    color: rgb(0x3584e4).into(),
                    spread_radius: px(2.),
                    inset: false,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                }])
            })
            .opacity(reveal * if enabled { 1. } else { 0.45 })
            .max_w(px(240. * reveal))
            .px(px(12. * reveal))
            .mr(px(-14. * (1. - reveal)))
            .child(text)
            .child(Chevron {
                up: active && menu != Menu::Sort,
                color,
            })
            .when(enabled, |el| {
                el.cursor_pointer()
                    .track_focus(&self.finder.menu_focus[menu as usize])
                    .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(title).build(w, cx))
                    .hover(move |v| {
                        if source {
                            v.bg(rgb(0x362b26)).text_color(white())
                        } else {
                            v.bg(rgb(0x52413a)).text_color(rgb(INK))
                        }
                    })
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.open_search_menu(menu, false, w, cx)),
                    )
                    .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "space" | "enter" | "down") {
                            s.open_search_menu(menu, true, w, cx);
                            cx.stop_propagation();
                        }
                    }))
            })
    }

    fn panel_done(&mut self, cx: &mut Context<Self>) {
        self.focus_page = true;
        self.finder.focus_ring = None;
        self.close_search_menu(cx);
    }

    pub(crate) fn search_panel(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let menu = self.finder.menu?;
        if menu == Menu::Sort {
            return None;
        }
        let anchor = self.finder.menu_anchor.get();
        let viewport = window.viewport_size();
        let width = px(480.).min(viewport.width * 0.92);
        let available = (viewport.height - anchor.y - px(16.)).max(px(160.));
        let top = anchor.y.min(viewport.height - px(16.) - available);
        let left = anchor.x.min(viewport.width - width - px(16.));
        let filters = menu == Menu::Filters;
        let (content, key, done) = if filters {
            (
                self.filter_menu(available, cx),
                "filters-panel",
                "filters-done",
            )
        } else {
            (
                self.source_menu(available, cx),
                "sources-panel",
                "sources-done",
            )
        };
        let footer = row()
            .justify_end()
            .flex_none()
            .mt(px(10.))
            .pt(px(10.))
            .border_t_1()
            .border_color(rgb(THIRD))
            .child(
                button_base(cx, done, true, Self::panel_done)
                    .debug_selector(move || done.into())
                    .h(px(34.))
                    .px(px(16.))
                    .text_size(px(13.05))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Done"),
            );
        let popup = col()
            .gap_0()
            .id("search-menu")
            .debug_selector(|| "search-menu".into())
            .occlude()
            .absolute()
            .left(left)
            .w(width)
            .max_h(available)
            .bg(rgb(SUB))
            .border_1()
            .border_color(rgb(EDGE))
            .rounded(px(16.))
            .p(px(14.))
            .shadow(vec![BoxShadow {
                inset: false,
                color: rgba(0x000000bf).into(),
                offset: point(px(0.), px(18.)),
                blur_radius: px(25.),
                spread_radius: px(0.),
            }])
            .child(content)
            .child(footer);
        let duration = if self.settings.animations == library::Animations::Clean {
            180
        } else {
            70
        };
        let opening = Animation::new(std::time::Duration::from_millis(duration))
            .with_easing(|t| ease(t, [0., 0., 0.58, 1.]));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("dismiss-search-menu")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(|s, _, _, cx| s.panel_done(cx))),
                )
                .child(popup.with_animation(key, opening, move |el, t| {
                    el.opacity(t).top(top - px(6. * (1. - t)))
                })),
        )
    }

    fn search_panel_body(
        &self,
        content: Div,
        limit: Pixels,
        id: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let scroll = &self.finder.panel_scroll;
        let gutter = scroll.max_offset().y > px(0.);
        let measure = scroll.clone();
        let view = cx.weak_entity();
        col()
            .relative()
            .min_h_0()
            .gap_0()
            .max_h(limit.max(px(16.)))
            .on_children_prepainted(move |_, window, cx| {
                if (measure.max_offset().y > px(0.)) != gutter {
                    let view = view.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .child(
                content
                    .min_h_0()
                    .pr(px(if gutter { 14. } else { 2. }))
                    .id(id)
                    .overflow_y_scroll()
                    .track_scroll(scroll),
            )
            .when(gutter, |v| {
                v.child(div().absolute().inset_0().child(styled_scrollbar(
                    Scrollbar::vertical(scroll).id("search-panel-scroll"),
                )))
            })
    }

    fn filter_menu(&self, available: Pixels, cx: &Context<Self>) -> Div {
        let f = &self.finder.filters;
        let mut menu = col().gap(px(14.));
        for (i, title) in ["TYPE", "EXPLICIT CONTENT", "GENRES"]
            .into_iter()
            .enumerate()
        {
            let clear = match i {
                0 => !f.types.is_empty(),
                1 => f.explicit != ExplicitFilter::Show,
                _ => !f.genres.is_empty(),
            };
            let header = row()
                .justify_between()
                .flex_none()
                .h(px(14.))
                .child(
                    row()
                        .text_color(rgb(MUTED))
                        .gap(px(0.77))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(11.02))
                        .line_height(px(14.))
                        .children(title.chars().map(|c| c.to_string())),
                )
                .child(
                    div()
                        .id(("clear", i))
                        .debug_selector(move || format!("filter-clear-{i}"))
                        .px(px(2.))
                        .text_color(rgb(MUTED))
                        .text_size(px(11.6))
                        .line_height(px(14.))
                        .child("Clear")
                        .when_else(
                            clear,
                            |v| {
                                v.cursor_pointer()
                                    .hover(|v| v.text_color(rgb(INK)))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        let filters = &mut s.finder.filters;
                                        match i {
                                            0 => filters.types.clear(),
                                            1 => filters.explicit = ExplicitFilter::Show,
                                            _ => filters.genres.clear(),
                                        }
                                        s.finder.reorder();
                                        cx.notify();
                                    }))
                            },
                            |v| v.opacity(0.3),
                        ),
                );
            let mut options = row().flex_wrap().gap(px(6.)).flex_none();
            if i == 1 {
                for (value, name) in [
                    (ExplicitFilter::Show, "Show"),
                    (ExplicitFilter::Hide, "Hide"),
                    (ExplicitFilter::Only, "Only"),
                ] {
                    options = options.child(
                        pill(cx, name, f.explicit == value, move |s, _| {
                            s.finder.filters.explicit = value;
                            s.finder.reorder();
                        })
                        .debug_selector(move || format!("filter-{name}")),
                    );
                }
            } else {
                let (words, selected) = if i == 0 {
                    (&SERIES_TYPES[..], &f.types)
                } else {
                    (&COMMON_GENRES[..], &f.genres)
                };
                for word in std::iter::once("All").chain(words.iter().copied()) {
                    let on = if word == "All" {
                        selected.is_empty()
                    } else {
                        selected.iter().any(|w| w.eq_ignore_ascii_case(word))
                    };
                    options = options.child(
                        pill(cx, word, on, move |s, _| {
                            let filters = &mut s.finder.filters;
                            let list = if i == 0 {
                                &mut filters.types
                            } else {
                                &mut filters.genres
                            };
                            if word == "All" {
                                list.clear()
                            } else {
                                toggle(list, word)
                            }
                            s.finder.reorder()
                        })
                        .debug_selector(move || {
                            if word == "All" {
                                format!("filter-all-{i}")
                            } else {
                                format!("filter-{word}")
                            }
                        }),
                    );
                }
            }
            menu = menu.child(
                col()
                    .id(("filter-group", i))
                    .gap(px(7.))
                    .flex_none()
                    .child(header)
                    .child(options),
            );
        }
        self.search_panel_body(menu, available - px(85.), "filter-options", cx)
    }

    fn source_menu(&self, available: Pixels, cx: &Context<Self>) -> Div {
        use library::Verdict;
        let f = &self.finder;
        let query = f.find.read(cx).value().trim().to_lowercase();
        let mut quick = row().gap(px(6.)).flex_none();
        for (i, name) in ["All", "None", "Tested OK"].into_iter().enumerate() {
            quick = quick.child(
                pill(cx, name, false, move |s, _| {
                    s.settings.search_excluded_sources = s
                        .finder
                        .sources
                        .iter()
                        .filter(|source| {
                            i == 1
                                || (i == 2
                                    && !s
                                        .finder
                                        .health
                                        .latest(&source.id)
                                        .is_some_and(|v| v.verdict == Verdict::Pass))
                        })
                        .map(|source| source.id.clone())
                        .collect();
                    s.save_settings();
                    s.finder.changed = true;
                })
                .debug_selector(move || format!("source-{i}"))
                .when(i == 2, |v| {
                    v.tooltip(|w, cx| {
                        gpui_component::tooltip::Tooltip::new(
                            "Only the sources whose last test passed",
                        )
                        .build(w, cx)
                    })
                }),
            );
        }

        let input = row()
            .h(px(35.))
            .gap_0()
            .px(px(14.))
            .flex_none()
            .rounded(px(13.))
            .bg(rgb(SUB))
            .debug_selector(|| "source-input".into())
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&f.find)
                        .aria_label("Find a source or a language")
                        .appearance(false)
                        .focus_bordered(false)
                        .text_size(px(14.5))
                        .text_color(rgb(INK))
                        .p_0(),
                ),
            )
            .when(!f.find.read(cx).value().is_empty(), |v| {
                v.child(
                    clear_search("clear-source-filter").on_click(cx.listener(|s, _, w, cx| {
                        s.finder.find.update(cx, |f, cx| {
                            f.set_value("", w, cx);
                            f.focus(w, cx);
                        })
                    })),
                )
            });
        let mut list = col().gap(px(2.));
        let mut count = 0;
        for (i, source) in f.sources.iter().enumerate() {
            if !query.is_empty()
                && !source.name.to_lowercase().contains(&query)
                && !source.lang.to_lowercase().contains(&query)
            {
                continue;
            }
            let id = source.id.clone();
            let included = !self.settings.search_excluded_sources.contains(&id);
            let verdict = f.health.latest(&id).map(|t| match t.verdict {
                Verdict::Pass => ("works", 0x7fd18b),
                Verdict::NeedsBrowser | Verdict::NeedsFlareSolverr => ("needs help", 0xe3b341),
                Verdict::Failed => ("not working", 0xf08585),
            });
            let tag = |text: &'static str, color: u32| {
                div()
                    .flex_none()
                    .text_size(px(11.31))
                    .line_height(px(16.))
                    .px(px(8.))
                    .text_color(rgb(color))
                    .rounded_full()
                    .bg(rgb(THIRD))
                    .child(text)
            };
            list = list.child(
                row()
                    .id(("source", i))
                    .debug_selector(move || format!("source-row-{i}"))
                    .cursor_pointer()
                    .gap(px(10.))
                    .px(px(10.))
                    .h(px(41.))
                    .flex_none()
                    .rounded(px(10.))
                    .hover(|r| r.bg(rgb(THIRD)))
                    .child(checkbox(included).size(px(17.)).mx(px(2.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(source.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.47))
                            .text_color(rgb(MUTED))
                            .child(source.lang.clone()),
                    )
                    .when(source.is_nsfw, |v| v.child(tag("18+", 0xe3b341)))
                    .when_some(verdict, |v, (text, color)| v.child(tag(text, color)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        toggle(&mut s.settings.search_excluded_sources, &id);
                        s.save_settings();
                        s.finder.changed = true;
                        cx.notify();
                    })),
            );
            count += 1;
        }
        if count == 0 {
            list = list.child(
                div()
                    .p(px(8.))
                    .text_size(px(12.47))
                    .line_height(px(18.))
                    .text_color(rgb(MUTED))
                    .child("No source matches that."),
            );
        }
        col()
            .gap(px(10.))
            .min_h_0()
            .child(quick)
            .child(input)
            .child(self.search_panel_body(list, available - px(165.), "installed-list", cx))
    }
}
