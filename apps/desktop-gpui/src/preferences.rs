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
    pub fn settings_view(&self, cx: &Context<Self>) -> Div {
        let section = if self.page == Sources {
            1
        } else {
            self.ui.section
        };
        let compact = self.library_width <= 1028.;
        let mut nav = if compact {
            row().flex_wrap().gap_2()
        } else {
            col().w(px(170.)).flex_none().gap_5().items_start()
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
            _ => col()
                .child(preference("Version",div().child(format!("MangaPoint {} · GPUI",env!("CARGO_PKG_VERSION")))))
                .child(preference("Catalog engine",div().child(format!("Suwayomi {}",catalog::release::VERSION_TAG))))
                .child(preference("Your data",button(cx,"Open folder",false,|_,cx|cx.open_with_system(service::paths().root()))))
                .child(div().text_sm().child(service::paths().root().display().to_string()))
                .child(button(cx, "Project on GitHub", false, |_, cx| {
                    cx.open_url("https://github.com/W1seGit/MangaPoint")
                })),
        };
        div()
            .flex()
            .w_full()
            .justify_center()
            .pt(px(if compact { 4. } else { 78. }))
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
    row()
        .id(id)
        .debug_selector(move || id.into())
        .cursor_pointer()
        .h(px(26.))
        .w(px(46.))
        .rounded_full()
        .px(px(3.))
        .bg(rgb(if on { INK } else { THIRD }))
        .when(on, |el| el.justify_end())
        .child(
            div()
                .size(px(20.))
                .rounded_full()
                .bg(rgb(if on { DARK } else { INK })),
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            action(s, !on);
            s.save();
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
    pub fn folder_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.ask_folder {
            return None;
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000099))
                .child(
                    col()
                        .w(px(530.))
                        .max_w(relative(0.94))
                        .p_6()
                        .rounded(px(25.))
                        .bg(rgb(BG))
                        .child(label("Download chapters"))
                        .child(self.storage_location(false, cx))
                        .child(preference(
                            "Ask each time",
                            toggle(
                                cx,
                                "ask-next-time",
                                self.settings.ask_download_folder,
                                |s, v| s.settings.ask_download_folder = v,
                            ),
                        ))
                        .child(
                            row()
                                .justify_end()
                                .child(button(cx, "Cancel", false, |s, _| s.ask_folder = false))
                                .child(
                                    button(cx, "Download", true, |s, _| s.download_chapters())
                                        .debug_selector(|| "confirm-download".into()),
                                ),
                        ),
                ),
        )
    }
}
