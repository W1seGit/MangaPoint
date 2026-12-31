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
    fn reader_settings(&self, cx: &Context<Self>) -> Div {
        let active = self.settings.device_profile();
        let mut readers = row().flex_wrap();
        let mut profiles = self.settings.devices();
        if !profiles.iter().any(|d| d.id == active.id) {
            profiles.insert(0, active.clone());
        }
        for d in profiles {
            readers = readers.child(div().id(SharedString::from(d.id.clone())).child(button(
                cx,
                d.name,
                d.id == active.id,
                move |s, _| {
                    s.settings.device = d.id.clone();
                    s.ui.add_device = false;
                    s.save()
                },
            )));
        }
        readers = readers.child(button(
            cx,
            if self.ui.add_device {
                "Close"
            } else {
                "+ Add device"
            },
            false,
            |s, _| s.ui.add_device ^= true,
        ));
        let view = col().gap_5().child(readers);
        if self.ui.add_device {
            let query = self.device_query.read(cx).value();
            let mut known = device_profiles::builtin();
            known.retain(|p| {
                query.trim().is_empty()
                    || device_profiles::match_rank(&query, &format!("{} {}", p.maker, p.name))
                        .is_some()
            });
            known.sort_by_key(|d| device_profiles::match_rank(&query, &d.name));
            let mut list = col().gap_1();
            for d in known {
                let id = d.id.clone();
                list = list.child(
                    row()
                        .id(SharedString::from(format!("device-{}", id)))
                        .p_2()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|e| e.bg(rgb(THIRD)))
                        .child(div().flex_1().truncate().child(d.name.clone()))
                        .child(d.size_label())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if !s.settings.custom_devices.iter().any(|p| p.id == id) {
                                s.settings.custom_devices.push(d.clone())
                            }
                            s.settings.device = id.clone();
                            s.ui.add_device = false;
                            s.save();
                            cx.notify()
                        })),
                );
            }
            return view
                .child(label("Add a reader"))
                .child(Input::new(&self.device_query).cleanable(true))
                .child(
                    div()
                        .id("matches")
                        .max_h(px(255.))
                        .overflow_y_scroll()
                        .child(list),
                )
                .child("Custom dimensions")
                .child(
                    row().flex_wrap().children(
                        self.custom
                            .iter()
                            .map(|input| div().min_w(px(100.)).flex_1().child(Input::new(input))),
                    ),
                )
                .child(button(cx, "Add custom reader", true, |s, cx| {
                    s.add_reader(cx)
                }));
        }
        let mut formats = row().flex_wrap();
        for fmt in OutputFormat::ALL {
            formats = formats.child(button(
                cx,
                fmt.label(),
                self.settings.conversion.output() == fmt,
                move |s, _| {
                    s.settings.conversion.set_output(fmt);
                    s.save()
                },
            ))
        }
        let id = active.id.clone();
        view.child(label(active.name.to_uppercase()))
            .child(setting(
                "Screen",
                row()
                    .flex_wrap()
                    .child(active.size_label())
                    .child(active.inches_label())
                    .child(format!("{} ppi", active.ppi)),
            ))
            .child(setting(
                "Color screen",
                row()
                    .child(button(cx, "No color", !active.color, |s, _| {
                        s.set_color(false)
                    }))
                    .child(button(cx, "Color", active.color, |s, _| s.set_color(true))),
            ))
            .child(setting("File format", formats))
            .child(setting(
                "Orientation",
                row().flex_wrap().children(
                    [
                        library::Orientation::Portrait,
                        library::Orientation::Landscape,
                    ]
                    .into_iter()
                    .map(|o| {
                        button(
                            cx,
                            format!("{o:?}"),
                            self.settings.conversion.orientation == o,
                            move |s, _| {
                                s.settings.conversion.orientation = o;
                                s.save()
                            },
                        )
                    }),
                ),
            ))
            .when(
                self.settings.custom_devices.iter().any(|d| d.id == id),
                |e| {
                    e.child(button(
                        cx,
                        if self.confirm {
                            "Confirm removal"
                        } else {
                            "Remove reader"
                        },
                        false,
                        move |s, _| {
                            if !s.confirm {
                                s.confirm = true;
                                return;
                            }
                            s.settings.custom_devices.retain(|d| d.id != id);
                            s.settings.device = s
                                .settings
                                .custom_devices
                                .first()
                                .map(|d| d.id.clone())
                                .unwrap_or_default();
                            s.confirm = false;
                            s.save();
                        },
                    ))
                },
            )
    }
    fn set_color(&mut self, color: bool) {
        let mut profile = self.settings.device_profile();
        profile.color = color;
        self.settings.device = profile.id.clone();
        if let Some(d) = self
            .settings
            .custom_devices
            .iter_mut()
            .find(|d| d.id == profile.id)
        {
            *d = profile
        } else {
            self.settings.custom_devices.push(profile)
        }
        self.save()
    }
    pub fn settings_view(&self, cx: &Context<Self>) -> Div {
        let section = if self.page == Sources {
            1
        } else {
            self.ui.section
        };
        let compact = self.library_width < 820.;
        let mut nav = if compact {
            row().flex_wrap().gap_2()
        } else {
            col().w(px(190.)).flex_none().gap_3()
        };
        for (i, name) in SECTIONS.into_iter().enumerate() {
            nav = nav.child(
                button(cx, name, i == section, move |s, _| {
                    s.ui.section = i;
                    s.go(Settings);
                })
                .font_family(PIXEL)
                .text_size(px(21.))
                .justify_start()
                .when(!compact, |el| el.w_full()),
            );
        }
        let controls = match section {
            0 => self.reader_settings(cx),
            1 => self.sources_view(cx),
            2 => {
                use library::PageQuality::*;
                col()
                    .child(label("Downloads"))
                    .child("Choose how much detail to keep in downloaded pages.")
                    .child(
                        row().flex_wrap().children(
                            [("Smallest", Ultra), ("Optimized", Save), ("Original", Full)]
                                .into_iter()
                                .map(|(name, mode)| {
                                    button(
                                        cx,
                                        name,
                                        self.settings.page_quality == mode,
                                        move |s, _| {
                                            s.settings.page_quality = mode;
                                            s.save()
                                        },
                                    )
                                }),
                        ),
                    )
            }
            3 => {
                let folder = service::files(&service::paths(), &self.settings)
                    .root()
                    .to_owned();
                col()
                    .child(label("Files"))
                    .child("Library folder")
                    .child(folder.display().to_string())
                    .child(button(cx, "Show folder", false, move |_, cx| {
                        cx.reveal_path(&folder)
                    }))
                    .child("Export folder")
                    .child(
                        self.settings
                            .export
                            .output_dir
                            .clone()
                            .unwrap_or_else(|| service::paths().default_export_dir())
                            .display()
                            .to_string(),
                    )
                    .child(button(cx, "Choose export folder", false, |_, cx| {
                        cx.spawn(async move |view, cx| {
                            if let Some(path) = rfd::AsyncFileDialog::new().pick_folder().await {
                                let _ = view.update(cx, |s, cx| {
                                    s.settings.export.output_dir = Some(path.path().to_owned());
                                    s.save();
                                    cx.notify()
                                });
                            }
                        })
                        .detach()
                    }))
            }
            4 => col()
                .child(label("Preferences"))
                .child(setting(
                    "Animations",
                    row().children(
                        [
                            ("Full", library::Animations::Clean),
                            ("Reduced", library::Animations::Snappy),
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
                .child(label("MangaPoint"))
                .child(format!("Native desktop · {}", env!("CARGO_PKG_VERSION")))
                .child("Built with GPUI")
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
                    .max_w(px(930.))
                    .gap_8()
                    .when(compact, |v| v.flex_col())
                    .child(nav)
                    .child(controls.min_w_0().flex_1()),
            )
    }
}
