//! The same metadata editor serves an import draft and a book already on disk.
//! Keep the editing state local until the containing form is accepted.
use super::{scene::*, *};
use gpui_component::Sizable;
use gpui_component::input::{Textarea, TextareaState};
use pipeline::import::BookMeta;
use std::{cell::Cell, rc::Rc};

type Text = Entity<InputState>;

pub struct Fields {
    pub title: Text,
    show_title: bool,
    author: Text,
    artist: Text,
    status: String,
    picker: Option<select::Cursor>,
    status_width: Rc<Cell<f32>>,
    height: Pixels,
    grab: Pixels,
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
                status_width: Rc::default(),
                height: px(84.),
                grab: px(0.),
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
        self.picker = self
            .options()
            .iter()
            .position(|v| v == &self.status)
            .map(select::Cursor::new);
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
        let width = self.status_width.clone();
        let mut el = col()
            .relative()
            .gap_0()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(field) = bounds.first() {
                    width.set(field.size.width.into());
                }
            })
            .child(
                select::field(
                    "detail-status",
                    status_label(&self.status),
                    self.picker.is_some(),
                )
                .track_focus(&self.focus)
                .on_click(cx.listener(|s, _, w, cx| s.open(w, cx)))
                .on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    if s.picker.is_none() {
                        if !matches!(key, "down" | "up" | "enter" | "space") {
                            return;
                        }
                        s.open(window, cx);
                        if matches!(key, "enter" | "space") {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    let options = s.options();
                    let labels: Vec<_> = options.iter().map(|v| status_label(v)).collect();
                    let action = s.picker.as_mut().unwrap().key(
                        key,
                        &labels,
                        cx.background_executor().now(),
                    );
                    match action {
                        select::Action::Accept(idx) => {
                            s.status = options[idx].clone();
                            s.picker = None;
                        }
                        select::Action::Cancel => s.picker = None,
                        select::Action::Move => {}
                    }
                    cx.stop_propagation();
                    cx.notify();
                })),
            );
        if let Some(selected) = &self.picker {
            let menu = select::surface(self.status_width.get())
                .children(self.options().into_iter().enumerate().map(|(i, item)| {
                    let label = status_label(&item);
                    select::option(("status", i), label.clone(), selected.index == i)
                        .debug_selector(move || format!("status-{label}"))
                        .on_hover(cx.listener(move |s, over, _, cx| {
                            if *over
                                && let Some(c) = &mut s.picker
                                && c.index != i
                            {
                                c.index = i;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.status.clone_from(&item);
                            s.picker = None;
                            cx.notify();
                        }))
                }))
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.dismiss(cx);
                    cx.stop_propagation();
                }));
            el = el.child(reader_menu(menu, 0.));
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
            .min_h(px(37.))
            .gap(px(6.))
            .px(px(8.))
            .py(px(5.))
            .bg(rgb(DARK))
            .border_1()
            .border_color(rgb(if focused { INK } else { 0x5a4739 }))
            .rounded(px(8.))
            .children(self.genres.iter().enumerate().map(|(i, name)| {
                let value = name.clone();
                div()
                    .id(("genre", i))
                    .debug_selector(move || format!("genre-{value}"))
                    .child(Tag(name.clone().into()))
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
                            .h(px(25.))
                            .appearance(false)
                            .aria_label("Add a genre")
                            .text_color(rgb(INK))
                            .px(px(2.)),
                    ),
            )
    }
}

/// Only the originating text area should resize, even with several books open.
#[derive(Clone)]
struct Resize {
    owner: EntityId,
}
struct ResizeGhost;
impl Render for ResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Fields {
    fn grip(&self, cx: &Context<Self>) -> impl IntoElement {
        let origin = Rc::new(Cell::new(px(0.)));
        let top = origin.clone();
        let drag = Resize {
            owner: cx.entity_id(),
        };
        div().on_children_prepainted(move|bounds,_,_|{if let Some(b)=bounds.first(){top.set(b.top());}}).id("resize-description").absolute().bottom_0().right_0().size(px(12.))
            .cursor(CursorStyle::ResizeUpDown)
            .child(svg().size_full().text_color(rgb(0x999999)).data(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M2 11L11 2M6 11L11 6" fill="none" stroke="white"/></svg>"#.as_slice()
            ))
            // Store the grab point on the field. A new render between
            // pressing and reaching GPUI's drag threshold replaces the grip.
            .on_mouse_down(MouseButton::Left,cx.listener(move|s,e:&MouseDownEvent,_,_|{
                s.grab=e.position.y-origin.get();
            }))
            .on_drag(drag, |_,_,_,cx|cx.new(|_|ResizeGhost))
            .on_drag_move::<Resize>(cx.listener(|s,e: &DragMoveEvent<Resize>,_,cx| {
                let drag=e.drag(cx);
                if drag.owner==cx.entity_id() {
                    // The form can move upward as its enclosing dialog grows.
                    // Use the actual bounds on each move, including after scrolling.
                    let height=(s.height+e.event.position.y-e.bounds.top()-s.grab).max(px(84.));
                    if s.height!=height {s.height=height;cx.notify();}
                }
            }))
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
                    .relative()
                    .h(self.height)
                    .bg(rgb(0x2d2d2d))
                    .border_1()
                    .border_color(rgb(0x555555))
                    .rounded(px(5.))
                    .child(
                        Textarea::new(&self.description)
                            .appearance(false)
                            .aria_label("Description")
                            .xsmall()
                            .px_0()
                            .py(px(2.))
                            .mx(px(-2.))
                            .h(self.height - px(2.))
                            .text_size(px(14.5))
                            .text_color(white()),
                    )
                    .child(self.grip(cx)),
            ))
    }
}
