//! Add sources. The store query and visibility filters are local to this dialog.
use super::*;

impl Manager {
    fn selected_language(&self) -> usize {
        self.languages
            .iter()
            .position(|v| v == &self.language)
            .map_or(0, |i| i + 1)
    }
    fn select_language(&mut self, i: usize, cx: &App) {
        self.language = if i == 0 {
            String::new()
        } else {
            self.languages[i - 1].clone()
        };
        self.choosing = None;
        self.filter(cx);
    }
    pub(super) fn language_key(&mut self, key: &str, cx: &App) -> bool {
        let Some(i) = self.choosing else { return false };
        let last = self.languages.len();
        let next = match key {
            "up" => i.saturating_sub(1),
            "down" => (i + 1).min(last),
            "home" => 0,
            "end" => last,
            "enter" | "space" => {
                self.select_language(i, cx);
                return true;
            }
            "escape" => {
                self.choosing = None;
                return true;
            }
            _ => return false,
        };
        self.choosing = Some(next);
        self.menu.scroll_to_item(next);
        true
    }

    fn language_select(&self, cx: &Context<Point>) -> Div {
        let label = |i: usize| {
            if i == 0 {
                "All languages".into()
            } else {
                extensions::lang_name(&self.languages[i - 1])
            }
        };
        let caret=svg().size(px(10.)).text_color(white()).data(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 3H10L5 8Z" fill="white"/></svg>"#.as_slice());
        let trigger = row()
            .id("store-language")
            .debug_selector(|| "store-language".into())
            .h(px(29.))
            .w(px(170.))
            .pl(px(8.))
            .pr(px(6.))
            .gap(px(4.))
            .bg(rgb(0x333333))
            .border_1()
            .border_color(rgb(0x625853))
            .rounded(px(5.))
            .justify_between()
            .cursor_pointer()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(label(self.selected_language())),
            )
            .child(caret)
            .on_click(cx.listener(|s, _, _, cx| {
                let m = &mut s.manager;
                m.choosing = m.choosing.is_none().then(|| m.selected_language());
                if let Some(i) = m.choosing {
                    m.menu.scroll_to_item(i);
                }
                s.focus_page = true;
                cx.notify();
            }));
        let view = col().gap_0().relative().child(trigger);
        let Some(selected) = self.choosing else {
            return view;
        };
        let mut list = col()
            .gap_0()
            .id("language-options")
            .w(px(174.))
            .max_h(px(302.))
            .overflow_y_scroll()
            .track_scroll(&self.menu)
            .bg(white())
            .border_1()
            .border_color(rgb(0xaaaaaa))
            .occlude()
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.manager.choosing = None;
                cx.stop_propagation();
                cx.notify();
            }));
        for i in 0..=self.languages.len() {
            let lang = if i == 0 {
                "any".to_owned()
            } else {
                self.languages[i - 1].clone()
            };
            list = list.child(
                row()
                    .id(("language", i))
                    .debug_selector(move || format!("language-{lang}"))
                    .flex_none()
                    .h(px(25.))
                    .px(px(4.))
                    .text_size(px(14.5))
                    .line_height(px(18.))
                    .when(i == selected, |el| el.bg(rgb(0x3584e4)).text_color(white()))
                    .when(i != selected, |el| el.text_color(black()))
                    .child(div().min_w_0().truncate().child(label(i)))
                    .on_hover(cx.listener(move |s, v, _, cx| {
                        if *v && s.manager.choosing.is_some() && s.manager.choosing != Some(i) {
                            s.manager.choosing = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.manager.select_language(i, cx);
                        cx.notify();
                    })),
            );
        }
        view.child(reader_menu(list, 0.))
    }
}

fn install(
    cx: &Context<Point>,
    selector: String,
    primary: bool,
    run: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    button_base(cx, "install", primary, run)
        .debug_selector(move || selector.clone())
        .px(px(16.))
        .gap(px(8.))
        .text_size(px(13.05))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .child(icon("download", if primary { DARK } else { INK }, 14.))
        .child("Install")
}

impl Point {
    pub(super) fn recommended_view(&self, w: f32, cx: &Context<Self>) -> Div {
        let m = &self.manager;
        let mut body = col().gap(px(12.)).child(small(
            "Tested by MangaPoint. These are the ones we know work.",
        ));
        if !m.ready {
            return body;
        }
        let missing = sources::DEFAULTS
            .iter()
            .filter(|d| {
                !m.installed
                    .iter()
                    .any(|item| item.default.is_some_and(|x| x.id == d.id))
            })
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return body.child(empty_message(
                self.sprite_time(),
                true,
                "You have them all",
                "Every recommended source is installed.",
            ));
        }
        let columns = if w <= 900. { 1 } else { 2 };
        for chunk in missing.chunks(columns) {
            let mut cards = row().items_stretch().gap(px(12.));
            for &d in chunk {
                let id = d.id;
                let requires = d.requires == sources::Requires::Browser;
                let header = row().child(avatar(d.name, 44., SUB)).child(
                    col()
                        .gap_0()
                        .min_w_0()
                        .child(name(d.name))
                        .child(small(extensions::host_of(d.site)).line_height(px(15.))),
                );
                let footer = row()
                    .gap(px(8.))
                    .when(requires, |el| {
                        el.child(pill("Needs browser support", WARN, false))
                    })
                    .child(div().flex_1())
                    .child(install(
                        cx,
                        format!("recommended-{id}"),
                        true,
                        move |s, _| s.install_extension(Action::Recommended(id), requires),
                    ));
                let content = col()
                    .size_full()
                    .p(px(14.))
                    .gap(px(10.))
                    .child(header)
                    .child(small(d.description).flex_grow(1.))
                    .child(footer);
                cards = cards.child(div().id(id).min_w_0().flex_1().child(Card {
                    content,
                    recommended: true,
                }));
            }
            if chunk.len() != columns {
                cards = cards.child(div().flex_1())
            }
            body = body.child(cards);
        }
        body
    }

    pub(super) fn store_view(&self, cx: &Context<Self>) -> Div {
        let m = &self.manager;
        let trust = row()
            .mt(px(10.))
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .text_size(px(12.47))
            .line_height(px(16.))
            .rounded(px(14.))
            .bg(rgb(0x4c3c2c))
            .border_1()
            .border_color(rgb(0x896e2f))
            .child(icon("triangle-alert", INK, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(sources::defaults::EXTENSION_TRUST_WARNING),
            );
        let add = row()
            .gap(px(10.))
            .mb(px(13.))
            .child(
                div()
                    .debug_selector(|| "store-url".into())
                    .flex_1()
                    .min_w_0()
                    .h(px(38.))
                    .child(
                        Input::new(&m.store)
                            .appearance(false)
                            .aria_label("Extension store address")
                            .h(px(38.))
                            .relative()
                            .top(px(3.))
                            .px(px(14.))
                            .py_0()
                            .text_size(px(14.5))
                            .text_color(rgb(INK)),
                    ),
            )
            .child(
                action(cx, "add-store", "plus", "Add store", false, |_, _| {})
                    .when(m.store.read(cx).value().trim().is_empty(), |el| {
                        el.opacity(0.45).cursor_default()
                    })
                    .on_click(cx.listener(|s, _, w, cx| s.add_store(w, cx))),
            );
        let search = row()
            .h(px(42.))
            .mb(px(10.))
            .px(px(16.))
            .gap(px(10.))
            .rounded_full()
            .bg(rgb(THIRD))
            .child(icon("search", MUTED, 16.))
            .child(
                div()
                    .debug_selector(|| "store-search".into())
                    .flex_1()
                    .min_w_0()
                    .child(
                        Input::new(&m.search)
                            .appearance(false)
                            .aria_label("Search available sources")
                            .h(px(42.))
                            .relative()
                            .top(px(2.))
                            .p_0()
                            .text_size(px(14.5))
                            .text_color(rgb(INK)),
                    ),
            )
            .when(!m.search.read(cx).value().is_empty(), |el| {
                el.child(clear_search("clear-store-search").on_click(cx.listener(
                    |s, _, window, cx| {
                        let search = &s.manager.search;
                        search.update(cx, |v, cx| v.set_value("", window, cx));
                        window.focus(&search.focus_handle(cx), cx);
                        s.manager.filter(cx);
                        cx.notify();
                    },
                )))
            });
        let filters = row()
            .gap(px(10.))
            .flex_wrap()
            .mb(px(12.))
            .text_size(px(12.325))
            .line_height(px(15.))
            .child(
                row()
                    .gap(px(8.))
                    .h(px(37.))
                    .px(px(12.))
                    .rounded_full()
                    .bg(rgb(THIRD))
                    .child("Language")
                    .child(m.language_select(cx)),
            )
            .child(
                row()
                    .id("show-adult")
                    .debug_selector(|| "show-adult".into())
                    .cursor_pointer()
                    .h(px(26.))
                    .px(px(12.))
                    .rounded_full()
                    .bg(rgb(THIRD))
                    .when(m.adult, |el| {
                        el.bg(rgb(INK))
                            .text_color(rgb(DARK))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!m.adult, |el| el.hover(|el| el.bg(rgb(0x4d3d34))))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.manager.adult ^= true;
                        s.manager.filter(cx);
                        cx.notify();
                    }))
                    .child("Show 18+"),
            )
            .child(div().flex_1())
            .child(small(format!("{} available", m.total)));
        let mut results = col().gap(px(8.));
        for (i, &key) in m.shown.iter().enumerate() {
            let ext = &m.extensions[key];
            let pkg = ext.pkg_name.clone();
            let requires = sources::defaults::find_by_pkg(&pkg)
                .is_some_and(|d| d.requires == sources::Requires::Browser);
            results = results.child(
                row()
                    .id(("extension", key))
                    .gap(px(12.))
                    .h(px(52.))
                    .px(px(12.))
                    .rounded(px(16.))
                    .bg(rgb(THIRD))
                    .hover(|el| el.bg(rgb(0x4d3d34)))
                    .child(avatar(&ext.name, 36., SUB))
                    .child(name(&ext.name).flex_1())
                    .child(language_tag(&ext.lang, false))
                    .when(ext.is_nsfw, |el| el.child(language_tag("18+", true)))
                    .child(install(
                        cx,
                        format!("install-extension-{i}"),
                        false,
                        move |s, _| s.install_extension(Action::Install(pkg.clone()), requires),
                    )),
            );
        }
        if m.shown.is_empty() {
            results = results.child(
                small("Nothing matches in your stores. Add a store above, or change the filters.")
                    .my(px(12.)),
            );
        } else if m.total > m.shown.len() {
            results = results.child(
                small(format!(
                    "Showing the first {}. Type to narrow the list.",
                    m.shown.len()
                ))
                .line_height(px(16.))
                .mb(px(12.)),
            );
        }
        col()
            .gap_0()
            .child(trust)
            .child(
                small("Add an extension store (an https address), then search it below.")
                    .line_height(px(15.))
                    .my(px(12.)),
            )
            .child(add)
            .child(search)
            .child(filters)
            .child(results)
    }
}
