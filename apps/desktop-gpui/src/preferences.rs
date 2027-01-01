use super::*;
use scene::*;
const SECTIONS: [&str; 6] = [
    "Your reader",
    "Sources",
    "Downloads",
    "Files",
    "Preferences",
    "About",
];
fn setting(name: &'static str, control: impl IntoElement) -> Div {
    row()
        .flex_wrap()
        .py_2()
        .child(div().w(px(142.)).child(name))
        .child(control)
}
impl Point {
    pub fn settings_view(&self, h: f32, cx: &Context<Self>) -> Div {
        let section = if self.page == Sources {
            1
        } else {
            self.ui.section
        };
        let compact = self.library_width <= 1028.;
        let mut nav = if compact {
            row().flex_wrap().gap_2()
        } else {
            col()
                .w(px(170.))
                .flex_none()
                .gap_5()
                .items_start()
                .pl(px(6.))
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
            0 => self.reader_settings(cx),
            1 => self.sources_view(cx),
            2 => self.download_settings(cx),
            3 => self.file_settings(cx),
            4 => col()
            .child(group("Reading state"))
            .child(preference(
                "Reading state file",
                row()
                    .child(button(cx, "Save", false, |s, cx| {
                        s.reading_file(true, cx)
                    }))
                    .child(button(cx, "Load", false, |s, cx| {
                        s.reading_file(false, cx)
                    })),
            ))
            .child(div().text_color(rgb(0x817f7f)).child(
                "Move your reading progress for imported books between MangaPoint and the website.",
            ))
                .child(group("Animations"))
                .child(setting(
                    "Animation style",
                    row().children(
                        [
                            ("Clean", library::Animations::Clean),
                            ("Snappy", library::Animations::Snappy),
                        ]
                        .into_iter()
                        .map(|(name, value)| {
                            button(cx, name, self.settings.animations == value, move |s, _| {
                                s.settings.animations = value;
                                s.save()
                            })
                        }),
                    ),
                ))
                .child(setting(
                    "Reader controls",
                    button(
                        cx,
                        if self.settings.reader_bars_always {
                            "Always visible"
                        } else {
                            "Tap to hide"
                        },
                        self.settings.reader_bars_always,
                        |s, _| {
                            s.settings.reader_bars_always ^= true;
                            s.save()
                        },
                    ),
                )),
            _ => self.about_view(cx),
        };
        div()
            .flex()
            .w_full()
            .justify_center()
            .pt(px(if compact {
                4.
            } else {
                (h * 0.11).clamp(8., 120.)
            }))
            .child(
                div()
                    .flex()
                    .w_full()
                    .when(!compact, |e| e.max_w(px(1077.)).pr(px(226.)))
                    .gap(px(if compact { 22. } else { 56. }))
                    .when(compact, |v| v.flex_col())
                    .child(nav)
                    .child(controls.min_w_0().flex_1()),
            )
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
fn group(name: &'static str) -> Div {
    div()
        .mt_3()
        .pb_1()
        .text_color(white())
        .text_size(px(17.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(name)
}
fn preference(name: &'static str, control: impl IntoElement) -> Div {
    row()
        .py_2()
        .gap_3()
        .flex_wrap()
        .justify_between()
        .border_b_1()
        .border_color(rgb(SUB))
        .child(div().min_w(px(155.)).flex_1().child(name))
        .child(control)
}
fn toggle(
    cx: &Context<Point>,
    id: &'static str,
    on: bool,
    action: impl Fn(&mut Point, bool) + 'static,
) -> Stateful<Div> {
    switch(cx, id, on, move |s, value| {
        action(s, value);
        s.save();
    })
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
        .rounded_full()
        .pl(px(if on { 22. } else { 2. }))
        .flex_none()
        .pt(px(2.))
        .items_start()
        .bg(rgb(if on { INK } else { THIRD }))
        .child(
            div()
                .size(px(20.))
                .rounded_full()
                .bg(rgb(if on { DARK } else { 0x817f7f })),
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            action(s, !on);
            cx.notify()
        }))
}
impl Point {
    fn download_settings(&self, cx: &Context<Self>) -> Div {
        use DownloadSpeed::*;
        let d = &self.settings.download;
        let speeds = row().flex_wrap().gap_1().children(
            [
                (Gentle, "Gentle"),
                (Normal, "Normal"),
                (Fast, "Fast"),
                (Ultra, "Ultra"),
                (Custom, "Advanced"),
            ]
            .into_iter()
            .map(|(speed, name)| {
                button(cx, name, d.speed == speed, move |s, _| {
                    s.settings.download.speed = speed;
                    s.save()
                })
                .px_3()
                .debug_selector(move || format!("speed-{name}"))
            }),
        );
        let mut controls = col()
            .gap_1()
            .child(group("Speed"))
            .child(preference("Download speed", speeds));
        if d.speed == Custom {
            for (i, name) in ["Chapters at a time", "Pages in flight"]
                .into_iter()
                .enumerate()
            {
                controls = controls.child(preference(
                    name,
                    div()
                        .w(px(98.))
                        .debug_selector(move || format!("limit-{i}"))
                        .child(Input::new(&self.limits[i])),
                ));
            }
        }
        let quality = row().gap_1().children(
            [
                (PageQuality::Ultra, "Ultra save"),
                (PageQuality::Save, "Save"),
                (PageQuality::Full, "Full"),
            ]
            .into_iter()
            .map(|(quality, name)| {
                button(
                    cx,
                    name,
                    quality == self.settings.page_quality,
                    move |s, _| {
                        s.settings.page_quality = quality;
                        s.save()
                    },
                )
                .debug_selector(move || format!("quality-{name}"))
            }),
        );
        controls
            .child(group("Mixing sources"))
            .child(preference(
                "Share chapters between sources",
                toggle(cx, "spread-sources", d.spread_sources, |s, v| {
                    s.settings.download.spread_sources = v
                }),
            ))
            .child(preference(
                "Race every source",
                toggle(cx, "race-sources", d.race_sources, |s, v| {
                    s.settings.download.race_sources = v
                }),
            ))
            .child(
                div()
                    .text_color(rgb(0x817f7f))
                    .text_size(px(13.))
                    .child("Using multiple sources can mix translations within a series."),
            )
            .child(group("Notifications"))
            .child(preference(
                "Tell me when something finishes",
                toggle(cx, "notifications", self.settings.notifications, |s, v| {
                    s.settings.notifications = v
                }),
            ))
            .child(group("Saved pages"))
            .child(preference("Page quality", quality))
            .when(self.settings.page_quality != PageQuality::Full, |el| {
                el.child(preference(
                    "Keep colors (uses more space)",
                    toggle(
                        cx,
                        "keep-color",
                        self.settings.keeps_color_in_downloads(),
                        |s, v| s.settings.download.keep_color = v,
                    ),
                ))
            })
    }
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
    fn storage_location(&self, export: bool, cx: &Context<Self>) -> Div {
        let path = if export {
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
        row()
            .gap_2()
            .w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(path.display().to_string()),
            )
            .child(button(cx, "Choose folder…", false, move |s, cx| {
                s.pick_storage(export, cx)
            }))
    }
    fn file_settings(&self, cx: &Context<Self>) -> Div {
        col()
            .gap_2()
            .child(group("Library"))
            .child(preference(
                "Your library",
                format!(
                    "{} · {}",
                    quantity(self.db.series.len(), "book"),
                    wording::human_bytes(self.db.total_bytes())
                ),
            ))
            .child(group("Exported files"))
            .child("Save to folder")
            .child(
                div()
                    .id("export-location")
                    .child(self.storage_location(true, cx)),
            )
            .child(preference(
                "Save to reader",
                button(cx, "Your reader", false, |s, _| {
                    s.leave_editor(devices::Leave::Section(0))
                }),
            ))
            .child(group("Downloaded chapters"))
            .child("Download folder")
            .child(
                div()
                    .id("download-location")
                    .child(self.storage_location(false, cx)),
            )
            .child(preference(
                "Ask each time",
                toggle(
                    cx,
                    "ask-download",
                    self.settings.ask_download_folder,
                    |s, v| s.settings.ask_download_folder = v,
                ),
            ))
            .child(preference(
                "Open the downloads folder",
                button(cx, "Open folder", false, |s, _| {
                    s.send(Command::OpenLibraryFolder, "Opening…")
                }),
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
    help: Option<&'static str>,
    note: Option<String>,
    control: impl IntoElement,
) -> Div {
    let heading = row()
        .gap(px(6.))
        .child(div().min_w_0().font_weight(FontWeight::MEDIUM).child(name))
        .when_some(help, |e, tip| e.child(field_help(name, tip)));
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
