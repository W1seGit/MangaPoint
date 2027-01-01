//! Common single-choice popup for desktop select controls. The cursor can
//! move independently of the value: Escape leaves the underlying form alone.
use super::*;
use scene::{col, row};

#[derive(PartialEq)]
pub struct Cursor {
    pub index: usize,
    prefix: String,
    typed: Option<Instant>,
}
pub enum Action {
    Move,
    Accept(usize),
    Cancel,
}
impl Cursor {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            prefix: String::new(),
            typed: None,
        }
    }
    pub fn key(&mut self, key: &str, labels: &[impl AsRef<str>], now: Instant) -> Action {
        if labels.is_empty() {
            return Action::Cancel;
        }
        let last = labels.len() - 1;
        self.index = self.index.min(last);
        match key {
            "enter" | "space" => return Action::Accept(self.index),
            "escape" | "tab" => return Action::Cancel,
            "up" | "left" => self.index = self.index.saturating_sub(1),
            "down" | "right" => self.index = (self.index + 1).min(last),
            "home" | "pageup" => self.index = 0,
            "end" | "pagedown" => self.index = last,
            _ if key.chars().count() == 1 => {
                if self
                    .typed
                    .is_none_or(|at| now.duration_since(at).as_millis() > 700)
                {
                    self.prefix.clear();
                }
                self.typed = Some(now);
                let letter = key.to_lowercase();
                let cycle = self.prefix == letter;
                if !cycle {
                    self.prefix.push_str(&letter);
                }
                let start = self.index + usize::from(cycle || self.prefix == letter);
                for step in 0..labels.len() {
                    let i = (start + step) % labels.len();
                    if labels[i].as_ref().to_lowercase().starts_with(&self.prefix) {
                        self.index = i;
                        break;
                    }
                }
                return Action::Move;
            }
            _ => return Action::Move,
        }
        self.prefix.clear();
        Action::Move
    }
}

pub fn field(id: &'static str, label: impl Into<SharedString>, open: bool) -> Stateful<Div> {
    let caret = svg().size(px(10.)).text_color(white()).data(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 3H10L5 8Z" fill="white"/></svg>"#.as_slice()
    );
    row()
        .id(id)
        .role(Role::ComboBox)
        .aria_expanded(open)
        .tab_index(0)
        .focus_visible(button::focus_outline)
        .debug_selector(move || id.into())
        .w_full()
        .h(px(45.))
        .gap(px(5.))
        .pl(px(17.))
        .pr(px(6.))
        .bg(rgb(if open { 0x1e1e1e } else { 0x343434 }))
        .border_1()
        .border_color(rgb(0x555555))
        .rounded(px(13.))
        .cursor_pointer()
        .when(!open, |r| r.hover(|h| h.bg(rgb(0x3c3c3c))))
        .child(
            div()
                .debug_selector(move || format!("{id}-value"))
                .min_w_0()
                .flex_1()
                .truncate()
                .child(label.into()),
        )
        .child(caret)
}
pub fn surface(width: f32) -> Div {
    col()
        .gap_0()
        .w(px(width))
        .bg(white())
        .border_1()
        .border_color(rgb(0xaaaaaa))
        .occlude()
}

pub fn option(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::ListBoxOption)
        .aria_selected(selected)
        .flex_none()
        .h(px(25.))
        .px(px(4.))
        .text_size(px(14.5))
        .line_height(px(18.))
        .font_weight(FontWeight::NORMAL)
        .when(selected, |v| v.bg(rgb(0x3584e4)).text_color(white()))
        .when(!selected, |v| v.text_color(black()))
        .child(div().min_w_0().truncate().child(label.into()))
}
