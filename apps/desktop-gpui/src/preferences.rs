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
                    .when(!compact, |e| e.max_w(px(1077.)).pr(px(226.)))
                    .gap(px(if compact { 22. } else { 56. }))
                    .when(compact, |v| v.flex_col())
                    .child(nav)
                    .child(controls.min_w_0().flex_1()),
            )
    }
}
