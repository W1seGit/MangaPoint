use super::*;
use scene::*;
#[path = "download_settings.rs"]
mod downloads;
const SECTIONS: [&str; 6] = [
    "Your reader",
    "Sources",
    "Downloads",
    "Files",
    "Preferences",
    "About",
];
use gpui_component::scroll::Scrollbar;
use illustrations::icon;
use workspace::{segment, segments, stepper};

#[derive(Default)]
pub struct Panel {
    scroll: ScrollHandle,
    section: Option<usize>,
    entered: Option<Instant>,
    refresh_limits: [bool; 2],
    export_location: Option<Entity<InputState>>,
    browser_size: Option<u64>,
    measuring: Option<Task<()>>,
}
impl Panel {
    pub fn reset(&mut self) {
        self.scroll = ScrollHandle::new();
        self.section = None;
        self.measuring = None;
        self.browser_size = None;
    }
}

impl Point {
    fn sync_preferences(&mut self, section: usize, window: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.preferences;
        if panel.section != Some(section) {
            panel.entered = (self.settings.animations == library::Animations::Clean)
                .then(|| cx.background_executor().now());
            panel.section = Some(section);
            panel.export_location = None;
            panel.scroll.set_offset(point(px(0.), px(0.)));
        }
        for (i, dirty) in panel.refresh_limits.iter_mut().enumerate() {
            if std::mem::take(dirty) {
                let d = &self.settings.download;
                let value = if i == 0 {
                    d.custom_chapters
                } else {
                    d.custom_pages
                };
                self.limits[i].update(cx, |field, cx| {
                    field.set_value(value.to_string(), window, cx)
                });
            }
        }
        if !self.settings.browser_support || self.boot != BootState::Ready {
            panel.measuring = None;
            panel.browser_size = None;
        } else if section == 2 && panel.browser_size.is_none() && panel.measuring.is_none() {
            let data = service::paths().server_data_dir();
            panel.measuring = Some(cx.spawn(async move |view, cx| {
                let bytes = cx
                    .background_executor()
                    .spawn(async move { catalog::browser::size_on_disk(&data) })
                    .await;
                let _ = view.update(cx, |s, cx| {
                    s.preferences.browser_size = Some(bytes);
                    cx.notify();
                });
            }));
        }
    }
    pub fn settings_view(&mut self, h: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let section = if self.page == Sources {
            1
        } else {
            self.ui.section
        };
        self.sync_preferences(section, window, cx);
        let compact = self.library_width <= 1028.;
        let top = if compact {
            0.
        } else {
            (h * 0.11).clamp(8., 120.)
        };
        let scroll = self.preferences.scroll.clone();
        let gutter = if scroll.max_offset().y > px(0.) {
            12.
        } else {
            0.
        };
        // GPUI applies wheel deltas before layout clamps them to the scroll range.
        // Use the same bounded offset as the content, even on the last wheel step.
        let sticky_offset = move |handle: &ScrollHandle| {
            let dy = (-handle.offset().y).clamp(px(0.), handle.max_offset().y.max(px(0.)));
            (f32::from(dy) + 36. - top).max(0.)
        };
        let sticky = sticky_offset(&scroll);
        let mut nav = if compact {
            row().flex_wrap().gap_2()
        } else {
            col()
                .w(px(170.))
                .flex_none()
                .gap_5()
                .items_start()
                .relative()
                .top(px(sticky))
                .pl(px(1.))
        };
        for (i, name) in SECTIONS.into_iter().enumerate() {
            nav = nav.child(
                div()
                    .id(name)
                    .debug_selector(move || format!("settings-{i}"))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .flex_none()
                    .rounded_full()
                    .child(name)
                    .when(i == section, |e| e.bg(rgb(INK)).text_color(rgb(DARK)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if i != section {
                            s.leave_editor(devices::Leave::Section(i));
                            cx.notify();
                        }
                    }))
                    .font_family(PIXEL)
                    .text_size(px(24.))
                    .h(px(29.))
                    .px(px(10.))
                    .justify_start()
                    .when(i != section, |el| {
                        el.bg(rgba(0))
                            .hover(|e| e.bg(rgba(0)).text_color(rgb(LIGHT)).relative().left(px(5.)))
                    }),
            );
        }
        let controls = match section {
            0 => self.reader_settings(window, cx),
            1 => self.sources_view(
                (f32::from((-scroll.offset().y).clamp(px(0.), scroll.max_offset().y.max(px(0.))))
                    - top)
                    .max(0.),
                cx,
            ),
            2 => self.download_settings(cx),
            3 => self.file_settings(window, cx),
            4 => self.animation_settings(cx),
            _ => self.about_view(cx),
        };
        let enter = self.preferences.entered.map_or(1., |at| {
            ease(
                cx.background_executor()
                    .now()
                    .duration_since(at)
                    .as_secs_f32()
                    / 0.4,
                [0.2, 0.8, 0.2, 1.],
            )
        });
        if enter < 1. {
            window.request_animation_frame();
        }
        let content = div()
            .flex()
            .w_full()
            .justify_center()
            .pt(px(28. + top))
            .pb(px(164.))
            .pl(px(36.))
            .pr(px(36. + gutter))
            .text_size(px(14.5))
            .line_height(relative(1.5))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_start()
                    .when(!compact, |el| el.max_w(px(1077.)).pr(px(226.)))
                    .gap(px(if compact { 22. } else { 56. }))
                    .when(compact, |e| e.flex_col())
                    .child(nav)
                    .child(
                        controls
                            .min_w_0()
                            .gap_0()
                            .relative()
                            .top(px((1. - enter) * 14.))
                            .opacity(enter)
                            .when(compact, |el| el.w_full())
                            .when(!compact, |el| el.flex_1()),
                    ),
            );
        let measured = scroll.clone();
        let view = cx.weak_entity();
        div()
            .relative()
            .size_full()
            .on_children_prepainted(move |_, window, cx| {
                if (measured.max_offset().y > px(0.)) != (gutter > 0.)
                    || (!compact && (sticky_offset(&measured) - sticky).abs() > 0.5)
                {
                    let view = view.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .child(
                div()
                    .id("settings-page")
                    .debug_selector(|| "settings-page".into())
                    .size_full()
                    .track_scroll(&scroll)
                    .overflow_y_scroll()
                    .when(cfg!(target_os = "linux"), |e| e.line_height(px(46.3)))
                    .child(content),
            )
            .child(div().absolute().inset_0().child(styled_scrollbar(
                Scrollbar::vertical(&scroll).id("settings-scroll"),
            )))
    }
}

use library::{DownloadLimits, DownloadSpeed, PageQuality};

pub fn limit_inputs(
    settings: &library::Settings,
    window: &mut Window,
    cx: &mut Context<Point>,
) -> [Entity<InputState>; 2] {
    std::array::from_fn(|i| {
        let initial = if i == 0 {
            settings.download.custom_chapters
        } else {
            settings.download.custom_pages
        };
        let max = if i == 0 {
            DownloadLimits::MAX_CHAPTERS
        } else {
            DownloadLimits::MAX_PAGES
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()));
        cx.subscribe_in(
            &input,
            window,
            move |s, field, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    return;
                }
                let current = if i == 0 {
                    &mut s.settings.download.custom_chapters
                } else {
                    &mut s.settings.download.custom_pages
                };
                let value = field
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .map(|v| v.clamp(1, u32::from(max)) as u8)
                    .unwrap_or(*current);
                field.update(cx, |input, cx| {
                    input.set_value(value.to_string(), window, cx)
                });
                if value != *current {
                    *current = value;
                    s.save();
                    cx.notify()
                }
            },
        )
        .detach();
        input
    })
}
fn group(name: &'static str, first: bool) -> Div {
    label(name.to_ascii_uppercase())
        .flex_none()
        .line_height(px(18.))
        .text_size(px(15.225))
        .mt(px(if first { 0. } else { 30. }))
        .mb(px(4.))
}

fn choices() -> Div {
    segments().w_full().rounded_full().bg(rgb(DARK))
}

fn option(
    cx: &Context<Point>,
    id: &'static str,
    title: &'static str,
    on: bool,
    change: impl Fn(&mut Point) + 'static,
) -> Stateful<Div> {
    segment(cx, id, on, move |s, _| {
        change(s);
        s.save_settings();
    })
    .px(px(10.))
    .min_w_auto()
    .whitespace_nowrap()
    .child(title)
}

pub(super) fn action(
    cx: &Context<Point>,
    id: &'static str,
    glyph: &'static str,
    title: &'static str,
    primary: bool,
    run: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    button_base(cx, id, primary, run)
        .debug_selector(move || id.into())
        .gap(px(8.))
        .h(px(38.))
        .px(px(18.))
        .text_size(px(13.775))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .child(icon(glyph, if primary { DARK } else { INK }, 15.))
        .child(title)
}

fn settings_action(
    cx: &Context<Point>,
    id: &'static str,
    glyph: &'static str,
    title: &'static str,
    action: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    self::action(cx, id, glyph, title, false, action)
}

fn toggle(
    cx: &Context<Point>,
    id: &'static str,
    on: bool,
    action: impl Fn(&mut Point, bool) + 'static,
) -> Stateful<Div> {
    switch(cx, id, on, move |s, value| {
        action(s, value);
        s.save_settings();
    })
}

#[derive(IntoElement)]
struct SwitchTrack {
    id: &'static str,
    on: bool,
}

impl RenderOnce for SwitchTrack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = f32::from(self.on);
        let x = animate_value("position", value, 0.26, [0.3, 1.3, 0.5, 1.], window, cx);
        let color = animate_value("background", value, 0.22, [0.25, 0.1, 0.25, 1.], window, cx);
        div()
            .size_full()
            .rounded_full()
            .pl(px(2. + 20. * x))
            .pt(px(2.))
            .bg(mix_color(THIRD, INK, color))
            .child(
                div()
                    .debug_selector(move || format!("{}-knob", self.id))
                    .size(px(20.))
                    .rounded_full()
                    .bg(mix_color(0x817f7f, DARK, color))
                    .when(!self.on, |e| e.group_hover("switch", |e| e.bg(rgb(INK)))),
            )
    }
}

pub fn switch(
    cx: &Context<Point>,
    id: &'static str,
    on: bool,
    action: impl Fn(&mut Point, bool) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .debug_selector(move || id.into())
        .cursor_pointer()
        .h(px(26.))
        .w(px(46.))
        .group("switch")
        .flex_none()
        .child(SwitchTrack { id, on })
        .on_click(cx.listener(move |s, _, _, cx| {
            action(s, !on);
            cx.notify()
        }))
}
impl Point {
    fn set_folder(&mut self, path: PathBuf, export: bool) {
        if export {
            self.settings.export.output_dir = Some(path);
        } else {
            let default = service::paths().library_dir();
            let old = self
                .settings
                .library_dir
                .take()
                .unwrap_or_else(|| default.clone());
            if path != old && !self.settings.library_dirs.contains(&old) {
                self.settings.library_dirs.push(old)
            }
            self.settings.library_dir = (path != default).then_some(path);
        }
        self.save()
    }
    pub fn pick_storage(&self, export: bool, cx: &mut Context<Self>) {
        let dir = if export {
            self.settings
                .export
                .output_dir
                .clone()
                .unwrap_or_else(|| service::paths().default_export_dir())
        } else {
            service::files(&service::paths(), &self.settings)
                .root()
                .to_path_buf()
        };
        cx.spawn(async move |view, cx| {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .set_title(if export {
                    "Where should the files go?"
                } else {
                    "Where should downloads be kept?"
                })
                .set_directory(dir)
                .pick_folder()
                .await
            {
                let _ = view.update(cx, |s, cx| {
                    s.set_folder(file.path().to_path_buf(), export);
                    cx.notify()
                });
            }
        })
        .detach();
    }
    fn reading_file(&self, save: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let picker =
                rfd::AsyncFileDialog::new().add_filter("MangaPoint reading state", &["mpstate"]);
            let file = if save {
                picker
                    .set_file_name("mangapoint-reading.mpstate")
                    .save_file()
                    .await
            } else {
                picker.pick_file().await
            };
            if let Some(file) = file {
                let _ = view.update(cx, |s, cx| {
                    s.send(
                        Command::ReadingState(file.path().to_path_buf(), save),
                        "Reading state…",
                    );
                    cx.notify()
                });
            }
        })
        .detach()
    }
    fn animation_settings(&self, cx: &Context<Self>) -> Div {
        let files = row()
            .gap(px(8.))
            .child(settings_action(
                cx,
                "reading-state-save",
                "file-down",
                "Save",
                |s, cx| s.reading_file(true, cx),
            ))
            .child(settings_action(
                cx,
                "reading-state-load",
                "file-up",
                "Load",
                |s, cx| s.reading_file(false, cx),
            ));
        let styles = choices().children(
            [
                ("animations-clean", "Clean", library::Animations::Clean),
                ("animations-snappy", "Snappy", library::Animations::Snappy),
            ]
            .into_iter()
            .map(|(id, title, style)| {
                option(cx, id, title, self.settings.animations == style, move |s| {
                    s.settings.animations = style
                })
            }),
        );
        let files_help = "Where you are in each book, and which chapters you read, in the same file the website saves (.mpstate). Save one here to carry your places to the website or another computer, and load one to take theirs. Only books you imported from a file are in it, and books imported before this version can be saved only after they are imported again (loading matches them by file name). A file you load keeps the books this library does not have, and brings them back out when you save again.";
        let animation_help = "Clean fades pages in one part after another. Snappy skips that: pages and menus appear as fast as they can.";
        col()
            .gap_0()
            .child(group("Reading state", true))
            .child(settings_row(
                "Reading state file",
                Some(files_help),
                None,
                files,
            ))
            .child(group("Animations", false))
            .child(settings_row(
                "Animation style",
                Some(animation_help),
                None,
                styles,
            ))
    }

    fn file_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let export = self
            .settings
            .export
            .output_dir
            .clone()
            .unwrap_or_else(|| service::paths().default_export_dir());
        let downloads = service::files(&service::paths(), &self.settings)
            .root()
            .display()
            .to_string();
        let folder = export.display().to_string();
        let location = self.preferences.export_location.get_or_insert_with(|| {
            cx.new(|cx| InputState::new(window, cx).default_value(folder.clone()))
        });
        if location.read(cx).value().as_ref() != folder.as_str() {
            location.update(cx, |input, cx| input.set_value(folder.clone(), window, cx));
        }
        let path = div()
            .id("export-location")
            .debug_selector(|| "export-location".into())
            .flex_1()
            .min_w_0()
            .h(px(38.))
            .bg(rgb(SUB))
            .rounded(px(13.))
            .line_height(px(18.))
            .overflow_hidden()
            .child(
                Input::new(location)
                    .appearance(false)
                    .readonly(true)
                    .text_size(px(14.5))
                    .px(px(14.))
                    .h(px(38.))
                    .text_color(rgb(INK)),
            )
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(folder.clone()).build(window, cx)
            });
        let output = row()
            .gap(px(8.))
            .w_full()
            .child(path)
            .child(settings_action(
                cx,
                "choose-export-folder",
                "folder-open",
                "Choose folder…",
                |s, cx| s.pick_storage(true, cx),
            ));
        let reader = settings_action(cx, "go-to-reader", "hard-drive", "Your reader", |s, _| {
            s.leave_editor(devices::Leave::Section(0))
        });
        let location = settings_action(
            cx,
            "download-location",
            "folder-open",
            "Choose folder…",
            |s, cx| s.pick_storage(false, cx),
        );
        let ask = toggle(
            cx,
            "ask-download",
            self.settings.ask_download_folder,
            |s, v| s.settings.ask_download_folder = v,
        );
        let open = settings_action(
            cx,
            "open-download-folder",
            "folder-open",
            "Open folder",
            |s, _| s.send(Command::OpenLibraryFolder, "Opening…"),
        );
        let reader_help = "This is managed in the Your reader section: how files get to each reader, and the folder they go into.";
        let folder_help =
            "New downloads are kept in this folder. Series you already have stay where they are.";
        col()
            .gap_0()
            .child(group("Exported files", true))
            .child(settings_row(
                "Save to folder",
                Some("Where the files for your reader are made."),
                None,
                output,
            ))
            .child(settings_row(
                "Save to reader",
                Some(reader_help),
                None,
                reader,
            ))
            .child(group("Downloaded chapters", false))
            .child(settings_row(
                "Download folder",
                Some(folder_help),
                Some(downloads),
                location,
            ))
            .child(settings_row(
                "Ask each time",
                Some("Show where files go whenever you start a download."),
                None,
                ask,
            ))
            .child(settings_row(
                "Open the downloads folder",
                Some("Where the pages you download are kept."),
                None,
                open,
            ))
    }
    pub fn ask_download(&mut self, summary: String) {
        if !self.settings.ask_download_folder {
            self.start_download(None);
            return;
        }
        self.download_prompt = Some(DownloadPrompt {
            summary,
            original: false,
            skip: false,
        });
    }

    fn start_download(&mut self, quality: Option<library::PageQuality>) {
        if self.page == Planner {
            self.commit_download_plan(quality);
        } else {
            self.queue_download(quality);
        }
    }
    fn confirm_download(&mut self) {
        let Some(prompt) = self.download_prompt.take() else {
            return;
        };
        if prompt.skip {
            self.settings.ask_download_folder = false;
            self.save();
        }
        self.start_download(prompt.original.then_some(library::PageQuality::Full));
    }

    pub fn folder_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let prompt = self.download_prompt.as_ref()?;
        let path = service::files(&service::paths(), &self.settings)
            .root()
            .display()
            .to_string();
        let folder = row()
            .h(px(52.))
            .p(px(8.))
            .pl(px(12.))
            .gap(px(10.))
            .border_1()
            .border_color(rgb(0x5a4739))
            .rounded(px(10.))
            .bg(rgb(BG))
            .child(illustrations::icon("folder-open", INK, 16.).flex_none())
            .child(
                div()
                    .id("download-folder")
                    .text_size(px(12.76))
                    .truncate()
                    .flex_1()
                    .min_w_0()
                    .child(path.clone())
                    .tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                    }),
            )
            .child(
                button(cx, "Choose folder…", false, |s, cx| {
                    s.pick_storage(false, cx)
                })
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(13.05)),
            );
        let options = row()
            .gap(px(3.))
            .p(px(3.))
            .bg(rgb(DARK))
            .rounded_full()
            .children(
                [
                    ("download-quality-setting", "Use my setting", false),
                    ("download-quality-original", "Original", true),
                ]
                .into_iter()
                .map(|(id, name, original)| {
                    let on = prompt.original == original;
                    div()
                        .id(id)
                        .debug_selector(move || id.into())
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_1()
                        .h(px(29.))
                        .cursor_pointer()
                        .rounded_full()
                        .when(on, |b| {
                            b.bg(rgb(INK))
                                .text_color(rgb(DARK))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!on, |b| {
                            b.text_color(rgb(0x817f7f))
                                .hover(|b| b.bg(rgb(THIRD)).text_color(rgb(INK)))
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(prompt) = &mut s.download_prompt {
                                prompt.original = original;
                                cx.notify()
                            }
                        }))
                        .child(name)
                }),
            );
        let note = if prompt.original {
            "Pages are kept exactly as downloaded, in color. They take the most space. Good for reading on a phone or tablet."
        } else {
            "Pages are saved as your setting in Settings → Downloads says."
        };
        let muted = || {
            div()
                .text_size(px(12.47))
                .text_color(rgb(0x817f7f))
                .line_height(px(18.))
        };
        let actions = modal_actions()
            .child(modal_button(
                cx,
                "cancel-download",
                "Cancel",
                Tone::Normal,
                |s, _| s.download_prompt = None,
            ))
            .child(
                button_base(cx, "confirm-download", true, |s, _| s.confirm_download())
                    .debug_selector(|| "confirm-download".into())
                    .gap(px(8.))
                    .h(px(38.))
                    .px(px(18.))
                    .text_size(px(13.775))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(illustrations::icon("download", DARK, 16.))
                    .child("Download"),
            );
        let body=col().gap_0()
            .on_mouse_down_out(cx.listener(|s,_,_,cx| {
                s.download_prompt=None;
                cx.stop_propagation();
                cx.notify()
            }))
            .child(dialogs::modal_title(format!("Download {}?",prompt.summary)))
            .child(muted().mb(px(10.)).child("Choose where the downloaded pages are kept. Series you have already downloaded stay where they are; new ones go to this folder."))
            .child(folder)
            .child(muted().mt(px(14.)).mb(px(6.)).text_size(px(11.6)).line_height(px(14.)).child("Page quality"))
            .child(options)
            .child(muted().mt(px(6.)).child(note))
            .child(row().mt(px(14.)).gap(px(8.))
                .child(switch(cx,"download-dont-ask",prompt.skip,|s,skip| {
                    if let Some(prompt)=&mut s.download_prompt { prompt.skip=skip; }
                }))
                .child(div().flex_1().min_w_0().line_height(px(17.)).child("Don't ask again. You can change it in Settings → Files.")))
            .child(actions);
        Some(self.modal(460., body))
    }
}

pub struct DownloadPrompt {
    summary: String,
    original: bool,
    skip: bool,
}

pub(super) fn settings_row(
    name: &'static str,
    help: Option<&str>,
    note: Option<String>,
    control: impl IntoElement,
) -> Div {
    let heading = row()
        .gap(px(6.))
        .child(div().min_w_0().font_weight(FontWeight::MEDIUM).child(name))
        .when_some(help, |e, tip| e.child(field_help(name, tip.to_owned())));
    let caption = col()
        .flex_1()
        .min_w(px(104.))
        .gap(px(3.))
        .line_height(px(17.))
        .child(heading)
        .when_some(note, |e, text| {
            e.child(
                div()
                    .text_size(px(12.47))
                    .line_height(px(18.))
                    .text_color(rgb(0x817f7f))
                    .child(text),
            )
        });
    row()
        .min_h(px(66.))
        .py(px(12.))
        .gap(px(28.))
        .flex_none()
        .child(caption)
        .child(row().w(px(440.)).min_w_0().justify_end().child(control))
}
