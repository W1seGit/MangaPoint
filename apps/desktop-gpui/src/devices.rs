//! Reader settings are edited locally. Persist a validated draft only on Save.
use super::*;
use device_profiles::{DeviceError, Firmware};
use gpui_component::tooltip::Tooltip;
use illustrations::icon;
use library::ReaderSetup;
use scene::*;

include!("../../../crates/ui/src/readers/draft.rs");

const FORMATS: [&str; 4] = ["XTC", "XTCH", "EPUB", "CBZ"];
const MUTED: u32 = 0x817f7f;

#[derive(Clone)]
pub(super) enum Leave {
    Tab(Page),
    Page(Page),
    Section(usize),
    Reader(String),
    Add,
    Remove,
}

pub(super) struct Editor {
    id: String,
    saved: ReaderDraft,
    draft: ReaderDraft,
    name: Entity<InputState>,
    size: [Entity<InputState>; 3],
    address: Entity<InputState>,
    folder: Entity<InputState>,
    format: Entity<InputState>,
    locked: bool,
    renaming: bool,
    firmware_choice: Option<Firmware>,
    formats_open: bool,
}

fn snapshot(profile: device_profiles::DeviceProfile, setup: ReaderSetup) -> ReaderDraft {
    ReaderDraft {
        name: profile.name,
        width: profile.width,
        height: profile.height,
        ppi: profile.ppi,
        color: profile.color,
        setup,
    }
}

impl Editor {
    fn new(
        settings: &library::Settings,
        reset: bool,
        window: &mut Window,
        cx: &mut Context<Point>,
    ) -> Self {
        let profile = settings.device_profile();
        let id = profile.id.clone();
        let saved = snapshot(profile, settings.reader_setup());
        let draft = if reset && let Some(original) = device_profiles::known(&id) {
            snapshot(original, profiles::default_setup_for(&id))
        } else {
            saved.clone()
        };
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(draft.name.clone())
                .validate(|s, _| s.encode_utf16().count() <= 40)
        });
        let mut input = |v: String, hint: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(v)
            })
        };
        let size = [
            inches_text(draft.width, draft.ppi),
            inches_text(draft.height, draft.ppi),
            draft.ppi.to_string(),
        ]
        .map(|v| input(v, ""));
        let address = input(
            draft.setup.wifi_url.clone().unwrap_or_default(),
            "http://192.168.3.3",
        );
        let folder = input(draft.setup.folder.clone(), "");
        let format = input(
            String::new(),
            if draft.setup.formats.is_empty() {
                "Add a format"
            } else {
                ""
            },
        );
        for field in [&name, &address, &folder, &format].into_iter().chain(&size) {
            cx.subscribe_in(field, window, |s, field, event: &InputEvent, window, cx| {
                let Some(e) = &mut s.editor else { return };
                if field == &e.format {
                    match event {
                        InputEvent::Focus => e.formats_open = true,
                        InputEvent::Blur => e.formats_open = false,
                        InputEvent::PressEnter { .. } => {
                            if let Some(value) = e.available(cx).first() {
                                e.add_format(value, window, cx);
                            }
                        }
                        InputEvent::Change => {}
                    }
                } else if matches!(event, InputEvent::Change) {
                    e.edit(field, window, cx);
                } else if field == &e.name && matches!(event, InputEvent::Focus | InputEvent::Blur)
                {
                    e.renaming = matches!(event, InputEvent::Focus);
                } else {
                    return;
                }
                cx.notify()
            })
            .detach();
        }
        Self {
            id,
            saved,
            draft,
            name,
            size,
            address,
            folder,
            format,
            locked: true,
            renaming: false,
            firmware_choice: None,
            formats_open: false,
        }
    }
    fn edit(&mut self, field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Point>) {
        let value = field.read(cx).value();
        if field == &self.name {
            self.draft.name = value.to_string();
        } else if field == &self.address {
            self.draft.setup.wifi_url = (!value.trim().is_empty()).then(|| value.trim().to_owned());
        } else if field == &self.folder {
            self.draft.setup.folder = value.to_string();
        } else if let Some(i) = self.size.iter().position(|input| field == input) {
            // Always use the original aspect ratio so repeated edits don't round-trip through pixels.
            if i < 2
                && self.locked
                && let Ok(n) = value.trim().parse::<f64>()
            {
                let edges = [self.saved.width as f64, self.saved.height as f64];
                let other = keep_shape(n, edges[i], edges[1 - i]);
                let text = format!("{other:.3}");
                self.size[1 - i].update(cx, |v, cx| {
                    v.set_value(
                        text.trim_end_matches('0').trim_end_matches('.').to_owned(),
                        window,
                        cx,
                    )
                });
            }
            let [width, height, ppi] = self.size.each_ref().map(|v| v.read(cx).value());
            self.draft.ppi = ppi.trim().parse().unwrap_or_default();
            self.draft.width = pixels_from(&width, self.draft.ppi);
            self.draft.height = pixels_from(&height, self.draft.ppi);
        }
    }
    fn step_size(&mut self, i: usize, up: bool, window: &mut Window, cx: &mut Context<Point>) {
        let field = self.size[i].clone();
        let current = field.read(cx).value().parse::<f64>().unwrap_or_default();
        // The stored size can have three decimals. Arrow keys step to
        // the next hundredth of an inch (or to the next whole ppi).
        let scale = if i == 2 { 1. } else { 100. };
        let n = current * scale;
        let next = if up {
            (n + 1e-8).floor() + 1.
        } else {
            (n - 1e-8).ceil() - 1.
        };
        let text = (next.max(50.) / scale).to_string();
        field.update(cx, |v, cx| v.set_value(text, window, cx));
        self.edit(&field, window, cx);
    }

    fn available(&self, cx: &App) -> Vec<&'static str> {
        let query = self.format.read(cx).value().trim().to_uppercase();
        FORMATS
            .into_iter()
            .filter(|name| {
                name.contains(&query)
                    && !self
                        .draft
                        .setup
                        .formats
                        .iter()
                        .any(|v| v.eq_ignore_ascii_case(name))
            })
            .collect()
    }
    fn format_hint(&self, window: &mut Window, cx: &mut App) {
        let hint = if self.draft.setup.formats.is_empty() {
            "Add a format"
        } else {
            ""
        };
        self.format
            .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
    }
    fn add_format(&mut self, name: &str, window: &mut Window, cx: &mut Context<Point>) {
        let list = &mut self.draft.setup.formats;
        list.push(name.to_owned());
        list.sort_by_key(|s| FORMATS.iter().position(|v| v.eq_ignore_ascii_case(s)));
        self.format.update(cx, |v, cx| v.set_value("", window, cx));
        self.format_hint(window, cx);
    }
}

impl Point {
    pub fn sync_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Settings && self.ui.section == 0 && self.ui.add_device && self.setup.focus {
            self.setup.focus = false;
            self.setup.picker_focused = true;
            window.focus(&self.device_query.focus_handle(cx), cx);
        }
        if self.page != Settings || self.ui.section != 0 || self.settings.custom_devices.is_empty()
        {
            self.editor = None;
            return;
        }
        if let Some(e) = &mut self.editor
            && e.id == self.settings.device
        {
            e.formats_open = e.format.focus_handle(cx).is_focused(window);
            e.renaming = e.name.focus_handle(cx).is_focused(window);
            return;
        }
        if !self
            .settings
            .custom_devices
            .iter()
            .any(|d| d.id == self.settings.device)
        {
            self.settings.device = self.settings.custom_devices[0].id.clone();
            self.reader_changed();
        }
        self.editor = Some(Editor::new(&self.settings, false, window, cx))
    }
    pub fn reader_changed(&mut self) {
        self.editor = None;
        self.fit_transfer_method();
        self.ui.wifi_for = None;
        self.fit_reader_output();
        self.save();
    }
    fn save_editor(&mut self) -> bool {
        let Some(e) = &self.editor else { return true };
        match apply_reader(&mut self.settings, &e.draft) {
            Ok(()) => {
                self.reader_changed();
                self.success("Reader saved.");
                true
            }
            Err(error) => {
                self.problem(error.to_string());
                false
            }
        }
    }
    pub fn guard_editor(&mut self, to: Leave) -> bool {
        if self.editor.as_ref().is_some_and(|e| e.saved != e.draft) {
            self.pending = Some(to);
            return true;
        }
        false
    }
    pub fn leave_editor(&mut self, to: Leave) {
        if !self.guard_editor(to.clone()) {
            self.leave_now(to);
        }
    }
    fn leave_now(&mut self, to: Leave) {
        self.editor = None;
        self.ui.add_device = false;
        match to {
            Leave::Tab(page) => self.pick(page),
            Leave::Page(page) => self.go(page),
            Leave::Section(i) => {
                self.ui.section = i;
                self.go(Settings);
            }
            Leave::Reader(id) => {
                self.settings.device = id;
                self.reader_changed();
            }
            Leave::Add => {
                self.ui.add_device = true;
                self.setup.focus = true;
            }
            Leave::Remove => {
                let id = &self.settings.device;
                self.settings.custom_devices.retain(|d| &d.id != id);
                self.settings.reader_setups.remove(id);
                self.settings.device = self
                    .settings
                    .custom_devices
                    .first()
                    .map(|d| d.id.clone())
                    .unwrap_or_default();
                self.reader_changed();
            }
        }
    }
    pub fn firmware_key(&mut self, key: &str) -> bool {
        let Some(e) = &mut self.editor else {
            return false;
        };
        let Some(fw) = e.firmware_choice else {
            return false;
        };
        match key {
            "enter" | "space" => {
                e.draft.setup.firmware = fw;
                e.firmware_choice = None;
            }
            "up" | "home" => {
                if device_profiles::known_info(&e.id).is_none_or(|i| i.crosspoint) {
                    e.firmware_choice = Some(Firmware::CrossPoint);
                }
            }
            "down" | "end" => e.firmware_choice = Some(Firmware::Stock),
            "tab" => e.firmware_choice = None,
            _ => return false,
        }
        true
    }

    pub fn close_reader_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pending.take().is_some() {
            return true;
        }
        if self.ui.add_device {
            self.close_reader_adder(window, cx);
            return true;
        }
        if let Some(e) = &mut self.editor {
            if e.firmware_choice.take().is_some() {
                return true;
            }
            if std::mem::take(&mut e.formats_open) {
                window.blur(cx);
                return true;
            }
        }
        false
    }
    pub fn reader_prompt(&self, cx: &Context<Self>) -> Option<Div> {
        let remove = matches!(self.pending.as_ref()?, Leave::Remove);
        let (title, body) = if remove {
            (
                format!("Remove {}?", self.settings.device_profile().name),
                "The reader and its settings are taken off your list. Series made for it keep their settings.",
            )
        } else {
            (
                "You have unsaved settings".into(),
                "Would you like to save or discard them?",
            )
        };
        let mut actions = modal_actions()
            .child(modal_button(
                cx,
                "reader-keep",
                if remove { "Keep" } else { "Keep editing" },
                Tone::Normal,
                |s, _| s.pending = None,
            ))
            .child(modal_button(
                cx,
                "reader-discard",
                if remove { "Remove" } else { "Discard" },
                Tone::Danger,
                |s, _| {
                    if let Some(to) = s.pending.take() {
                        s.leave_now(to);
                    }
                },
            ));
        if !remove {
            actions = actions.child(modal_button(
                cx,
                "reader-save-leave",
                "Save",
                Tone::Primary,
                |s, _| {
                    if s.save_editor()
                        && let Some(to) = s.pending.take()
                    {
                        s.leave_now(to);
                    }
                },
            ));
        }
        Some(self.confirmation(title, body, actions))
    }
}

fn field_width(window: &Window, text: SharedString, family: &'static str) -> f32 {
    let mut run = window.text_style().to_run(text.len());
    run.font = font(family);
    window
        .text_system()
        .shape_line(text, px(24.), &[run], None)
        .width
        .into()
}

fn dimensions(e: &Editor, window: &Window, cx: &Context<Point>) -> Div {
    let widths = std::array::from_fn::<_, 3, _>(|i| {
        let text = e.size[i].read(cx).value();
        (field_width(window, text, "Inter") + if i == 2 { 64. } else { 56. })
            .ceil()
            .clamp(70., 168.)
    });
    let size = |i: usize| {
        let input = &e.size[i];
        let name = ["reader-width", "reader-height", "reader-ppi"][i];
        let label = [
            "Screen width in inches",
            "Screen height in inches",
            "Pixels per inch",
        ][i];
        let handle = input.focus_handle(cx);
        let focused = handle.is_focused(window);
        div()
            .id(name)
            .debug_selector(move || name.into())
            .w(px(widths[i]))
            .h(px(33.))
            .relative()
            .bg(rgb(DARK))
            .border_2()
            .border_color(if focused { white() } else { rgb(INK).into() })
            .rounded_full()
            .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !window.default_prevented() {
                    window.focus(&handle, cx);
                    window.prevent_default();
                }
            })
            .capture_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
                let up = match event.keystroke.key.as_str() {
                    "up" => true,
                    "down" => false,
                    _ => return,
                };
                if let Some(e) = &mut s.editor {
                    e.step_size(i, up, window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                row()
                    .gap_0()
                    .h_full()
                    .child(
                        div().ml(px(12.)).flex_1().min_w_0().child(
                            Input::new(input)
                                .aria_label(label)
                                .appearance(false)
                                .p_0()
                                .text_size(px(24.))
                                .text_color(white())
                                .text_center(),
                        ),
                    )
                    .child(
                        div()
                            .w(px(if i == 2 { 46. } else { 38. }))
                            .pr(px(12.))
                            .text_right()
                            .text_size(px(14.))
                            .line_height(px(14.))
                            .text_color(rgb(0x63534a))
                            .child(if i == 2 { "ppi" } else { "in" }),
                    ),
            )
    };
    let (link, color, tip) = if e.locked {
        (
            "link",
            DARK,
            "Width and height are linked: changing one changes the other. Click to unlink.",
        )
    } else {
        (
            "unlink",
            INK,
            "Link width and height, so changing one changes the other",
        )
    };
    let text: SharedString = e.draft.name.to_uppercase().into();
    let width = (field_width(window, text.clone(), PIXEL) + 20.)
        .ceil()
        .max(120.);
    let title = div()
        .id("reader-rename")
        .debug_selector(|| "reader-rename".into())
        .w(px(width))
        .max_w_full()
        .ml(px(-8.))
        .h(px(37.))
        .relative()
        .border_2()
        .rounded(px(13.))
        .border_color(if e.renaming { rgb(INK) } else { rgba(0) })
        .when(!e.renaming, |v| v.hover(|v| v.border_color(rgb(THIRD))))
        .tooltip(|w, cx| Tooltip::new("Click to rename this reader").build(w, cx))
        .font_family(PIXEL)
        .text_size(px(24.))
        .text_color(white())
        .when(!e.renaming, |v| {
            v.child(
                div()
                    .absolute()
                    .inset_0()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .truncate()
                    .child(text),
            )
        })
        .child(
            Input::new(&e.name)
                .aria_label("Reader name")
                .appearance(false)
                .text_size(px(24.))
                .text_color(white())
                .h(px(33.))
                .when(!e.renaming, |el| el.opacity(0.))
                .px(px(8.))
                .py_0(),
        );
    // Preserve the gap when there is room. A few pixels of variation in
    // shaped digits across platforms should not force a second row.
    let bridge_width = widths.iter().sum::<f32>() + 25. + 14. + 6. + 15.;
    let gap = (625. + 8. - width - bridge_width).clamp(0., 38.);
    let link_icon = if e.locked {
        svg()
            .data(include_bytes!("../../../crates/ui/assets/svg/link.svg").as_slice())
            .size(px(18.))
            .text_color(rgb(DARK))
    } else {
        icon(link, color, 18.)
    };
    let bridge=row().gap_0().flex_none().relative()
        .child(div().absolute().left(px(widths[0]-15.)).w(px(55.)).h(px(33.))
            .bg(rgb(if e.locked {INK}else{THIRD})))
        .child(size(0))
        .child(button_base(cx,"link",e.locked,|s,_|{
            if let Some(e)=&mut s.editor {
                e.locked^=true;
            }
        }).debug_selector(||"reader-link".into()).rounded_none().px_0().h(px(33.)).w(px(25.))
          .child(link_icon).tooltip(move|w,cx|Tooltip::new(tip).build(w,cx)))
        .child(size(1))
        .child(div().ml(px(14.)).child(size(2)))
        .child(div().ml(px(6.)).child(field_help("ppi",
            "The size of the reader's screen in inches, width and height, and how many pixels it packs into each inch (its density). Pages are made at inches times density, in pixels, so nothing is scaled again on the reader. The Xteink screens are 220 ppi.")));
    row()
        .gap_x(px(gap))
        .gap_y(px(38.))
        .mt(px(22.))
        .mb(px(26.))
        .flex_wrap()
        .child(title)
        .child(bridge)
}
fn segment(
    cx: &Context<Point>,
    names: [&'static str; 2],
    active: [bool; 2],
    multi: bool,
    change: fn(&mut ReaderDraft, usize),
) -> Div {
    let mut group = workspace::segments().w_full().rounded_full().bg(rgb(DARK));
    for (i, name) in names.into_iter().enumerate() {
        let on = active[i];
        group = group.child(
            workspace::segment(cx, name, on, move |s, _| {
                if let Some(e) = &mut s.editor {
                    change(&mut e.draft, i)
                }
            })
            .gap(px(9.))
            .when(multi, |el| {
                el.child(
                    div()
                        .size(px(16.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(if on { DARK } else { MUTED }))
                        .when(on, |v| {
                            v.bg(rgb(DARK))
                                .flex()
                                .justify_center()
                                .items_center()
                                .child(icon("check", INK, 12.))
                        }),
                )
            })
            .child(name),
        )
    }
    group
}
fn tags(e: &Editor, cx: &Context<Point>) -> Div {
    let mut tags = row()
        .gap(px(6.))
        .flex_wrap()
        .bg(rgb(DARK))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(if e.formats_open { INK } else { 0x5a4739 }))
        .py(px(5.))
        .px(px(8.));
    for (i, name) in e.draft.setup.formats.iter().enumerate() {
        let label = name.clone();
        let value = name.clone();
        tags = tags.child(
            div()
                .id(("reader-format-tag", i))
                .debug_selector(move || format!("reader-tag-{label}"))
                .child(Tag(name.clone().into()))
                .tooltip({
                    let tip = format!("Remove {name}");
                    move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                })
                .on_click(cx.listener(move |s, _, window, cx| {
                    if let Some(e) = &mut s.editor {
                        e.draft.setup.formats.retain(|f| f != &value);
                        e.format_hint(window, cx);
                        cx.notify()
                    }
                })),
        );
    }
    tags = tags.child(
        div()
            .min_w(px(90.))
            .h(px(25.))
            .flex_1()
            .debug_selector(|| "reader-format".into())
            .capture_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
                if let Some(e) = &mut s.editor
                    && event.keystroke.key == "backspace"
                    && e.format.read(cx).value().is_empty()
                {
                    e.draft.setup.formats.pop();
                    e.format_hint(window, cx);
                    cx.stop_propagation();
                    cx.notify()
                }
            }))
            .child(
                Input::new(&e.format)
                    .appearance(false)
                    .aria_label("Add a file format")
                    .relative()
                    .top(px(-3.))
                    .h(px(25.))
                    .px(px(2.))
                    .py_0()
                    .text_size(px(14.5))
                    .text_color(rgb(INK)),
            ),
    );
    let mut view = col().relative().gap_0().child(tags);
    if !e.formats_open {
        return view;
    }
    let free = e.available(cx);
    if free.is_empty() {
        return view;
    }
    let mut list = menu_surface()
        .w(px(440.))
        .border_color(rgb(0x614a3e))
        .rounded(px(13.))
        .p(px(5.))
        .gap_0();
    for choice in free {
        list = list.child(
            div()
                .id(choice)
                .debug_selector(move || format!("format-{choice}"))
                .rounded(px(7.))
                .px(px(10.))
                .py(px(8.))
                .line_height(px(17.))
                .hover(|el| el.bg(rgb(THIRD)))
                .cursor_pointer()
                .child(choice)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, window, cx| {
                        window.prevent_default();
                        if let Some(e) = &mut s.editor {
                            e.add_format(choice, window, cx)
                        }
                        cx.notify()
                    }),
                ),
        );
    }
    view = view.child(reader_menu(list, 6.));
    view
}
fn firmware(e: &Editor, allow_cross: bool, cx: &Context<Point>) -> Div {
    use Firmware::{CrossPoint, Stock};
    let label = |fw| {
        if fw == CrossPoint {
            "CrossPoint"
        } else {
            "Stock (the one it came with)"
        }
    };
    let current = if allow_cross {
        e.draft.setup.firmware
    } else {
        Stock
    };
    let caret=svg().size(px(10.)).text_color(white()).data(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 3H10L5 8Z" fill="white"/></svg>"#.as_slice()
    );
    let trigger = row()
        .id("firmware")
        .debug_selector(|| "firmware".into())
        .h(px(45.))
        .w_full()
        .pl(px(16.))
        .pr(px(6.))
        .bg(rgb(0x333333))
        .border_1()
        .border_color(rgb(0x625853))
        .rounded(px(13.))
        .justify_between()
        .cursor_pointer()
        .child(label(current))
        .child(caret)
        .on_click(cx.listener(move |s, _, _, cx| {
            if let Some(e) = &mut s.editor {
                e.firmware_choice = if e.firmware_choice.is_some() {
                    None
                } else {
                    Some(current)
                };
                cx.notify();
            }
        }));
    let view = col().gap_0().relative().child(trigger);
    let Some(selected) = e.firmware_choice else {
        return view;
    };
    let mut list = col()
        .gap_0()
        .w(px(440.))
        .bg(white())
        .border_1()
        .border_color(rgb(0xaaaaaa))
        .occlude()
        .on_mouse_down_out(cx.listener(|s, _, _, cx| {
            if let Some(e) = &mut s.editor {
                e.firmware_choice = None;
                cx.stop_propagation();
                cx.notify();
            }
        }));
    for fw in [CrossPoint, Stock] {
        if !allow_cross && fw == CrossPoint {
            continue;
        }
        let key = if fw == CrossPoint {
            "firmware-cross"
        } else {
            "firmware-stock"
        };
        list = list.child(
            row()
                .id(key)
                .debug_selector(move || key.into())
                .h(px(25.))
                .px(px(4.))
                .text_size(px(14.5))
                .when(fw == selected, |v| v.bg(rgb(0x3584e4)).text_color(white()))
                .when(fw != selected, |v| v.text_color(black()))
                .child(label(fw))
                .on_hover(cx.listener(move |s, over, _, cx| {
                    if *over
                        && let Some(e) = &mut s.editor
                        && e.firmware_choice.is_some()
                        && e.firmware_choice != Some(fw)
                    {
                        e.firmware_choice = Some(fw);
                        cx.notify()
                    }
                }))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(e) = &mut s.editor {
                        e.draft.setup.firmware = fw;
                        e.firmware_choice = None;
                        cx.notify();
                    }
                })),
        );
    }
    view.child(reader_menu(list, 0.))
}
impl Point {
    pub fn reader_settings(&self, window: &Window, cx: &Context<Self>) -> Div {
        let Some(e) = &self.editor else {
            let art = row()
                .justify_center()
                .size(px(84.))
                .rounded_full()
                .bg(rgb(INK))
                .child(icon("book-open", DARK, 40.));
            let help = "MangaPoint makes every page the right size for your e-reader, so tell it which one you read on. Pick it from the list or enter its screen size yourself.";
            let add = preferences::action(
                cx,
                "reader-empty-add",
                "plus",
                "Add a reader",
                true,
                |s, _| s.leave_editor(Leave::Add),
            );
            let panel = col()
                .items_center()
                .text_center()
                .gap(px(14.))
                .py(px(40.))
                .px(px(32.))
                .w_full()
                .max_w(px(460.))
                .rounded(px(25.))
                .bg(rgb(SUB))
                .child(art)
                .child(
                    label("Add your first reader")
                        .text_size(px(24.))
                        .line_height(px(29.)),
                )
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .line_height(px(21.75))
                        .child(help),
                )
                .when(self.ui.add_device, |v| {
                    v.child(div().w(px(320.)).child(self.reader_adder(cx)))
                })
                .when(!self.ui.add_device, |v| v.child(add));
            return col().child(panel);
        };
        let mut chips = row().flex_wrap().gap(px(10.));
        for d in &self.settings.custom_devices {
            let id = d.id.clone();
            let active = id == e.id;
            let selector = format!("reader-{id}");
            chips = chips.child(
                button_base(cx, id.clone(), active, move |s, _| {
                    if !active {
                        s.leave_editor(Leave::Reader(id.clone()))
                    }
                })
                .debug_selector(move || selector.clone())
                .effect(Effect::Pill(active))
                .h(px(27.))
                .max_w_full()
                .text_size(px(14.5))
                .px(px(16.))
                .when(active, |e| e.font_weight(FontWeight::SEMIBOLD))
                .child(div().min_w_0().truncate().child(d.name.clone())),
            );
        }
        if self.ui.add_device {
            chips = chips.child(div().w(px(320.)).child(self.reader_adder(cx)));
        } else {
            chips = chips.child(
                button_base(cx, "reader-add", false, |s, _| s.leave_editor(Leave::Add))
                    .effect(Effect::Pill(false))
                    .debug_selector(|| "reader-add".into())
                    .text_size(px(14.5))
                    .h(px(27.))
                    .gap(px(6.))
                    .px(px(14.))
                    .bg(rgba(0))
                    .border_2()
                    .border_color(rgb(THIRD))
                    .text_color(rgb(MUTED))
                    .child(icon("plus", MUTED, 14.))
                    .child("Add device"),
            );
        }
        let info = device_profiles::known_info(&e.id);
        let setup = &e.draft.setup;
        let mut view=col().gap_0().child(chips).child(dimensions(e,window,cx))
            .child(setting_field("Color screen","Pick Color if the reader's screen shows color (Kaleido, Gallery). An EPUB or CBZ for it can then keep the pages in color; XTC and XTCH are always gray.",
                segment(cx,["No color","Color"],[!e.draft.color,e.draft.color],false,|d,i|d.color=i==1)))
            .child(setting_field("File formats","The file types this reader opens. Type one and press Enter, or pick from the list.",tags(e,cx)));
        if let Some(info) = info
            && !info.note.is_empty()
        {
            view = view.child(reader_note().child(info.note))
        }
        view = view
            .child(setting_field(
                "Firmware",
                "What the reader runs. It decides which file types it can open.",
                firmware(e, info.is_none_or(|i| i.crosspoint), cx),
            ))
            .child(setting_field(
                "Export method",
                "How files can get to this reader. Pick every way that works for it; when you export you choose which one to use. For USB, plug the reader in (drive mode) or put its SD card in this computer, and pick the drive on the Export screen.",
                segment(
                    cx,
                    ["USB", "Wi-Fi"],
                    [setup.usb, setup.wifi],
                    true,
                    |d, i| {
                        let setup = &mut d.setup;
                        if i == 0 {
                            setup.usb = !setup.usb || !setup.wifi
                        } else {
                            setup.wifi = !setup.wifi || !setup.usb
                        }
                    },
                ),
            ));
        if setup.wifi {
            let url = setup.wifi_url.clone();
            let disabled = self.busy || url.as_ref().is_none_or(|u| u.trim().is_empty());
            let testing = self.busy && self.status == "Looking…";
            let test = modal_button(
                cx,
                "reader-wifi-test",
                if testing { "Looking…" } else { "Test" },
                Tone::Normal,
                move |s, _| {
                    if !disabled && let Some(url) = &url {
                        s.send(Command::CheckWifi(url.clone()), "Looking…")
                    }
                },
            )
            .disabled(disabled);
            let warning=StyledText::new("Wi-Fi is not recommended. The files can be very large, the reader takes them very slowly (a whole series can take an hour or more), and sending too much at once can freeze the reader. It has not been tested much, so use it at your own risk. USB, or the reader's SD card in your computer, is much safer.")
                .with_highlights([(0.."Wi-Fi is not recommended.".len(),HighlightStyle{font_weight:Some(FontWeight::BOLD),..Default::default()})]);
            let input = reader_input("reader-address", "Reader address", &e.address, window, cx)
                .flex_1()
                .min_w_0();
            let help = "The address the reader shows on its screen when its Wi-Fi file transfer is on, for example http://192.168.3.3";
            view = view
                .child(reader_note().text_color(rgb(0xe3b341)).child(warning))
                .child(setting_field(
                    "Reader address",
                    help,
                    row().gap(px(8.)).child(input).child(test),
                ));
        }
        let dirty = e.draft != e.saved;
        let remove = button_base(cx, "reader-remove", false, |s, _| {
            s.pending = Some(Leave::Remove)
        })
        .debug_selector(|| "reader-remove".into())
        .text_size(px(13.775))
        .font_weight(FontWeight::MEDIUM)
        .h(px(38.))
        .px(px(18.))
        .gap(px(8.))
        .text_color(rgb(0xf08585))
        .child(icon("trash", 0xf08585, 15.))
        .child("Remove this reader")
        .tooltip(|w, cx| Tooltip::new("Series made for it keep their settings.").build(w, cx));
        let save = preferences::action(cx, "reader-save", "check", "Save", true, move |s, _| {
            if dirty {
                s.save_editor();
            }
        })
        .disabled(!dirty);
        let footer=row().mt(px(24.)).gap(px(12.)).flex_wrap().child(remove)
            .when(info.is_some(), |el| {
                el.child(
                    row()
                        .id("reset-reader")
                        .debug_selector(|| "reader-reset".into())
                        .h(px(38.))
                        .rounded_full()
                        .cursor_pointer()
                        .text_size(px(13.775)).font_weight(FontWeight::MEDIUM)
                        .px(px(18.))
                        .bg(rgb(THIRD))
                        .hover(|v| v.bg(rgb(0x52413a)))
                        .gap(px(8.))
                        .child(icon("rotate-ccw", INK, 15.))
                        .child("Reset to default")
                        .tooltip(|w,cx| Tooltip::new("Put the name, size and file settings back to how this reader comes. Nothing is kept until you press Save.").build(w,cx))
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.editor = Some(Editor::new(&s.settings, true, window, cx));
                            cx.notify()
                        })),
                )
            })
            .child(div().flex_1()).child(save);
        view.child(setting_field(
            "Folder on the reader",
            "Files go into this folder on the reader. It is made if it is not there.",
            reader_input(
                "reader-folder",
                "Folder on the reader",
                &e.folder,
                window,
                cx,
            ),
        ))
        .child(footer)
    }
}
fn reader_input(
    id: &'static str,
    label: &'static str,
    field: &Entity<InputState>,
    window: &Window,
    cx: &Context<Point>,
) -> Div {
    div()
        .debug_selector(move || id.into())
        .h(px(35.))
        .bg(rgb(SUB))
        .rounded(px(13.))
        .border_2()
        .border_color(if field.focus_handle(cx).is_focused(window) {
            rgb(INK)
        } else {
            rgba(0)
        })
        .child(
            Input::new(field)
                .aria_label(label)
                .appearance(false)
                .px(px(12.))
                .py_0()
                .text_size(px(14.5))
                .text_color(rgb(INK)),
        )
}
fn reader_note() -> Div {
    div()
        .mt(px(6.))
        .text_size(px(12.18))
        .line_height(px(18.))
        .text_color(rgb(MUTED))
}
