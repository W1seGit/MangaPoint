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
    firmware_open: bool,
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
        let mut input = |v: String, hint: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(v)
            })
        };
        let name = input(draft.name.clone(), "Reader name");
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
        let format = input(String::new(), "");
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
            firmware_open: false,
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
    fn add_format(&mut self, name: &str, window: &mut Window, cx: &mut Context<Point>) {
        let list = &mut self.draft.setup.formats;
        list.push(name.to_owned());
        list.sort_by_key(|s| FORMATS.iter().position(|v| v.eq_ignore_ascii_case(s)));
        self.format.update(cx, |v, cx| v.set_value("", window, cx));
    }
}

impl Point {
    pub fn sync_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Settings
            || self.ui.section != 0
            || self.settings.custom_devices.is_empty()
            || self.ui.add_device
        {
            self.editor = None;
            return;
        }
        if self
            .editor
            .as_ref()
            .is_some_and(|e| e.id == self.settings.device)
        {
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
        self.ui.destination = None;
        self.ui.wifi_for = None;
        self.fit_reader_output();
        self.save();
    }
    fn save_editor(&mut self) -> bool {
        let Some(e) = &self.editor else { return true };
        match apply_reader(&mut self.settings, &e.draft) {
            Ok(()) => {
                self.reader_changed();
                self.status = "Reader saved.".into();
                true
            }
            Err(error) => {
                self.status = error.to_string();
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
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(black().opacity(0.6))
                .occlude()
                .child(
                    col()
                        .rounded_2xl()
                        .bg(rgb(BG))
                        .p_6()
                        .gap_5()
                        .max_w(px(470.))
                        .child(label(title))
                        .child(body)
                        .child(
                            row()
                                .justify_end()
                                .child(
                                    button(
                                        cx,
                                        if remove { "Keep" } else { "Keep editing" },
                                        false,
                                        |s, _| s.pending = None,
                                    )
                                    .debug_selector(|| "reader-keep".into()),
                                )
                                .child(
                                    button(
                                        cx,
                                        if remove { "Remove" } else { "Discard" },
                                        false,
                                        |s, _| {
                                            if let Some(to) = s.pending.take() {
                                                s.leave_now(to)
                                            }
                                        },
                                    )
                                    .text_color(rgb(0xff9494))
                                    .debug_selector(|| "reader-discard".into()),
                                )
                                .when(!remove, |el| {
                                    el.child(
                                        button(cx, "Save", true, |s, _| {
                                            if s.save_editor()
                                                && let Some(to) = s.pending.take()
                                            {
                                                s.leave_now(to)
                                            }
                                        })
                                        .debug_selector(|| "reader-save-leave".into()),
                                    )
                                }),
                        ),
                ),
        )
    }
}
fn help(name: &'static str, tip: &'static str) -> Stateful<Div> {
    div()
        .id(name)
        .flex_none()
        .child(icon("circle-help", MUTED, 15.))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
}
fn field(name: &'static str, tip: &'static str, control: impl IntoElement) -> Div {
    row()
        .min_h(px(66.))
        .py(px(12.))
        .gap(px(28.))
        .child(
            row()
                .flex_1()
                .min_w(px(104.))
                .gap(px(6.))
                .child(div().min_w_0().child(name))
                .child(help(name, tip)),
        )
        .child(div().w(px(440.)).min_w_0().child(control))
}
fn dimensions(e: &Editor, cx: &Context<Point>) -> Div {
    let input_width = |i: usize| {
        (e.size[i].read(cx).value().len() as f32 * 13.5 + 48. + if i == 2 { 20. } else { 0. })
            .clamp(78., 135.)
    };
    let size = |i: usize| {
        let input = &e.size[i];
        let width = input_width(i);
        row()
            .debug_selector(move || ["reader-width", "reader-height", "reader-ppi"][i].into())
            .w(px(width))
            .h(px(33.))
            .gap_0()
            .pr(px(11.))
            .bg(rgb(DARK))
            .border_2()
            .border_color(rgb(INK))
            .rounded_full()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_color(white())
                    .text_size(px(23.))
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .text_size(px(24.))
                            .text_color(white())
                            .pl(px(11.))
                            .pr_0(),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(MUTED))
                    .child(if i == 2 { "ppi" } else { "in" }),
            )
    };
    let (link, color) = if e.locked {
        ("link", DARK)
    } else {
        ("unlink", INK)
    };
    let width = (e.draft.name.chars().count() as f32 * 13. + 12.).clamp(138., 470.);
    row()
        .flex_wrap()
        .gap(px(32.))
        .mt(px(25.))
        .mb(px(26.))
        .child(
            div()
                .debug_selector(|| "reader-rename".into())
                .w(px(width))
                .max_w_full()
                .font_family(PIXEL)
                .text_size(px(24.))
                .text_color(white())
                .relative()
                .when(!e.renaming, |v| {
                    v.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .truncate()
                            .child(e.draft.name.to_uppercase()),
                    )
                })
                .child(
                    Input::new(&e.name)
                        .appearance(false)
                        .text_size(px(24.))
                        .text_color(white())
                        .when(!e.renaming, |el| el.opacity(0.))
                        .px_0(),
                ),
        )
        .child(
            row()
                .gap_0()
                .flex_wrap()
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(input_width(0) - 18.))
                        .w(px(64.))
                        .h(px(33.))
                        .bg(rgb(if e.locked { INK } else { THIRD })),
                )
                .child(size(0))
                .child(
                    button_base(cx, "link", e.locked, |s, _| {
                        if let Some(e) = &mut s.editor {
                            e.locked ^= true
                        }
                    })
                    .debug_selector(|| "reader-link".into())
                    .rounded_none()
                    .px_0()
                    .h(px(33.))
                    .w(px(28.))
                    .child(icon(link, color, 18.))
                    .tooltip(|w, cx| {
                        Tooltip::new("Link width and height so changing one changes the other.")
                            .build(w, cx)
                    }),
                )
                .child(size(1))
                .child(div().ml(px(14.)).child(size(2)))
                .child(div().ml(px(6.)).child(help(
                    "ppi",
                    "Screen width and height in inches times density give the page size in pixels.",
                ))),
        )
}
fn segment(
    cx: &Context<Point>,
    names: [&'static str; 2],
    active: [bool; 2],
    multi: bool,
    change: fn(&mut ReaderDraft, usize),
) -> Div {
    let mut group = row().gap_0().rounded_full().bg(rgb(DARK)).p(px(4.));
    for (i, name) in names.into_iter().enumerate() {
        let on = active[i];
        group = group.child(
            button_base(cx, name, on, move |s, _| {
                if let Some(e) = &mut s.editor {
                    change(&mut e.draft, i)
                }
            })
            .debug_selector(move || name.into())
            .flex_1()
            .h(px(29.))
            .gap_2()
            .when(!on, |el| el.bg(rgba(0)).text_color(rgb(MUTED)))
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
        .rounded_lg()
        .border_1()
        .border_color(rgb(if e.formats_open { INK } else { THIRD }))
        .py(px(5.))
        .px_2();
    for name in &e.draft.setup.formats {
        let value = name.clone();
        tags = tags.child(
            button_base(cx, name.clone(), false, move |s, _| {
                if let Some(e) = &mut s.editor {
                    e.draft.setup.formats.retain(|f| f != &value)
                }
            })
            .px(px(10.))
            .h(px(25.))
            .gap_1()
            .text_size(px(12.))
            .child(name.clone())
            .child(icon("x", INK, 11.)),
        )
    }
    tags = tags.child(
        div()
            .min_w(px(66.))
            .flex_1()
            .debug_selector(|| "reader-format".into())
            .capture_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
                if let Some(e) = &mut s.editor
                    && event.keystroke.key == "backspace"
                    && e.format.read(cx).value().is_empty()
                {
                    e.draft.setup.formats.pop();
                    cx.stop_propagation();
                    cx.notify()
                }
            }))
            .child(Input::new(&e.format).appearance(false)),
    );
    let mut view = col().gap_1().child(tags);
    if e.formats_open {
        for choice in e.available(cx) {
            view = view.child(
                div()
                    .id(choice)
                    .rounded_md()
                    .px_3()
                    .py_1()
                    .bg(rgb(DARK))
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
            )
        }
    }
    view
}
fn firmware(e: &Editor, allow_cross: bool, cx: &Context<Point>) -> Div {
    let label = |fw| {
        if fw == Firmware::CrossPoint {
            "CrossPoint"
        } else {
            "Stock (the one it came with)"
        }
    };
    let mut menu = col().gap_1().child(
        button_base(cx, "firmware", false, |s, _| {
            if let Some(e) = &mut s.editor {
                e.firmware_open ^= true
            }
        })
        .rounded_lg()
        .h(px(37.))
        .bg(rgb(SUB))
        .justify_between()
        .child(label(e.draft.setup.firmware))
        .child(icon("chevron-down", INK, 15.)),
    );
    if e.firmware_open {
        for fw in [Firmware::CrossPoint, Firmware::Stock] {
            if !allow_cross && fw == Firmware::CrossPoint {
                continue;
            }
            menu = menu.child(
                button(cx, label(fw), e.draft.setup.firmware == fw, move |s, _| {
                    if let Some(e) = &mut s.editor {
                        e.draft.setup.firmware = fw;
                        e.firmware_open = false;
                    }
                })
                .rounded_lg()
                .justify_start(),
            )
        }
    }
    menu
}
impl Point {
    pub fn reader_settings(&self, cx: &Context<Self>) -> Div {
        if self.ui.add_device {
            return col()
                .items_center()
                .child(div().w(px(340.)).child(self.reader_adder(cx)))
                .child(button(cx, "Close", false, |s, _| s.ui.add_device = false));
        }
        let Some(e) = &self.editor else {
            return col().items_center().text_center().gap_5().py(px(55.))
                .child(icon("book-open",INK,40.)).child(label("Add your first reader"))
                .child(div().max_w(px(440.)).text_color(rgb(MUTED)).child("MangaPoint makes every page the right size for your e-reader, so tell it which one you read on. Pick it from the list or enter its screen size yourself."))
                .child(button_base(cx,"reader-empty-add",true,|s,_|s.leave_editor(Leave::Add)).debug_selector(||"reader-empty-add".into()).gap_2().child(icon("plus",DARK,16.)).child("Add a reader"));
        };
        let mut chips = row().flex_wrap().gap(px(10.));
        for d in &self.settings.custom_devices {
            let id = d.id.clone();
            let active = id == e.id;
            chips = chips.child(
                button_base(cx, id.clone(), active, move |s, _| {
                    if !active {
                        s.leave_editor(Leave::Reader(id.clone()))
                    }
                })
                .h(px(28.))
                .child(d.name.clone()),
            );
        }
        chips = chips.child(
            button_base(cx, "reader-add", false, |s, _| s.leave_editor(Leave::Add))
                .h(px(28.))
                .gap(px(6.))
                .bg(rgba(0))
                .border_2()
                .border_color(rgb(THIRD))
                .text_color(rgb(MUTED))
                .child(icon("plus", MUTED, 14.))
                .child("Add device"),
        );
        let info = device_profiles::known_info(&e.id);
        let setup = &e.draft.setup;
        let mut view=col().gap_0().child(chips).child(dimensions(e,cx))
            .child(field("Color screen","A color reader can keep color pages in EPUB and CBZ. XTC and XTCH are always gray.",
                segment(cx,["No color","Color"],[!e.draft.color,e.draft.color],false,|d,i|d.color=i==1)))
            .child(field("File formats","The file types this reader opens. Type one and press Enter, or pick from the list.",tags(e,cx)));
        if let Some(info) = info
            && !info.note.is_empty()
        {
            view = view.child(div().text_sm().text_color(rgb(MUTED)).child(info.note))
        }
        view = view
            .child(field(
                "Firmware",
                "What the reader runs. It decides which file types it can open.",
                firmware(e, info.is_none_or(|i| i.crosspoint), cx),
            ))
            .child(field(
                "Export method",
                "Pick every way you can send files to this reader. Choose one when exporting.",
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
            view=view.child(div().text_sm().text_color(rgb(0xefbc85)).child("Wi-Fi is not recommended. The files can be very large, the reader takes them very slowly (a whole series can take an hour or more), and sending too much at once can freeze the reader. It has not been tested much, so use it at your own risk. USB, or the reader's SD card in your computer, is much safer."))
                .child(field("Reader address","Enter the address the reader shows when Wi-Fi file transfer is on.",
                    row().child(div().flex_1().min_w_0().child(Input::new(&e.address))).child(
                        button(cx,"Test",false,move|s,_|if let Some(url)=&url{s.send(Command::CheckWifi(url.clone()),"Looking…")})
                        .when(self.busy||setup.wifi_url.is_none(),|v|v.opacity(0.45)))));
        }
        let dirty = e.draft != e.saved;
        let footer = row()
            .mt(px(24.))
            .flex_wrap()
            .child(
                button_base(cx, "reader-remove", false, |s, _| {
                    s.pending = Some(Leave::Remove)
                })
                .debug_selector(|| "reader-remove".into())
                .h(px(38.))
                .gap_2()
                .text_color(rgb(0xff9494))
                .child(icon("trash", 0xff9494, 15.))
                .child("Remove this reader"),
            )
            .when(info.is_some(), |el| {
                el.child(
                    div()
                        .id("reset-reader")
                        .debug_selector(|| "reader-reset".into())
                        .flex()
                        .items_center()
                        .h(px(38.))
                        .rounded_full()
                        .cursor_pointer()
                        .px_4()
                        .bg(rgb(THIRD))
                        .hover(|v| v.bg(rgb(0x52413a)))
                        .gap_2()
                        .child(icon("rotate-ccw", INK, 15.))
                        .child("Reset to default")
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.editor = Some(Editor::new(&s.settings, true, window, cx));
                            cx.notify()
                        })),
                )
            })
            .child(div().flex_1())
            .child(
                button_base(cx, "reader-save", true, move |s, _| {
                    if dirty {
                        s.save_editor();
                    }
                })
                .debug_selector(|| "reader-save".into())
                .h(px(38.))
                .gap_2()
                .when(!dirty, |el| el.opacity(0.45).cursor_default())
                .child(icon("check", DARK, 16.))
                .child("Save"),
            );
        view.child(field(
            "Folder on the reader",
            "Files go into this folder on the reader. It is made if it is not there.",
            div()
                .debug_selector(|| "reader-folder".into())
                .child(Input::new(&e.folder)),
        ))
        .child(footer)
    }
}
