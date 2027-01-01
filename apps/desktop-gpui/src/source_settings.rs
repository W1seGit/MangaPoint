//! Native installed-source list and extension store. Search reads the same
//! health records that the individual and bulk retests update.
use super::{scene::*, *};
use catalog::Extension;
use gpui_component::{scroll::Scrollbar, tooltip::Tooltip};
use illustrations::icon;
use library::Verdict;
use mangapoint_desktop_core::extensions;
use preferences::action;
use service::SourceAction as Action;
use sources::InstalledSource;
use workspace::{segment, segments};

mod store;

const MUTED: u32 = 0x817f7f;
const BAD: u32 = 0xf08585;
const WARN: u32 = 0xe3b341;

#[derive(Default)]
enum Dialog {
    #[default]
    Closed,
    Recommended,
    Store,
    Remove(String, String),
    Browser,
}

pub struct Manager {
    pub installed: Vec<InstalledSource>,
    pub testing: BTreeSet<String>,
    pub ready: bool,
    pub failure: Option<String>,
    dialog: Dialog,
    closing: Option<Instant>,
    install_after: Option<Action>,
    store: Entity<InputState>,
    search: Entity<InputState>,
    reset: bool,
    language: String,
    languages: Vec<String>,
    choosing: Option<usize>,
    menu: ScrollHandle,
    extensions: Vec<Extension>,
    adult: bool,
    shown: Vec<usize>,
    total: usize,
    scroll: ScrollHandle,
}

impl Manager {
    pub fn new(window: &mut Window, cx: &mut Context<Point>) -> Self {
        let store = cx
            .new(|cx| InputState::new(window, cx).placeholder("https://example.org/repo/index.pb"));
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search the available sources by name…")
        });
        cx.subscribe(&search, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.manager.filter(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(
            &store,
            window,
            |s, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => s.add_store(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )
        .detach();
        Self {
            store,
            search,
            installed: vec![],
            testing: Default::default(),
            ready: false,
            failure: None,
            dialog: Default::default(),
            closing: None,
            install_after: None,
            language: String::new(),
            languages: vec![],
            choosing: None,
            menu: Default::default(),
            extensions: vec![],
            adult: false,
            reset: false,
            shown: vec![],
            total: 0,
            scroll: Default::default(),
        }
    }
    pub fn close(&mut self) {
        self.dialog = Dialog::Closed;
        self.closing = None;
        self.choosing = None;
        self.install_after = None;
        self.adult = false;
    }
    pub fn showing(&self) -> bool {
        !matches!(self.dialog, Dialog::Closed)
    }
    pub fn receive(&mut self, extensions: Vec<Extension>, cx: &App) {
        self.languages = extensions::languages(&extensions);
        self.choosing = None;
        self.extensions = extensions;
        self.filter(cx);
    }
    fn filter(&mut self, cx: &App) {
        (self.shown, self.total) = extensions::candidates(
            &self.extensions,
            &self.search.read(cx).value(),
            &self.language,
            self.adult,
        );
    }
    fn show_tab(&mut self, store: bool) {
        self.dialog = if store {
            Dialog::Store
        } else {
            Dialog::Recommended
        };
        self.choosing = None;
        self.scroll = ScrollHandle::new();
    }
}

impl Point {
    fn extension(&self, action: Action) {
        let _ = self
            .tx
            .try_send((Command::Extensions(action), CancelFlag::new()));
    }
    pub fn enable_source_browser(&mut self) {
        let after = self.manager.install_after.take();
        self.manager.close();
        if let Some(action) = after {
            self.extension(action);
        }
    }
    fn install_extension(&mut self, action: Action, needs_browser: bool) {
        if needs_browser && !self.settings.browser_support {
            self.ask_browser();
            self.manager.install_after = Some(action);
        } else {
            self.extension(action)
        }
    }
    fn add_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.manager.store.read(cx).value();
        if url.trim().is_empty() {
            return;
        }
        match sources::manager::validate_store_url(&url) {
            Ok(valid) => {
                self.extension(Action::Add(valid));
                self.manager
                    .store
                    .update(cx, |f, cx| f.set_value("", window, cx));
            }
            Err(err) => self.problem(format!("Could not add that store: {err}")),
        }
        cx.notify();
    }
    fn show_sources(&mut self) {
        self.manager.show_tab(false);
        self.manager.reset = true;
        self.manager.language = self.settings.language.clone();
        self.focus_page = true;
        self.extension(Action::List);
    }
    fn close_sources(&mut self, cx: &Context<Self>) {
        if self.settings.animations == library::Animations::Clean
            && matches!(self.manager.dialog, Dialog::Recommended | Dialog::Store)
        {
            self.manager
                .closing
                .get_or_insert_with(|| cx.background_executor().now());
        } else {
            self.manager.close();
        }
        self.focus_page = true;
    }
    pub fn source_key(&mut self, key: &str, cx: &Context<Self>) -> bool {
        if self.manager.choosing.is_some() {
            self.manager.language_key(key, cx)
        } else if key == "escape" {
            self.close_sources(cx);
            true
        } else {
            false
        }
    }
    fn test_sources(&mut self, one: Option<&str>) {
        if one.is_none() && !self.manager.testing.is_empty() {
            return;
        }
        let jobs: Vec<_> = self
            .manager
            .installed
            .iter()
            .filter(|item| {
                one.is_none_or(|id| id == item.source.id)
                    && !self.manager.testing.contains(&item.source.id)
            })
            .map(|item| {
                (
                    item.source.clone(),
                    sources::CheckOptions {
                        reference_title: item
                            .default
                            .and_then(|d| d.reference_title)
                            .map(str::to_owned),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let ids: Vec<_> = jobs.iter().map(|(s, _)| s.id.clone()).collect();
        if !jobs.is_empty()
            && self
                .tx
                .try_send((Command::Retest(jobs), CancelFlag::new()))
                .is_ok()
        {
            self.manager.testing.extend(ids);
        }
    }
    pub(super) fn ask_browser(&mut self) {
        self.manager.dialog = Dialog::Browser;
    }

    pub fn sources_view(&self, sticky: f32, cx: &Context<Self>) -> Div {
        if self.boot != BootState::Ready {
            return self.engine_starting();
        }
        let m = &self.manager;
        let empty = m.installed.is_empty();
        let note = if empty {
            "The websites MangaPoint searches.".into()
        } else {
            format!(
                "{} searched. Retest checks that one really works.",
                quantity(m.installed.len(), "source")
            )
        };
        let title = col()
            .min_w_0()
            .flex_1()
            .gap(px(4.))
            .child(label("Sources").line_height(px(33.)))
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .line_height(px(21.))
                    .mr(px(-5.))
                    .child(note),
            );
        let head = row()
            .items_start()
            .absolute()
            .top(px(sticky))
            .w_full()
            .bg(rgb(BG))
            .pb(px(12.))
            .occlude()
            .gap(px(10.))
            .child(title)
            .child(
                action(
                    cx,
                    "retest-all",
                    "refresh-cw",
                    "Retest all",
                    false,
                    |s, _| s.test_sources(None),
                )
                .mt(px(4.))
                .when(empty || !m.testing.is_empty(), |el| {
                    el.opacity(0.45).cursor_default()
                }),
            )
            .child(
                action(cx, "add-sources", "plus", "Add sources", true, |s, _| {
                    s.show_sources()
                })
                .mt(px(4.)),
            );
        let mut list = col().pt(px(if empty { 82. } else { 103. })).gap(px(10.));
        if let Some(error) = &m.failure {
            list = list.child(
                row()
                    .child(small(format!("Could not load your sources: {error}")).flex_1())
                    .child(action(
                        cx,
                        "retry-sources",
                        "refresh-cw",
                        "Retry",
                        false,
                        |s, _| {
                            s.manager.failure = None;
                            s.refresh_search_sources();
                        },
                    )),
            );
        } else if empty {
            list = list.child(if m.ready {
                empty_message(
                    self.sprite_time(),
                    true,
                    "No sources yet",
                    "MangaPoint can't fetch anything without them. Add some with the button above.",
                )
            } else {
                row()
                    .justify_center()
                    .child(illustrations::loader(self.sprite_time(), 28.))
                    .child("Loading your sources…")
            });
        }
        for (i, item) in m.installed.iter().enumerate() {
            let card = div()
                .id(SharedString::from(format!("source-{}", item.source.id)))
                .child(self.source_card(i, item, cx));
            list = if self.settings.animations == library::Animations::Clean {
                let delay = if i < 16 { 140 + i as u64 * 35 } else { 0 };
                list.child(card.with_animation(
                    ("source-in", i),
                    Animation::new(std::time::Duration::from_millis(360 + delay)).with_easing(
                        move |t| {
                            ease(
                                (t * (360 + delay) as f32 - delay as f32) / 360.,
                                [0.2, 0.8, 0.2, 1.],
                            )
                        },
                    ),
                    |el, t| el.relative().top(px(12. * (1. - t))).opacity(t),
                ))
            } else {
                list.child(card)
            };
        }
        col().child(list).child(head)
    }

    fn source_card(&self, i: usize, item: &InstalledSource, cx: &Context<Self>) -> Card {
        let src = &item.source;
        let pkg = item.extension.pkg_name.clone();
        let package = SharedString::from(format!("Extension {pkg}"));
        let testing = self.manager.testing.contains(&src.id);
        let test = self.finder.health.latest(&src.id);
        let (status, color) = if testing {
            ("Testing…", INK)
        } else if let Some(t) = test {
            (
                wording::verdict_label(t.verdict),
                match t.verdict {
                    Verdict::Pass => 0x7fd18b,
                    Verdict::NeedsBrowser => WARN,
                    _ => BAD,
                },
            )
        } else {
            ("not tested yet", MUTED)
        };
        let mut details = col().flex_1().min_w_0().gap(px(4.)).child(
            row()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    name(&src.name)
                        .id("name")
                        .text_size(px(14.79))
                        .tooltip(move |w, cx| Tooltip::new(package.clone()).build(w, cx)),
                )
                .child(language_tag(&src.lang, false))
                .when(src.is_nsfw, |r| r.child(language_tag("18+", true))),
        );
        if let Some(d) = item.default {
            details = details
                .child(
                    row().child(
                        row()
                            .id("site")
                            .gap(px(5.))
                            .cursor_pointer()
                            .opacity(0.85)
                            .text_size(px(12.47))
                            .line_height(px(15.))
                            .child(extensions::host_of(d.site))
                            .child(icon("external-link", INK, 12.))
                            .tooltip(move |w, cx| {
                                Tooltip::new(format!("Open {} in your browser", d.site))
                                    .build(w, cx)
                            })
                            .hover(|el| el.opacity(1.).underline())
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(d.site))),
                    ),
                )
                .child(small(d.description).max_h(px(36.)).overflow_hidden());
        }
        let mut result = row()
            .flex_wrap()
            .gap(px(10.))
            .mt(px(4.))
            .child(pill(status, color, testing));
        if let Some(t) = test {
            result = result.child(small(format!(
                "Tested {} · {:.1} s",
                wording::ago(service::now(), t.at),
                t.total_ms() as f64 / 1000.
            )));
        }
        details = details.child(result);
        let mut actions = row().flex_none().gap(px(6.));
        if let Some(t) = test.filter(|t| t.verdict != Verdict::Pass) {
            details = details.child(
                div()
                    .text_size(px(11.89))
                    .line_height(px(17.))
                    .text_color(rgb(BAD))
                    .opacity(0.9)
                    .child(t.message.clone()),
            );
            if t.verdict == Verdict::NeedsBrowser && !self.settings.browser_support {
                actions = actions.child(
                    button(cx, "Turn on browser support", false, |s, _| s.ask_browser())
                        .text_size(px(13.)),
                );
            }
        }
        let id = src.id.clone();
        let source = src.name.clone();
        actions = actions
            .child(
                button_base(cx, "test", false, move |s, _| s.test_sources(Some(&id)))
                    .debug_selector(move || format!("retest-{i}"))
                    .size(px(36.))
                    .p_0()
                    .tooltip(|w, cx| Tooltip::new("Test this source again").build(w, cx))
                    .when(testing, |el| el.opacity(0.45).cursor_default())
                    .child(icon("refresh-cw", INK, 14.)),
            )
            .child(
                button_base(cx, "remove", false, move |s, _| {
                    s.manager.dialog = Dialog::Remove(pkg.clone(), source.clone());
                })
                .debug_selector(move || format!("remove-source-{i}"))
                .size(px(36.))
                .p_0()
                .bg(rgba(0))
                .tooltip(|w, cx| Tooltip::new("Remove this source").build(w, cx))
                .child(icon("trash", MUTED, 14.)),
            );
        Card {
            content: row()
                .items_start()
                .gap(px(14.))
                .p(px(14.))
                .px(px(16.))
                .child(avatar(&src.name, 44., THIRD))
                .child(details)
                .child(actions),
            recommended: false,
        }
    }
    pub fn source_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let m = &mut self.manager;
        if std::mem::take(&mut m.reset) {
            for input in [&m.store, &m.search] {
                input.update(cx, |field, cx| field.set_value("", window, cx));
            }
            m.filter(cx);
        }
        let exit = m.closing.map(|at| {
            cx.background_executor()
                .now()
                .duration_since(at)
                .as_secs_f32()
                / 0.18
        });
        if let Some(t) = exit {
            if t >= 1. {
                m.close();
                return None;
            }
            window.request_animation_frame();
        }
        let m = &self.manager;
        match &m.dialog {
            Dialog::Closed => None,
            Dialog::Browser => Some(self.browser_confirmation(cx)),
            Dialog::Remove(pkg, name) => {
                let pkg = pkg.clone();
                Some(
                    self.confirmation(
                        "Remove this source?",
                        format!(
                            "{name} will no longer be searched. You can install it again later."
                        ),
                        modal_actions()
                            .child(modal_button(
                                cx,
                                "keep-source",
                                "Keep",
                                Tone::Normal,
                                |s, _| s.manager.close(),
                            ))
                            .child(modal_button(
                                cx,
                                "confirm-remove-source",
                                "Remove",
                                Tone::Danger,
                                move |s, _| {
                                    s.manager.close();
                                    s.extension(Action::Remove(pkg.clone()));
                                },
                            )),
                    ),
                )
            }
            Dialog::Recommended | Dialog::Store => {
                let viewport = window.viewport_size();
                let w = f32::from(viewport.width);
                let h = f32::from(viewport.height);
                let store = matches!(m.dialog, Dialog::Store);
                let scroll = m.scroll.clone();
                let header = row()
                    .mt(px(-2.))
                    .justify_between()
                    .mb(px(14.))
                    .flex_none()
                    .child(
                        label("Add sources")
                            .text_size(px(18.85))
                            .line_height(px(23.)),
                    )
                    .child(
                        button_base(cx, "sources-close", false, |s, cx| s.close_sources(cx))
                            .debug_selector(|| "sources-close".into())
                            .size(px(34.))
                            .p_0()
                            .bg(rgba(0))
                            .tooltip(|w, cx| Tooltip::new("Close").build(w, cx))
                            .child(icon("x", MUTED, 16.)),
                    );
                let tabs = row().mb(px(16.)).flex_none().child(
                    segments()
                        .rounded_full()
                        .bg(rgb(DARK))
                        .child(
                            segment(cx, "recommended", !store, |s, _| s.manager.show_tab(false))
                                .flex_none()
                                .px(px(18.))
                                .h(px(33.))
                                .child("Recommended"),
                        )
                        .child(
                            segment(cx, "extension-store", store, |s, _| {
                                s.manager.show_tab(true)
                            })
                            .flex_none()
                            .px(px(18.))
                            .h(px(33.))
                            .child("From an extension store"),
                        ),
                );
                let contents = if store {
                    self.store_view(cx)
                } else {
                    self.recommended_view(w, cx)
                };
                let panel = div()
                    .mb(px(-2.))
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("sources-body")
                            .debug_selector(|| "sources-body".into())
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .when(cfg!(target_os = "linux"), |el| el.line_height(px(46.3)))
                            .pr(px(if scroll.max_offset().y > px(0.) {
                                16.
                            } else {
                                4.
                            }))
                            .child(contents),
                    )
                    .child(div().absolute().inset_0().child(styled_scrollbar(
                        Scrollbar::vertical(&scroll).id("sources-scrollbar"),
                    )));
                let body = col()
                    .gap_0()
                    .h(px((h * 0.88).min(680.)))
                    .child(header)
                    .child(tabs)
                    .child(panel)
                    .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                        if s.manager.choosing.is_none() {
                            s.close_sources(cx);
                            cx.notify();
                        }
                    }));
                Some(self.modal_with_exit((w * 0.94).min(820.), body, exit))
            }
        }
    }
}

fn avatar(title: &str, side: f32, background: u32) -> Div {
    row()
        .flex_none()
        .size(px(side))
        .justify_center()
        .rounded_full()
        .bg(rgb(background))
        .font_family(PIXEL)
        .text_size(px(side / 2.))
        .line_height(px(side / 2.))
        .child(extensions::initial_of(title))
}
fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(MUTED))
        .text_size(px(12.47))
        .line_height(px(18.))
        .child(text.into())
}
fn name(text: &str) -> Div {
    div()
        .min_w_0()
        .truncate()
        .line_height(px(18.))
        .text_size(px(14.5))
        .font_weight(FontWeight::BOLD)
        .child(text.to_owned())
}
fn language_tag(lang: &str, warn: bool) -> Div {
    row()
        .flex_none()
        .h(px(16.))
        .px(px(7.))
        .rounded_full()
        .text_size(px(10.))
        .line_height(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(rgb(THIRD))
        .when(warn, |el| el.bg(rgba(0xe3b34126)).text_color(rgb(WARN)))
        .child(lang.to_uppercase())
}
fn pill(text: &'static str, color: u32, testing: bool) -> Div {
    let dot = div().size(px(8.)).rounded_full().bg(rgb(color));
    let chip = row()
        .flex_none()
        .h(px(21.))
        .pl(px(8.))
        .pr(px(10.))
        .gap(px(6.))
        .rounded_full()
        .text_size(px(12.))
        .line_height(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .bg(rgb(DARK));
    let chip = if testing {
        chip.child(dot.with_animation(
            "testing",
            Animation::new(std::time::Duration::from_secs(1)).repeat(),
            |el, t| el.opacity(0.65 + 0.35 * (t * std::f32::consts::TAU).cos()),
        ))
    } else {
        chip.child(dot)
    };
    chip.child(text)
}
fn empty_message(ms: u64, compact: bool, title: &'static str, message: &'static str) -> Div {
    let width = if compact { 120. } else { 190. };
    col()
        .items_center()
        .gap_0()
        .pt(px(if compact { 18. } else { 44. }))
        .pb(px(if compact { 18. } else { 36. }))
        .child(
            illustrations::resting(ms)
                .w(px(width))
                .h(px(width * 66. / 64.))
                .mb(px(8.)),
        )
        .child(
            div()
                .font_family(PIXEL)
                .text_size(px(16.))
                .line_height(px(19.))
                .mb(px(4.))
                .child(title),
        )
        .child(
            div()
                .max_w(px(380.))
                .line_height(px(21.))
                .text_color(rgb(MUTED))
                .text_center()
                .child(message),
        )
}

#[derive(IntoElement)]
struct Card {
    content: Div,
    recommended: bool,
}
impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let over = window.use_state(cx, |_, _| false);
        let target = f32::from(*over.read(cx));
        let lift = animate_value("lift", target, 0.25, [0.34, 1.45, 0.64, 1.], window, cx);
        let (from, to, seconds) = if self.recommended {
            (THIRD, 0x4d3d34, 0.18)
        } else {
            (SUB, 0x413530, 0.2)
        };
        let tint = animate_value("tint", target, seconds, [0.25, 0.1, 0.25, 1.], window, cx);
        self.content
            .id("card")
            .relative()
            .top(px(-2. * lift))
            .rounded(px(18.))
            .bg(mix_color(from, to, tint))
            .on_hover(move |value, _, cx| {
                over.update(cx, |old, cx| {
                    if *old != *value {
                        *old = *value;
                        cx.notify();
                    }
                })
            })
    }
}
