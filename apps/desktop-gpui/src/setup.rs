//! First-run navigation remembers the furthest step reached, even while looking back.
use super::*;
use illustrations::icon;
use library::SetupStep::{self, Done, Engine};
use scene::*;
const MUTED: u32 = 0x817f7f;
const STEPS: [SetupStep; 4] = [Engine, SetupStep::Sources, SetupStep::Reader, Done];

fn index(step: SetupStep) -> usize {
    STEPS.iter().position(|s| *s == step).unwrap()
}

pub fn load_settings(paths: &library::AppPaths) -> library::Settings {
    let mut settings = library::JsonFile::<library::Settings>::new(paths.settings_file()).load();
    settings.list_old_readers();
    // Native builds predating this flow wrote the default Engine step even after importing.
    if settings.setup_step == Engine && paths.library_file().is_file() {
        settings.setup_step = Done;
    }
    if std::env::args().any(|a| a == "--onboarding")
        || std::env::var_os("MANGAPOINT_ONBOARDING").is_some()
    {
        settings.setup_step = Engine;
    }
    #[cfg(debug_assertions)]
    if std::env::var_os("MANGAPOINT_NATIVE_SMOKE").is_some()
        && std::env::var_os("MANGAPOINT_HOME").is_some()
    {
        settings.setup_step = Done;
    }
    settings
}
pub struct Setup {
    pub step: SetupStep,
    slide: Option<(SetupStep, u64)>,
    entered: Option<Instant>,
    source_scroll: ScrollHandle,
    pub highlight: usize,
    pub picker_focused: bool,
    added: Option<Instant>,
    pub list: ScrollHandle,
    pub(super) focus: bool,
    pub browser_prompt: Option<&'static str>,
}
impl Setup {
    pub fn new(step: SetupStep) -> Self {
        Self {
            step,
            slide: None,
            entered: None,
            source_scroll: Default::default(),
            highlight: 0,
            picker_focused: false,
            added: None,
            list: ScrollHandle::new(),
            focus: step == SetupStep::Reader,
            browser_prompt: None,
        }
    }
    pub fn active(&self) -> bool {
        self.step != Done
    }
    pub fn next_frame(&self, ms: u64) -> u64 {
        if self.step == SetupStep::Sources {
            let blink = ms % 7000;
            (3000 - ms % 3000).min(if blink < 6440 {
                6440 - blink
            } else if blink < 6720 {
                6720 - blink
            } else {
                7000 - blink
            })
        } else {
            (500 - ms % 500).min(700 - ms % 700).min(200 - ms % 200)
        }
    }
}
fn help(text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(MUTED))
        .text_center()
        .text_size(px(14.5))
        .line_height(px(21.))
        .max_w(px(604.))
        .mb(px(10.))
        .child(text.into())
}
fn heading(text: &'static str) -> Div {
    label(text)
        .text_center()
        .text_size(px(27.55))
        .line_height(px(33.))
        .mb(px(4.))
}
fn step_body() -> Div {
    col().w_full().items_center().gap_0().flex_none()
}
fn action(
    cx: &Context<Point>,
    name: &'static str,
    icon_name: &'static str,
    primary: bool,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    let install = name == "Install the engine";
    let glyph = icon(
        icon_name,
        if primary { DARK } else { MUTED },
        if install { 16. } else { 15. },
    );
    let b = button_base(cx, name, primary, click)
        .debug_selector(|| format!("setup-{name}"))
        .gap(px(8.))
        .h(px(38.))
        .px(px(18.))
        .text_size(px(13.775))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        });
    if name == "Back" {
        b.bg(transparent_black())
            .text_color(rgb(MUTED))
            .child(glyph)
            .child(name)
    } else if install {
        b.child(glyph)
            .child(name)
            .w_full()
            .h(px(44.))
            .mt(px(22.))
            .px(px(22.))
            .text_size(px(14.5))
    } else {
        b.child(name).child(glyph)
    }
}

fn chip(text: &'static str, color: u32) -> Div {
    row()
        .rounded_full()
        .bg(rgb(THIRD))
        .px(px(8.))
        .h(px(16.))
        .text_size(px(11.31))
        .line_height(px(14.))
        .text_color(rgb(color))
        .child(text)
}

impl Point {
    fn change_step(&mut self, forward: bool, cx: &Context<Self>) {
        let previous = self.setup.step;
        if self.busy
            || self.setup.slide.is_some()
            || (previous == Engine && (self.boot != BootState::Ready || !forward))
            || previous == Done
        {
            return;
        }
        let next = STEPS[if forward {
            index(previous) + 1
        } else {
            index(previous) - 1
        }];
        if previous == SetupStep::Sources && forward && self.offers.iter().any(|o| o.installed) {
            let _ = self
                .tx
                .try_send((Command::FinishSources, CancelFlag::new()));
        }
        if index(next) > index(self.settings.setup_step) {
            self.settings.setup_step = next;
            self.save();
        }
        self.setup.step = next;
        self.setup.browser_prompt = None;
        self.setup.focus = next == SetupStep::Reader;
        self.status.clear();
        let previous_ms = self.sprite_time();
        self.started = Instant::now();
        self.setup.entered = Some(cx.background_executor().now());
        self.setup.added = None;
        if next == Done {
            self.go(Search);
            return;
        }
        if self.settings.animations == library::Animations::Clean {
            self.setup.slide = Some((previous, previous_ms));
        }
        if next == SetupStep::Sources {
            self.setup.source_scroll = ScrollHandle::new();
        }
        if next == SetupStep::Sources && self.offers.is_empty() {
            self.send(Command::Sources(None), "Loading sources…");
        }
    }

    fn engine_step(&self, cx: &Context<Self>) -> Div {
        let body = step_body().max_w(px(1184.));
        match &self.boot {
            BootState::Starting { message, .. } => body
                .child(heading("Getting the engine ready"))
                .child(help(message.clone()).max_w(px(480.)))
                .child(
                    self.engine_meter()
                        .w(px(320.))
                        .max_w_full()
                        .mt(px(4.))
                        .mb(px(10.)),
                )
                .child(
                    help("This only happens once. You can leave the window open and come back.")
                        .max_w(px(480.))
                        .text_size(px(12.47))
                        .line_height(px(18.)),
                ),
            BootState::Ready => body
                .child(heading("The engine is ready"))
                .child(help("Nothing more to install.")),
            _ => {
                let folder = service::paths().suwayomi_dir().display().to_string();
                let text = concat!(
                    "MangaPoint finds manga and downloads chapters through a helper program, the catalog engine (Suwayomi). ",
                    "Searching and downloading cannot work without it. It is a one-time 340 MB download from GitHub, ",
                    "kept in MangaPoint’s own folder, that only runs while the app is open."
                );
                body.child(heading("Install the catalog engine"))
                    .child(help(text).max_w(px(484.)).id("engine-location").tooltip(
                        move |w, cx| {
                            gpui_component::tooltip::Tooltip::new(folder.clone()).build(w, cx)
                        },
                    ))
                    .child(action(
                        cx,
                        "Install the engine",
                        "download",
                        true,
                        |s, _| s.start_engine(),
                    ))
            }
        }
    }

    fn setup_offer(&self, offer: &sources::Offer, cx: &Context<Self>) -> Stateful<Div> {
        let source = offer.default;
        let id = source.id;
        let browser = source.requires == sources::Requires::Browser;
        let title = row()
            .gap(px(10.))
            .flex_wrap()
            .child(
                div()
                    .text_size(px(14.79))
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(18.))
                    .child(source.name),
            )
            .when(browser, |el| {
                el.child(chip("needs browser support", 0xe3b341))
            })
            .when(offer.installed, |el| el.child(chip("installed", 0x7fd18b)))
            .when(
                offer.choice == Some(library::Choice::Skip) && !offer.installed,
                |el| el.child(chip("skipped", INK)),
            )
            .when(!offer.available, |el| {
                el.child(chip("not offered right now", 0xf08585))
            });
        row()
            .id(id)
            .px(px(12.))
            .py(px(12.))
            .gap(px(16.))
            .hover(|el| el.bg(rgb(SUB)))
            .rounded(px(10.))
            .child(
                col().min_w_0().flex_1().gap(px(4.)).child(title).child(
                    div()
                        .text_size(px(12.47))
                        .line_height(px(15.))
                        .text_color(rgb(MUTED))
                        .child(source.description),
                ),
            )
            .when(offer.available && !offer.installed, |el| {
                el.child(
                    button_base(cx, "install", true, move |s, _| {
                        if s.busy {
                            return;
                        }
                        if browser && !s.settings.browser_support {
                            s.setup.browser_prompt = Some(id);
                        } else {
                            s.send(Command::Sources(Some((id.into(), true))), "Installing…");
                        }
                    })
                    .debug_selector(move || format!("setup-install-{id}"))
                    .gap(px(8.))
                    .h(px(34.))
                    .px(px(16.))
                    .text_size(px(13.05))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon("download", DARK, 15.))
                    .child("Install"),
                )
            })
    }

    fn source_choices(&self, h: f32, cx: &Context<Self>) -> Div {
        let pending = self.offers.iter().any(service::recommended_offer);
        let label = if self.busy && !self.offers.is_empty() {
            "Installing…"
        } else if pending || self.offers.is_empty() {
            "Install all recommended"
        } else if self.offers.iter().any(|o| o.installed) {
            "All recommended sources are installed"
        } else {
            "Nothing left to install"
        };
        let button = preferences::action(
            cx,
            "setup-all",
            if pending || self.busy {
                "download"
            } else {
                "check"
            },
            label,
            false,
            |s, _| {
                if !s.busy && s.offers.iter().any(service::recommended_offer) {
                    s.send(Command::InstallRecommended, "Installing…");
                }
            },
        )
        .w_full()
        .h(px(40.))
        .when(!pending || self.busy, |el| {
            el.opacity(0.45).cursor_default()
        });
        let body = step_body().max_w(px(780.)).mt(px(16.)).child(button);
        if self.offers.is_empty() {
            return body.child(if self.busy {
                row()
                    .mt(px(16.))
                    .child(illustrations::loader(self.sprite_time(), 40.))
                    .child("Loading sources…")
            } else {
                row().mt(px(16.)).child(preferences::action(
                    cx,
                    "retry-setup",
                    "refresh-cw",
                    "Retry loading sources",
                    false,
                    |s, _| s.send(Command::Sources(None), "Loading sources…"),
                ))
            });
        }
        let height = (h - 600.)
            .clamp(180., 340.)
            .min(61. * self.offers.len() as f32);
        let scroll = &self.setup.source_scroll;
        let list = div()
            .id("setup-sources")
            .debug_selector(|| "setup-sources".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .pr(px(if self.offers.len() as f32 * 61. > height {
                16.
            } else {
                4.
            }))
            .when(cfg!(target_os = "linux"), |e| e.line_height(px(46.3)))
            .children(self.offers.iter().map(|offer| self.setup_offer(offer, cx)));
        let bar = gpui_component::scroll::Scrollbar::vertical(scroll).id("setup-scrollbar");
        body.child(
            div()
                .w_full()
                .mt(px(6.))
                .h(px(height))
                .relative()
                .child(list)
                .child(div().absolute().inset_0().child(styled_scrollbar(bar))),
        )
    }
    fn picked_readers(&self, window: &Window, cx: &Context<Self>) -> Div {
        let readers = self.settings.devices();
        let since = self.setup.added.map_or(1., |at| {
            cx.background_executor()
                .now()
                .duration_since(at)
                .as_secs_f32()
        });
        let mut row_of_pills = row()
            .gap(px(10.))
            .justify_center()
            .flex_wrap()
            .w_full()
            .pt(px(12.))
            .pb(px(2.));
        let animated = self.settings.animations == library::Animations::Clean;
        let first = readers.len() == 1;
        let mut holder = div().w(px(340.)).mt(px(6.)).overflow_hidden();
        if readers.is_empty() {
            return holder.h_0();
        }
        if first && since < 0.32 {
            holder = holder.h(px(41. * ease(since / 0.32, [0.2, 0.8, 0.2, 1.])));
        }
        let enter = self.setup.entered.map_or(1., |at| {
            cx.background_executor()
                .now()
                .duration_since(at)
                .as_secs_f32()
        });
        for (i, d) in readers.iter().enumerate() {
            let age = if i + 1 == readers.len() {
                since.min(enter)
            } else {
                enter
            };
            let p = if animated {
                ease(age / 0.34, [0.2, 0.9, 0.3, 1.2])
            } else {
                1.
            };
            let scale = 0.85 + 0.15 * p;
            // Reserve the pill's final line box so its bounce never changes
            // which other readers fit beside it.
            let text: SharedString = d.name.clone().into();
            let mut run = window.text_style().to_run(text.len());
            run.font = font("Inter");
            run.font.weight = FontWeight::SEMIBOLD;
            let width = (f32::from(
                window
                    .text_system()
                    .shape_line(text.clone(), px(14.5), &[run], None)
                    .width,
            ) + 51.)
                .ceil()
                .min(340.);
            row_of_pills = row_of_pills.child(
                row()
                    .debug_selector(move || format!("picked-reader-{i}"))
                    .justify_center()
                    .w(px(width))
                    .h(px(27.))
                    .child(
                        row()
                            .gap(px(6. * scale))
                            .justify_center()
                            .rounded_full()
                            .w(px(width * scale))
                            .flex_none()
                            .h(px(27. * scale))
                            .text_size(px(14.5 * scale))
                            .line_height(px(17. * scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(rgb(INK))
                            .text_color(rgb(DARK))
                            .opacity(p.clamp(0., 1.))
                            .relative()
                            .top(px((1. - p) * 10.))
                            .child(icon("check", DARK, 13. * scale).flex_none())
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .max_w(px((width - 49.) * scale))
                                    .child(text),
                            ),
                    ),
            );
        }
        holder.child(row_of_pills)
    }

    fn step_contents(
        &self,
        step: SetupStep,
        ms: u64,
        h: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = match step {
            Engine => step_body()
                .child(illustrations::walker(ms, 520.).mb(px(8.)))
                .child(self.engine_step(cx)),
            SetupStep::Sources => {
                let intro = concat!(
                    "Sources are the websites MangaPoint searches. Pick the ones you want; you can change this any time in Sources. ",
                    "These all passed our full test (search, chapters and page images) when we last checked."
                );
                step_body()
                    .child(illustrations::browsing(ms, 520.).mb(px(14.)))
                    .child(heading("Choose your sources"))
                    .child(help(intro))
                    .child(self.source_choices(h, cx))
            }
            SetupStep::Reader => {
                let intro = concat!(
                    "Pages are made at the size of your reader’s screen. Search for it, or type a name to add one of your own. ",
                    "You can add, change or remove readers any time in Settings."
                );
                step_body()
                    .child(illustrations::walker(ms, 520.).mb(px(20.)))
                    .child(heading("Choose your reader"))
                    .child(help(intro))
                    .child(self.picked_readers(window, cx))
                    .child(
                        div()
                            .w(px(340.))
                            .mt(px(12.))
                            .min_h(px(300.))
                            .child(self.reader_adder(cx)),
                    )
            }
            Done => div(),
        };
        if !self.busy && !self.status.is_empty() && step == self.setup.step {
            body = body.child(help(self.status.clone()).text_color(rgb(0xf39a83)));
        }
        body
    }

    fn setup_browser_prompt(&self, id: &'static str, cx: &Context<Self>) -> Div {
        self.confirmation(
            "Turn on browser support?",
            catalog::browser::ENABLE_PROMPT,
            modal_actions()
                .child(modal_button(
                    cx,
                    "setup-browser-cancel",
                    "Not now",
                    Tone::Normal,
                    |s, _| s.setup.browser_prompt = None,
                ))
                .child(modal_button(
                    cx,
                    "setup-browser-confirm",
                    "Turn on",
                    Tone::Primary,
                    move |s, _| {
                        if s.busy {
                            return;
                        }
                        s.setup.browser_prompt = None;
                        s.settings.browser_support = true;
                        s.save_settings();
                        s.send(Command::Sources(Some((id.into(), true))), "Installing…");
                    },
                )),
        )
    }
    pub fn onboarding(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let step = self.setup.step;
        let full = self.settings.animations == library::Animations::Clean;
        let now = cx.background_executor().now();
        let entered = *self.setup.entered.get_or_insert(now);
        let age = now.duration_since(entered).as_secs_f32();
        let elapsed = if full { age / 0.6 } else { 1. };
        if elapsed >= 1. {
            self.setup.slide = None;
        }
        if elapsed < 1.
            || self
                .setup
                .added
                .is_some_and(|at| now.duration_since(at).as_secs_f32() < 0.34)
            || (full
                && step == Engine
                && matches!(self.boot, BootState::Starting { percent: None, .. }))
        {
            window.request_animation_frame();
        }
        if self.setup.focus && !self.settings.custom_devices.is_empty() {
            if full && age < 0.7 {
                window.request_animation_frame();
            } else {
                self.setup.focus = false;
                window.focus(&self.device_query.focus_handle(cx), cx);
            }
        }
        let ms = self.sprite_time();
        let area = |screen: SetupStep, x: f32, ms: u64| {
            let width = w.min(1240.);
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(width))
                .left(px((w - width) * 0.5 + x))
                .id(("step", index(screen)))
                .overflow_y_scroll()
                .overflow_x_hidden()
                .child(
                    col()
                        .min_h_full()
                        .items_center()
                        .justify_center()
                        .px(px(28.))
                        .pt(px(28.))
                        .pb(px(12.))
                        .child(self.step_contents(screen, ms, h, window, cx)),
                )
        };
        let mut stage = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden();
        let dir = if self
            .setup
            .slide
            .is_some_and(|(previous, _)| index(previous) > index(step))
        {
            -1.
        } else {
            1.
        };
        let p = ease(elapsed, [0.65, 0., 0.35, 1.]);
        if let Some((previous, offset)) = self.setup.slide {
            stage = stage.child(area(previous, -w * dir * p, offset + ms));
        }
        stage = stage
            .child(area(step, w * dir * (1. - p), ms))
            .when(self.setup.slide.is_some(), |el| {
                el.child(div().absolute().inset_0().occlude())
            });
        let mut nav = row()
            .w_full()
            .max_w(px(1240.))
            .px(px(28.))
            .pt(px(14.))
            .pb(px(26.))
            .flex_none();
        if step != Engine {
            nav = nav.child(action(cx, "Back", "arrow-left", false, |s, cx| {
                s.change_step(false, cx)
            }));
        }
        nav = nav.child(div().flex_1());
        if step != Engine || self.boot == BootState::Ready {
            let end = step == SetupStep::Reader;
            nav = nav.child(action(
                cx,
                if end { "Finish" } else { "Next" },
                if end { "check" } else { "chevron-right" },
                true,
                |s, cx| s.change_step(true, cx),
            ));
        }
        col()
            .size_full()
            .gap_0()
            .bg(rgb(BG))
            .font_family("Inter")
            .text_color(rgb(INK))
            .text_size(px(14.5))
            .track_focus(&self.page_focus)
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && s.setup.browser_prompt.take().is_some() {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(stage)
            .child(div().flex().justify_center().child(nav))
            .when_some(self.setup.browser_prompt, |el, id| {
                el.child(self.setup_browser_prompt(id, cx))
            })
    }
}

#[derive(Clone)]
enum Pick {
    Known(device_profiles::DeviceProfile),
    Custom(String),
}
fn choices(query: &str, settings: &library::Settings) -> Vec<Pick> {
    let q = query.trim();
    let mut rows: Vec<_> = profiles::known_matches(q, &settings.devices())
        .into_iter()
        .map(Pick::Known)
        .collect();
    if !q.is_empty()
        && !device_profiles::builtin()
            .iter()
            .any(|d| d.name.eq_ignore_ascii_case(q))
    {
        rows.push(Pick::Custom(q.to_owned()));
    }
    rows
}
impl Point {
    fn choose_reader(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let result = match pick {
            Pick::Known(reader) => profiles::add_known(&mut self.settings, reader),
            Pick::Custom(name) => profiles::add_custom(&mut self.settings, &name),
        };
        match result {
            Ok(_) => {
                self.reader_changed();
                if self.settings.animations == library::Animations::Clean && self.setup.active() {
                    self.setup.added = Some(cx.background_executor().now());
                }
                self.close_reader_adder(window, cx);
                self.status.clear();
            }
            Err(error) => self.status = error.to_string(),
        }
        cx.notify();
    }
    pub fn reader_adder(&self, cx: &Context<Self>) -> Div {
        let open = self.setup.picker_focused
            || (self.setup.active() && self.settings.custom_devices.is_empty());
        let setup = self.setup.active();
        let mut picker = col()
            .gap_0()
            .relative()
            .debug_selector(|| "reader-picker".into())
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                let key = e.keystroke.key.as_str();
                if !matches!(key, "enter" | "up" | "down" | "tab" | "escape") {
                    return;
                }
                let options = choices(&s.device_query.read(cx).value(), &s.settings);
                let n = options.len();
                match key {
                    "enter" => {
                        if let Some(pick) = options.get(s.setup.highlight) {
                            s.choose_reader(pick.clone(), window, cx)
                        }
                    }
                    "up" | "down" | "tab" if n > 0 => {
                        let back = key == "up" || (key == "tab" && e.keystroke.modifiers.shift);
                        s.setup.highlight = (s.setup.highlight + if back { n - 1 } else { 1 }) % n;
                        s.setup.list.scroll_to_item(s.setup.highlight);
                    }
                    "escape" => s.close_reader_adder(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify()
            }))
            .child(
                row()
                    .px(px(12.))
                    .gap(px(8.))
                    .h(px(38.))
                    .rounded_full()
                    .bg(rgb(SUB))
                    .border_2()
                    .border_color(rgb(if self.setup.picker_focused { INK } else { SUB }))
                    .child(icon("search", MUTED, 15.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(|| "reader-name".into())
                            .child(
                                Input::new(&self.device_query)
                                    .appearance(false)
                                    .px_0()
                                    .text_color(rgb(INK))
                                    .text_size(px(14.5)),
                            ),
                    ),
            );
        if !open {
            return picker;
        }
        let options = choices(&self.device_query.read(cx).value(), &self.settings);
        let mut list = col()
            .gap_0()
            .w(px(if setup { 340. } else { 320. }))
            .p(px(5.))
            .rounded(px(18.))
            .bg(rgb(DARK))
            .when(self.setup.list.max_offset().y > px(0.), |el| el.pr(px(17.)))
            .id("known-readers")
            .debug_selector(|| "reader-options".into())
            .max_h(px(280.))
            .border_1()
            .border_color(rgb(0x292929))
            .shadow(vec![BoxShadow {
                inset: false,
                color: rgba(0x00000099).into(),
                offset: point(px(0.), px(12.)),
                // GPUI uses the Gaussian sigma. The reference blur diameter is 34px.
                blur_radius: px(17.),
                spread_radius: px(0.),
            }])
            .occlude()
            .overflow_y_scroll()
            .track_scroll(&self.setup.list);
        if options.is_empty() {
            list = list.child(
                div()
                    .p(px(10.))
                    .text_color(rgb(MUTED))
                    .text_size(px(12.325))
                    .child("Every known reader is added. Type a name to make your own."),
            );
        }
        for (i, pick) in options.into_iter().enumerate() {
            let (name, detail, glyph) = match &pick {
                Pick::Known(reader) => (
                    reader.name.clone(),
                    Some(reader.inches_label()),
                    "hard-drive",
                ),
                Pick::Custom(name) => (format!("Create “{name}” as your own reader"), None, "plus"),
            };
            let active = i == self.setup.highlight;
            let ink = if active || detail.is_some() {
                INK
            } else {
                MUTED
            };
            list = list.child(
                row()
                    .id(("reader-choice", i))
                    .debug_selector(move || format!("reader-choice-{i}"))
                    .min_h(px(35.))
                    .py(px(9.))
                    .flex_none()
                    .px(px(10.))
                    .gap(px(10.))
                    .line_height(px(17.))
                    .text_size(px(14.5))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_color(rgb(ink))
                    .when(active, |el| el.bg(rgb(THIRD)))
                    .child(icon(glyph, ink, 15.).flex_none())
                    .child(div().flex_1().min_w_0().child(name))
                    .when_some(detail, |v, detail| {
                        v.child(
                            div()
                                .text_size(px(11.6))
                                .text_color(rgb(MUTED))
                                .child(detail),
                        )
                    })
                    .on_hover(cx.listener(move |s, over, _, cx| {
                        if *over && s.setup.highlight != i {
                            s.setup.highlight = i;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, window, cx| {
                            window.prevent_default();
                            s.choose_reader(pick.clone(), window, cx)
                        }),
                    ),
            );
        }
        let bar = gpui_component::scroll::Scrollbar::vertical(&self.setup.list)
            .id("reader-picker-scroll");
        let menu = div()
            .relative()
            .w(px(if setup { 340. } else { 320. }))
            .child(list)
            .child(div().absolute().inset_0().child(styled_scrollbar(bar)));
        // Keep the list off the layout path. An open picker must not move
        // the centered page or escape the animation clip when sliding away.
        if setup {
            picker = picker.child(menu.absolute().top(px(44.)).left_0());
        } else {
            picker = picker.child(reader_menu(menu, 6.));
        }
        picker
    }

    pub fn close_reader_adder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.device_query
            .update(cx, |v, cx| v.set_value("", window, cx));
        self.setup.picker_focused = false;
        self.setup.focus = false;
        self.setup.highlight = 0;
        self.setup.list.scroll_to_item(0);
        self.ui.add_device = false;
        window.blur(cx);
    }
}
