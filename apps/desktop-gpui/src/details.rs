//! The same metadata editor serves an import draft and a book already on disk.
//! Keep the editing state local until the containing form is accepted.
use super::{illustrations::icon, scene::*, *};
use gpui_component::input::{Textarea, TextareaState};
use pipeline::import::BookMeta;

type Text = Entity<InputState>;

pub struct Fields {
    pub title: Text,
    show_title: bool,
    author: Text,
    artist: Text,
    status: String,
    picker: Option<usize>,
    focus: FocusHandle,
    genres: Vec<String>,
    tag: Text,
    description: Entity<TextareaState>,
}

fn field(label: &'static str, el: impl IntoElement) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .gap(px(5.))
        .child(
            div()
                .text_size(px(11.6))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(14.))
                .text_color(rgb(0x817f7f))
                .child(label),
        )
        .child(el)
}
fn text_field(name: &'static str, input: &Text, window: &Window, cx: &App) -> Div {
    field(
        name,
        div()
            .debug_selector(move || format!("detail-{}", name.to_ascii_lowercase()))
            .h(px(35.))
            .rounded(px(13.))
            .bg(rgb(SUB))
            .when(input.read(cx).focus_handle(cx).is_focused(window), |v| {
                v.border_1().border_color(rgb(INK))
            })
            .child(
                Input::new(input)
                    .aria_label(name)
                    .appearance(false)
                    .px(px(14.))
                    .text_color(rgb(INK))
                    .text_size(px(14.5)),
            ),
    )
}

fn add_genres(tags: &mut Vec<String>, text: &str) {
    for name in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !tags.iter().any(|g| g.eq_ignore_ascii_case(name)) {
            tags.push(name.into());
        }
    }
}
fn status_label(status: &str) -> String {
    if status.is_empty() {
        "Not set".into()
    } else {
        status.to_owned()
    }
}

impl Fields {
    pub fn new(
        data: &BookMeta,
        show_title: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let tag = imports::field(
                "",
                if data.genres.is_empty() {
                    "Add a genre"
                } else {
                    ""
                },
                window,
                cx,
            );
            cx.subscribe_in(
                &tag,
                window,
                |s: &mut Self, input, event: &InputEvent, window, cx| {
                    let text = input.read(cx).value();
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                        || matches!(event, InputEvent::Change) && text.ends_with(',')
                    {
                        if !text.is_empty() {
                            add_genres(&mut s.genres, &text);
                            input.update(cx, |f, cx| f.set_value("", window, cx));
                            s.genre_hint(window, cx);
                        }
                        cx.notify();
                    } else if matches!(event, InputEvent::Focus) {
                        cx.notify();
                    }
                },
            )
            .detach();
            let description = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(4)
                    .default_value(data.description.clone())
            });
            Self {
                title: imports::field(&data.title, "Title", window, cx),
                author: imports::field(&data.author, "", window, cx),
                artist: imports::field(&data.artist, "", window, cx),
                status: data.status.clone(),
                genres: data.genres.clone(),
                focus: cx.focus_handle().tab_stop(true),
                picker: None,
                show_title,
                tag,
                description,
            }
        })
    }
    pub fn write_to(&self, data: &mut BookMeta, cx: &App) {
        let title = self.title.read(cx).value();
        if !title.trim().is_empty() {
            data.title = title.trim().to_owned();
        }
        data.author = self.author.read(cx).value().trim().to_owned();
        data.artist = self.artist.read(cx).value().trim().to_owned();
        data.status = self.status.clone();
        data.description = self.description.read(cx).value().trim().to_owned();
        data.genres.clone_from(&self.genres);
        add_genres(&mut data.genres, &self.tag.read(cx).value());
    }
    fn options(&self) -> Vec<String> {
        let mut items = vec![
            String::new(),
            "Ongoing".into(),
            "Completed".into(),
            "On hiatus".into(),
            "Cancelled".into(),
        ];
        if !items.contains(&self.status) {
            items.push(self.status.clone());
        }
        items
    }
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.picker = self.options().iter().position(|v| v == &self.status);
        cx.notify()
    }
    pub fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.picker.take().is_some();
        if open {
            cx.notify();
        }
        open
    }
    fn status_input(&self, cx: &Context<Self>) -> Div {
        let mut el = div().relative().child(
            row()
                .id("status-control")
                .debug_selector(|| "detail-status".into())
                .track_focus(&self.focus)
                .w_full()
                .h(px(45.))
                .px_4()
                .rounded(px(13.))
                .bg(rgb(0x333333))
                .border_1()
                .border_color(rgb(0x555555))
                .cursor_pointer()
                .child(div().flex_1().truncate().child(status_label(&self.status)))
                .child(icon("chevron-down", LIGHT, 14.))
                .on_click(cx.listener(|s, _, w, cx| s.open(w, cx)))
                .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                    let options = s.options();
                    match event.keystroke.key.as_str() {
                        "down" | "up" => {
                            if s.picker.is_none() {
                                s.open(window, cx);
                            }
                            let i = s.picker.unwrap_or_default();
                            s.picker = Some(if event.keystroke.key == "down" {
                                (i + 1).min(options.len() - 1)
                            } else {
                                i.saturating_sub(1)
                            });
                        }
                        "enter" | "space" => {
                            if let Some(idx) = s.picker.take() {
                                s.status = options[idx].clone();
                            } else {
                                s.open(window, cx);
                            }
                        }
                        "escape" => s.picker = None,
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                })),
        );
        if let Some(selected) = self.picker {
            let menu = menu_surface()
                .w(px(220.))
                .children(self.options().into_iter().enumerate().map(|(i, item)| {
                    let label = status_label(&item);
                    row()
                        .id(("status", i))
                        .w_full()
                        .min_h(px(32.))
                        .px_3()
                        .rounded(px(12.))
                        .debug_selector(move || format!("status-{label}"))
                        .cursor_pointer()
                        .when(i == selected, |r| r.bg(rgb(SUB)))
                        .hover(|r| r.bg(rgb(THIRD)))
                        .child(status_label(&item))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.status.clone_from(&item);
                            s.picker = None;
                            cx.notify();
                        }))
                }))
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.dismiss(cx);
                }));
            el = el.child(
                div().absolute().top_full().left_0().child(
                    deferred(anchored().snap_to_window_with_margin(px(12.)).child(menu))
                        .with_priority(5),
                ),
            );
        }
        el
    }
    fn genre_hint(&self, window: &mut Window, cx: &mut App) {
        self.tag.update(cx, |f, cx| {
            f.set_placeholder(
                if self.genres.is_empty() {
                    "Add a genre"
                } else {
                    ""
                },
                window,
                cx,
            )
        });
    }
    fn tags(&self, window: &Window, cx: &Context<Self>) -> Div {
        let focused = self.tag.read(cx).focus_handle(cx).is_focused(window);
        row()
            .flex_wrap()
            .min_h(px(45.))
            .gap(px(6.))
            .px_2()
            .py_1()
            .bg(rgb(DARK))
            .border_1()
            .border_color(rgb(if focused { INK } else { 0x614a3e }))
            .rounded(px(8.))
            .children(self.genres.iter().enumerate().map(|(i, name)| {
                let value = name.clone();
                row()
                    .id(("genre", i))
                    .debug_selector(move || format!("genre-{value}"))
                    .group("genre-chip")
                    .h(px(24.))
                    .gap_0()
                    .px(px(11.))
                    .rounded_full()
                    .bg(rgb(THIRD))
                    .text_size(px(11.89))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|e| e.bg(rgb(0x52413a)))
                    .child(name.clone())
                    .child(
                        div()
                            .w_0()
                            .overflow_hidden()
                            .group_hover("genre-chip", |v| v.ml_1().w(px(12.)))
                            .child(icon("x", LIGHT, 11.)),
                    )
                    .on_click(cx.listener(move |s, _, window, cx| {
                        if i < s.genres.len() {
                            s.genres.remove(i);
                            s.genre_hint(window, cx);
                            cx.notify();
                        }
                    }))
            }))
            .child(
                div()
                    .debug_selector(|| "genre-input".into())
                    .flex_1()
                    .min_w(px(90.))
                    .capture_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "backspace" && s.tag.read(cx).value().is_empty() {
                            s.genres.pop();
                            s.genre_hint(window, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .child(
                        Input::new(&self.tag)
                            .appearance(false)
                            .aria_label("Add a genre")
                            .text_color(rgb(INK))
                            .px(px(2.)),
                    ),
            )
    }
}

impl Render for Fields {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        col()
            .gap(px(12.))
            .w_full()
            .min_w_0()
            .flex_none()
            .when(self.show_title, |v| {
                v.child(text_field("Title", &self.title, window, cx))
            })
            .child(
                row()
                    .items_start()
                    .gap(px(16.))
                    .child(text_field("Author", &self.author, window, cx))
                    .child(text_field("Artist", &self.artist, window, cx)),
            )
            .child(
                row()
                    .items_start()
                    .gap(px(16.))
                    .child(field("Status", self.status_input(cx)))
                    .child(field("Genres", self.tags(window, cx))),
            )
            .child(field(
                "Description",
                div()
                    .debug_selector(|| "detail-description".into())
                    .h(px(84.))
                    .bg(rgb(0x2b2a2a))
                    .border_1()
                    .border_color(rgb(0x555555))
                    .rounded(px(5.))
                    .child(
                        Textarea::new(&self.description)
                            .appearance(false)
                            .aria_label("Description")
                            .px(px(3.))
                            .h(px(82.))
                            .text_size(px(14.5))
                            .text_color(white()),
                    ),
            ))
    }
}
