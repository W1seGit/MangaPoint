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
    slide: Option<(SetupStep, Instant)>,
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
        .text_size(px(15.))
        .line_height(px(21.75))
        .max_w(px(600.))
        .child(text.into())
}
fn heading(text: &'static str) -> Div {
    label(text)
        .text_center()
        .text_size(px(28.5))
        .line_height(px(34.))
}
fn step_body() -> Div {
    col().w_full().items_center().gap_2()
}
fn action(
    cx: &Context<Point>,
    name: &'static str,
    icon_name: &'static str,
    primary: bool,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    let i = icon(icon_name, if primary { DARK } else { INK }, 15.);
    let mut b = button_base(cx, name, primary, click)
        .debug_selector(|| format!("setup-{name}"))
        .gap_2()
        .h(px(38.))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD);
    if name == "Back" {
        b = b.bg(transparent_black()).child(i).child(name)
    } else if name == "Install the engine" {
        b = b
            .child(i)
            .child(name)
            .w_full()
            .h(px(44.))
            .mt(px(28.))
            .px(px(22.))
    } else {
        b = b.child(name).child(i)
    }
    b
}
impl Point {
    fn change_step(&mut self, forward: bool) {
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
        self.started = Instant::now();
        if next == Done {
            self.go(Search);
            return;
        }
        if self.settings.animations == library::Animations::Clean {
            self.setup.slide = Some((previous, self.started));
        }
        if next == SetupStep::Sources && self.offers.is_empty() {
            self.send(Command::Sources(None), "Loading sources…");
        }
    }

    fn engine_step(&self, cx: &Context<Self>) -> Div {
        let mut body = step_body().max_w(px(1184.)).gap_1();
        if let BootState::Starting { message, percent } = &self.boot {
            body = body
                .child(heading("Getting the engine ready"))
                .child(help(message.clone()));
            if let Some(percent) = *percent {
                body = body.child(
                    div()
                        .w(px(320.))
                        .max_w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(rgb(SUB))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(INK))
                                .w(relative(percent as f32 / 100.)),
                        ),
                );
            }
            body.child(
                help("This only happens once. You can leave the window open and come back.")
                    .text_sm(),
            )
        } else if self.boot == BootState::Ready {
            body.child(heading("The engine is ready"))
                .child(help("Nothing more to install."))
        } else {
            body.child(heading("Install the catalog engine"))
             .child(help("MangaPoint finds manga and downloads chapters through a helper program, the catalog engine (Suwayomi). Searching and downloading cannot work without it. It is a one-time 340 MB download from GitHub, kept in MangaPoint’s own folder, that only runs while the app is open.").max_w(px(480.)))
             .child(action(cx,"Install the engine","download",true,|s,_|{
                 s.start_engine()
             }))
        }
    }

    pub fn source_choices(&self, onboarding: bool, height: f32, cx: &Context<Self>) -> Div {
        let mut body = col().gap_2().w_full().max_w(px(780.));
        if self.offers.is_empty() {
            if self.busy {
                return body.child(help(self.status.clone()));
            }
            return body.child(button(cx, "Retry loading sources", false, |s, _| {
                s.send(Command::Sources(None), "Loading sources…")
            }));
        }
        let pending = self.offers.iter().any(service::recommended_offer);
        let name = if self.busy {
            self.status.clone()
        } else if pending {
            "Install all recommended".into()
        } else if self.offers.iter().any(|o| o.installed) {
            "All recommended sources are installed".into()
        } else {
            "Nothing left to install".into()
        };
        body = body.child(
            button(cx, name, false, |s, _| {
                if s.offers.iter().any(service::recommended_offer) {
                    s.send(Command::InstallRecommended, "Installing…");
                }
            })
            .h(px(40.))
            .when(!pending || self.busy, |el| el.opacity(0.55)),
        );
        if let Some(id) = self.setup.browser_prompt {
            body=body.child(col().p_4().rounded_xl().bg(rgb(SUB))
                .child("This source needs browser support. Enable it and restart the catalog engine to install this source?")
                .child(row().child(button(cx,"Cancel",false,|s,_|s.setup.browser_prompt=None))
                .child(button(cx,"Enable and install",true,move |s,_|{
                    if s.busy{return;}
                    s.setup.browser_prompt=None;
                    s.settings.browser_support=true;s.save();
                    s.send(Command::Sources(Some((id.into(),true))),"Installing…")
                }))));
        }
        let mut rows = col().gap_0();
        for offer in self.offers.iter().filter(|o| onboarding || !o.installed) {
            let installed = offer.installed;
            let src = offer.default;
            let browser = src.requires == sources::Requires::Browser;
            let badge = if installed {
                "Installed"
            } else if !offer.available {
                "Not offered right now"
            } else if offer.choice == Some(library::Choice::Skip) {
                "Skipped"
            } else {
                ""
            };
            rows = rows.child(
                row()
                    .id(src.id)
                    .p_3()
                    .gap_4()
                    .rounded_lg()
                    .hover(|e| e.bg(rgb(DARK)))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                row()
                                    .flex_wrap()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(src.name))
                                    .when(browser, |r| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0xdeb474))
                                                .child("Needs browser support"),
                                        )
                                    })
                                    .when(!badge.is_empty(), |r| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .rounded_full()
                                                .px_2()
                                                .bg(rgb(SUB))
                                                .child(badge),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child(src.description),
                            ),
                    )
                    .when(
                        (!installed && offer.available) || (installed && !onboarding),
                        |r| {
                            r.child(
                                button(
                                    cx,
                                    if installed { "Remove" } else { "Install" },
                                    !installed,
                                    move |s, _| {
                                        if s.busy {
                                            return;
                                        }
                                        if !installed && browser && !s.settings.browser_support {
                                            s.setup.browser_prompt = Some(src.id);
                                            return;
                                        }
                                        s.send(
                                            Command::Sources(Some((src.id.into(), !installed))),
                                            "Updating sources…",
                                        )
                                    },
                                )
                                .when(self.busy, |e| e.opacity(0.5)),
                            )
                        },
                    ),
            );
        }
        if onboarding {
            body.child(
                div()
                    .id("setup-sources")
                    .max_h(px((height - 600.).clamp(180., 340.)))
                    .overflow_y_scroll()
                    .child(rows),
            )
        } else {
            body.child(rows)
        }
    }

    fn step_contents(&self, step: SetupStep, ms: u64, h: f32, cx: &Context<Self>) -> Div {
        let mut body = step_body();
        match step{
            Engine=>body=body.child(illustrations::walker(ms,520.)).child(self.engine_step(cx)),
            SetupStep::Sources=>body=body.child(illustrations::browsing(ms,520.)).child(heading("Choose your sources"))
                .child(help("Sources are the websites MangaPoint searches. Pick the ones you want. You can change this any time in Sources. These all passed our full test (search, chapters and page images) when we last checked."))
                .child(self.source_choices(true,h,cx)),
            SetupStep::Reader=>{
                let readers=self.settings.devices();
                let entered=self.setup.added.map_or(1.,|t|ease(t.elapsed().as_secs_f32()/0.32,[0.2,0.8,0.2,1.]));
                let mut pills=row().gap_2().justify_center().flex_wrap().w(px(340.)).mt_3();
                for (i,d) in readers.iter().enumerate(){
                    let p=if i+1==readers.len(){entered}else{1.};
                    pills=pills.child(row().gap(px(6.)).rounded_full().px_4().h(px(28.)).text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD).bg(rgb(INK)).text_color(rgb(DARK))
                        .opacity(p).relative().top(px((1.-p)*8.))
                        .child(icon("check",DARK,13.)).child(d.name.clone()));
                }
                body=body.child(illustrations::walker(ms,520.)).child(heading("Choose your reader"))
                .child(help("Pages are made at the size of your reader’s screen. Search for it, or type a name to add one of your own. You can add, change or remove readers any time in Settings."))
                .when(!readers.is_empty(),|el|el.child(pills))
                .child(div().w(px(340.)).mt_1().min_h(px(300.)).child(self.reader_adder(cx)));
            }
            Done=>{}
        }
        if !self.busy && !self.status.is_empty() && step == self.setup.step {
            body = body.child(help(self.status.clone()).text_color(rgb(0xf39a83)));
        }
        body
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
        let ms = if full {
            self.started.elapsed().as_millis() as u64
        } else {
            0
        };
        let elapsed = self
            .setup
            .slide
            .map_or(1., |(_, start)| start.elapsed().as_secs_f32() / 0.6);
        if elapsed >= 1. {
            self.setup.slide = None;
        } else {
            window.request_animation_frame();
        }
        if self
            .setup
            .added
            .is_some_and(|t| t.elapsed().as_secs_f32() < 0.32)
        {
            window.request_animation_frame();
        }
        if self.setup.focus
            && self.setup.slide.is_none()
            && !self.settings.custom_devices.is_empty()
        {
            self.setup.focus = false;
            window.focus(&self.device_query.focus_handle(cx), cx);
        }
        let area = |screen: SetupStep, x: f32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w_full()
                .left(px(x))
                .id(("step", index(screen)))
                .overflow_y_scroll()
                .child(
                    col()
                        .min_h_full()
                        .items_center()
                        .justify_center()
                        .px(px(28.))
                        .pt(px(28.))
                        .pb_3()
                        .child(self.step_contents(screen, ms, h, cx)),
                )
        };
        let mut stage = div().relative().flex_1().min_h_0().overflow_hidden();
        let mut dx = 0.;
        if let Some((previous, _)) = self.setup.slide {
            let dir = if index(previous) < index(step) {
                1.
            } else {
                -1.
            };
            let p = ease(elapsed, [0.65, 0., 0.35, 1.]);
            stage = stage.child(area(previous, -w * dir * p));
            dx = w * dir * (1. - p);
        }
        stage = stage
            .child(area(step, dx))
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
            nav = nav.child(action(cx, "Back", "arrow-left", false, |s, _| {
                s.change_step(false)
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
                |s, _| s.change_step(true),
            ));
        }
        col()
            .size_full()
            .gap_0()
            .bg(rgb(BG))
            .font_family("Inter")
            .text_color(rgb(INK))
            .text_size(px(16.))
            .child(stage)
            .child(
                div()
                    .flex()
                    .justify_center()
                    .child(nav.when(self.busy, |v| v.opacity(0.5))),
            )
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
                    self.setup.added = Some(Instant::now());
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
            .id("known-readers")
            .debug_selector(|| "reader-options".into())
            .max_h(px(280.))
            .border_1()
            .border_color(rgb(0x292929))
            .shadow(vec![BoxShadow {
                inset: false,
                color: rgba(0x00000099).into(),
                offset: point(px(0.), px(12.)),
                blur_radius: px(34.),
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
        // Setup slides whole pages horizontally. Keep its list inside the
        // clipped sheet. In Settings float the list above the editor fields.
        if setup {
            picker = picker.child(list.mt(px(6.)));
        } else {
            picker = picker.child(reader_menu(list, 6.));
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
