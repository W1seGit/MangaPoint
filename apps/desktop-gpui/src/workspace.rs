//! Export works in source-page coordinates. Preview rendering runs outside the
//! catalog worker so dragging a crop never queues stale work behind a download.
use super::*;
use scene::*;

#[derive(Default)]
pub(super) struct Ui {
    pub page: usize,
    chapter: usize,
    cache: preview::Cache,
    count: usize,
    crop_key: Option<(String, String)>,
    crop_scope: library::CropScope,
    dimensions: Option<(u32, u32)>,
    pub section: usize,
    pub add_device: bool,
    pub reader_options: bool,
    pub reader_chapters: bool,
    pub hidden: bool,
    preview_job: Option<Task<()>>,
    preview_error: Option<String>,
    generation: u64,
    tab: usize,
    compare: bool,
    pub destination: Option<library::ExportMethod>,
    pub wifi_for: Option<String>,
}
fn wrap() -> Div {
    row().flex_wrap().gap_2()
}
fn section(name: &'static str) -> Div {
    div()
        .text_color(white())
        .font_family(PIXEL)
        .text_size(px(18.))
        .child(name)
}
fn bar(name: &'static str) -> Div {
    section(name)
        .bg(rgb(THIRD))
        .px_4()
        .py_2()
        .w_full()
        .flex_none()
}
fn chapter_at<'a>(
    chapters: &'a [library::DownloadedChapter],
    selected: &BTreeSet<String>,
    index: usize,
) -> Option<&'a library::DownloadedChapter> {
    chapters
        .iter()
        .filter(|c| selected.contains(&c.key))
        .nth(index)
}
fn image_from_preview(image: pipeline::PreviewImage) -> Arc<Image> {
    let format = if image.mime == "image/jpeg" {
        ImageFormat::Jpeg
    } else {
        ImageFormat::Png
    };
    Arc::new(Image::from_bytes(format, image.bytes))
}
impl Point {
    pub fn first_preview(&mut self) {
        self.ui.page = 0;
        self.ui.chapter = 0;
        self.ui.wifi_for = None;
        self.reset_preview();
    }
    pub fn release_preview(&mut self) {
        self.reset_preview();
        self.ui.cache = Default::default();
        self.ui.generation = 0;
    }
    pub fn reset_preview(&mut self) {
        self.source = None;
        self.ui.count = 0;
        self.ui.crop_key = None;
        self.ui.dimensions = None;
        self.crop = Default::default();
        self.refresh_crop();
    }
    pub fn refresh_crop(&mut self) {
        self.ui.generation = self.ui.cache.invalidate();
        self.ui.preview_job = None;
        self.ui.preview_error = None;
        self.preview = None;
    }
    fn move_preview(&mut self, forward: bool) {
        if self.ui.count == 0 {
            return;
        }
        if forward {
            if self.ui.page + 1 < self.ui.count {
                self.ui.page += 1
            } else if self.ui.chapter + 1 < self.export_keys.len() {
                self.ui.chapter += 1;
                self.ui.page = 0
            } else {
                return;
            }
        } else if self.ui.page > 0 {
            self.ui.page -= 1
        } else if self.ui.chapter > 0 {
            self.ui.chapter -= 1;
            self.ui.page = usize::MAX
        } else {
            return;
        }
        self.reset_preview();
    }
    fn apply_crop(&mut self, crop: Option<library::CropRect>) {
        let Some((chapter, key)) = &self.ui.crop_key else {
            return;
        };
        self.edits.crops.set(self.ui.crop_scope, chapter, key, crop);
        self.save_edits();
    }
    pub fn ensure_preview(&mut self, cx: &Context<Self>) {
        if self.ui.preview_job.is_some()
            || self.preview.is_some()
            || self.drag.is_some()
            || self.ui.preview_error.is_some()
        {
            return;
        }
        let Some(book) = self.db.find(&self.book) else {
            return;
        };
        let Some(chapter) = chapter_at(&book.chapters, &self.export_keys, self.ui.chapter) else {
            return;
        };
        let (id, key) = (book.id.clone(), chapter.key.clone());
        let files = service::files(&service::paths(), &self.settings);
        let generation = self.ui.generation;
        let request = preview::Request {
            generation,
            opts: pipeline::process_options_for(
                &self.settings.device_profile(),
                &self.edits.conversion,
            ),
            chapter: key.clone(),
            page: self.ui.page,
            crops: self.edits.crops.clone(),
            draft: self.ui.crop_key.is_some().then_some(self.crop),
            compare: self.ui.compare && self.source.is_none(),
        };
        let cache = self.ui.cache.clone();
        let delay = if self.ui.crop_key.is_some() { 35 } else { 65 };
        self.ui.preview_job = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let paths = files.page_files(&id, &request.chapter);
                    cache.render(&paths, request)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.ui.generation != generation || s.page != Export {
                    return;
                }
                match result {
                    Ok(frame) => {
                        s.ui.count = frame.count;
                        s.ui.page = frame.index;
                        s.crop = frame.crop;
                        if s.ui.crop_key.is_none() {
                            s.ui.crop_scope = s
                                .edits
                                .crops
                                .scope_for(&key, &frame.key)
                                .unwrap_or_default();
                            s.ui.crop_key = Some((key, frame.key));
                        }
                        if let Some(source) = frame.source {
                            let ratio = source.width as f32 / source.height as f32;
                            s.source = Some((image_from_preview(source), ratio));
                        }
                        s.ui.dimensions = Some((frame.output.width, frame.output.height));
                        s.preview = Some(image_from_preview(frame.output));
                    }
                    Err(error) => s.ui.preview_error = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
    }
    fn reader_outputs(&self) -> Vec<OutputFormat> {
        let formats = self.settings.reader_setup().formats;
        OutputFormat::ALL
            .into_iter()
            .filter(|fmt| {
                self.settings.custom_devices.is_empty()
                    || formats.is_empty()
                    || formats.iter().any(|f| f.eq_ignore_ascii_case(fmt.label()))
            })
            .collect()
    }
    fn save_edits(&mut self) {
        let Some(book) = self.db.series.iter_mut().find(|b| b.id == self.book) else {
            return;
        };
        self.edits.overridden = self
            .edits
            .preset
            .as_ref()
            .and_then(|id| self.presets.find(id))
            .map(|entry| entry.preset.settings.differing(&self.edits.conversion))
            .unwrap_or_default();
        self.edits.apply(book);
        let _ = self.tx.try_send((
            Command::SaveSeries(self.book.clone(), Box::new(self.edits.clone())),
            CancelFlag::new(),
        ));
        self.reset_preview();
    }
    pub fn fit_reader_output(&mut self) {
        if self.book.is_empty() {
            return;
        }
        let available = self.reader_outputs();
        if !available.contains(&self.edits.conversion.output())
            && let Some(&first) = available.first()
        {
            self.edits.conversion.set_output(first);
            self.save_edits();
        }
    }
    pub fn sync_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ui.wifi_for.as_ref() != Some(&self.settings.device) {
            let setup = self.settings.reader_setup();
            self.wifi.update(cx, |field, cx| {
                field.set_value(setup.wifi_url.unwrap_or_default(), window, cx)
            });
            self.ui.wifi_for = Some(self.settings.device.clone());
            self.fit_reader_output();
        }
    }
    fn options(&self, cx: &Context<Self>) -> Div {
        let mut formats = wrap();
        for fmt in self.reader_outputs() {
            formats = formats.child(button(
                cx,
                fmt.label(),
                self.edits.conversion.output() == fmt,
                move |s, _| {
                    s.edits.conversion.set_output(fmt);
                    s.save_edits()
                },
            ));
        }
        let mut options = col()
            .p_3()
            .gap_3()
            .child(section("Output format"))
            .child(formats)
            .child(
                wrap()
                    .child(button(
                        cx,
                        "Auto levels",
                        self.edits.conversion.auto_levels,
                        |s, _| {
                            s.edits.conversion.auto_levels ^= true;
                            s.save_edits()
                        },
                    ))
                    .when(
                        self.edits
                            .conversion
                            .offers_color(&self.settings.device_profile()),
                        |el| {
                            el.child(button(
                                cx,
                                "Black and white",
                                self.edits.conversion.black_and_white,
                                |s, _| {
                                    s.edits.conversion.black_and_white ^= true;
                                    s.save_edits()
                                },
                            ))
                        },
                    )
                    .child(button(cx, "One file per chapter", self.separate, |s, _| {
                        s.separate ^= true
                    })),
            );
        let mut presets = wrap().id("presets");
        for entry in self.presets.all() {
            let p = entry.preset;
            let active = self.edits.preset.as_ref() == Some(&p.id);
            presets = presets.child(button(cx, p.name, active, move |s, _| {
                s.edits.preset = Some(p.id.clone());
                let format = s.edits.conversion.output();
                s.edits.conversion = p.settings.clone();
                s.edits.conversion.set_output(format);
                s.save_edits()
            }));
        }
        options = options.child(section("Presets")).child(presets).child(
            row()
                .child(div().flex_1().child(Input::new(&self.preset_name)))
                .child(button(cx, "Save preset", false, |s, cx| {
                    s.send(
                        Command::SavePreset(
                            s.preset_name.read(cx).value().to_string(),
                            s.edits.conversion.clone(),
                        ),
                        "Saving…",
                    )
                })),
        );
        let mut spreads = wrap().id("spread");
        use converter::SpreadMode::*;
        for (name, mode) in [("Fit", Fit), ("Split", Split), ("Rotate", Rotate)] {
            spreads = spreads.child(button(
                cx,
                name,
                self.edits.conversion.spread == mode,
                move |s, _| {
                    s.edits.conversion.spread = mode;
                    s.save_edits()
                },
            ));
        }
        options = options
            .child(section("Double-page spreads"))
            .child(spreads)
            .child(
                wrap()
                    .child(button(
                        cx,
                        "Trim margins",
                        self.edits.conversion.crop == converter::CropMode::Margins,
                        |s, _| {
                            use converter::CropMode::*;
                            let c = &mut s.edits.conversion;
                            c.crop = if c.crop == Full { Margins } else { Full };
                            s.save_edits();
                        },
                    ))
                    .child(button(
                        cx,
                        "Landscape",
                        self.edits.conversion.orientation == library::Orientation::Landscape,
                        |s, _| {
                            use library::Orientation::*;
                            let c = &mut s.edits.conversion;
                            c.orientation = if c.orientation == Portrait {
                                Landscape
                            } else {
                                Portrait
                            };
                            s.save_edits();
                        },
                    )),
            );
        let mut dither = wrap().id("dither");
        use converter::Dither::*;
        for (name, mode) in [
            ("Threshold", Threshold),
            ("Floyd–Steinberg", FloydSteinberg),
            ("Atkinson", Atkinson),
            ("Ordered", Ordered),
        ] {
            dither = dither.child(button(
                cx,
                name,
                self.edits.conversion.dither == mode,
                move |s, _| {
                    s.edits.conversion.dither = mode;
                    s.save_edits()
                },
            ));
        }
        options = options.child(section("Dithering")).child(dither);
        let mut layout = wrap().id("layout");
        use converter::Layout::*;
        for (name, mode) in [("Automatic", Auto), ("Manga", Manga), ("Webtoon", Webtoon)] {
            layout = layout.child(button(
                cx,
                name,
                self.edits.conversion.layout == mode,
                move |s, _| {
                    s.edits.conversion.layout = mode;
                    s.save_edits()
                },
            ));
        }
        options = options.child(section("Page layout")).child(layout);
        let Some((chapter, key)) = &self.ui.crop_key else {
            return options;
        };
        let inherited = match self.edits.crops.scope_for(chapter, key) {
            Some(library::CropScope::Page) => "Saved on this page",
            Some(library::CropScope::Chapter) => "Inherited from this chapter",
            Some(library::CropScope::Series) => "Inherited from this series",
            None => "No manual crop saved",
        };
        let modified = self.edits.crops.effective(chapter, key).unwrap_or_default() != self.crop;
        options = options.child(section("Manual crop")).child(format!(
            "{inherited}{}",
            if modified { " · unsaved changes" } else { "" }
        ));
        for (i, name) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
            let change = move |s: &mut Self, delta: f32| {
                let mut edges = s.crop.as_array();
                edges[i] = (edges[i] + delta).clamp(0., (0.99 - edges[(i + 2) % 4]).max(0.));
                let [left, top, right, bottom] = edges;
                s.crop = library::CropRect {
                    left,
                    top,
                    right,
                    bottom,
                };
                s.refresh_crop();
            };
            options = options.child(
                row()
                    .id(("crop", i))
                    .child(format!(
                        "{name} crop  {:.0}%",
                        self.crop.as_array()[i] * 100.
                    ))
                    .child(div().flex_1())
                    .child(button(cx, "−", false, move |s, _| change(s, -0.01)))
                    .child(button(cx, "+", false, move |s, _| change(s, 0.01))),
            );
        }
        use library::CropScope::*;
        let mut scopes = wrap();
        for (name, scope) in [
            ("This page", Page),
            ("Chapter", Chapter),
            ("Series", Series),
        ] {
            scopes = scopes.child(button(
                cx,
                name,
                self.ui.crop_scope == scope,
                move |s, _| s.ui.crop_scope = scope,
            ));
        }
        options.child(section("Apply to")).child(scopes).child(
            wrap()
                .child(button(cx, "Apply crop", true, |s, _| {
                    s.apply_crop(Some(s.crop))
                }))
                .child(button(cx, "Clear crop", false, |s, _| s.apply_crop(None)))
                .when(modified, |el| {
                    el.child(button(cx, "Discard", false, |s, _| s.reset_preview()))
                }),
        )
    }
    pub fn export_view(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let Some(book) = self.db.find(&self.book) else {
            return col();
        };
        let total: usize = book
            .chapters
            .iter()
            .filter(|c| self.export_keys.contains(&c.key))
            .map(|c| c.pages)
            .sum();
        let narrow = w < 1080.;
        let side = (w * 0.215).clamp(280., 360.);
        let middle = if narrow { w } else { w - side * 2. };
        let pair = self.ui.compare && middle >= 520.;
        let available = if pair {
            middle / 2. - 32.
        } else {
            middle - 48.
        };
        let reader = self.settings.device_profile();
        let mut frame = col().gap_0().size_full().text_size(px(14.));
        if narrow {
            frame = frame.child(
                row().p_2().justify_center().children(
                    ["Preview", "Edit", "Send to"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, title)| {
                            button(cx, title, self.ui.tab == i, move |s, _| s.ui.tab = i)
                        }),
                ),
            );
        }
        let mut panes = row().gap_0().items_stretch().min_h_0().flex_1();
        if !narrow || self.ui.tab == 1 {
            panes = panes.child(
                col()
                    .gap_0()
                    .bg(rgb(DARK))
                    .w(px(if narrow { w } else { side }))
                    .child(bar("Edit"))
                    .child(
                        div()
                            .id("edit-panel")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(self.options(cx)),
                    )
                    .child(bar("Series"))
                    .child(
                        col()
                            .p_3()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(LIGHT))
                                    .child(book.title.clone()),
                            )
                            .child(button(cx, "Choose book", false, |s, _| {
                                s.book.clear();
                                s.release_preview()
                            })),
                    ),
            );
        }
        if !narrow || self.ui.tab == 0 {
            let title = chapter_at(&book.chapters, &self.export_keys, self.ui.chapter)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            let mut tools = wrap()
                .p_3()
                .justify_center()
                .child(div().max_w(px(240.)).truncate().child(title))
                .child(
                    button(cx, "‹", false, |s, _| s.move_preview(false))
                        .debug_selector(|| "preview-previous".into()),
                )
                .child(if self.ui.count == 0 {
                    "…".into()
                } else {
                    format!("Page {} / {}", self.ui.page + 1, self.ui.count)
                })
                .child(
                    button(cx, "›", false, |s, _| s.move_preview(true))
                        .debug_selector(|| "preview-next".into()),
                )
                .child(
                    button(cx, "Compare", self.ui.compare, |s, _| {
                        s.ui.compare ^= true;
                        if s.ui.compare && s.source.is_none() {
                            s.refresh_crop()
                        }
                    })
                    .debug_selector(|| "preview-compare".into()),
                );
            if self.ui.compare && narrow && self.ui.crop_key.is_some() {
                tools = tools.child(button(cx, "Apply crop", true, |s, _| {
                    s.apply_crop(Some(s.crop))
                }));
            }
            let mut images = div()
                .flex()
                .justify_center()
                .items_center()
                .gap_4()
                .w_full()
                .when(!pair, |el| el.flex_col());
            if self.ui.compare
                && let Some((image, ratio)) = self.source.clone()
            {
                images = images.child(
                    col()
                        .items_center()
                        .w(px(available))
                        .child("Source · drag edges to crop")
                        .child(self.crop_editor(image, ratio, available, cx)),
                );
            }
            let (width, height) = self.ui.dimensions.unwrap_or((reader.width, reader.height));
            let mut output = col()
                .items_center()
                .w(px(available))
                .child(format!("{} · {} × {}", reader.name, width, height));
            if let Some(image) = self.preview.clone() {
                output = output.child(
                    img(image)
                        .w_full()
                        .h(px((h - 260.).max(235.)))
                        .object_fit(ObjectFit::Contain),
                );
            } else if let Some(error) = &self.ui.preview_error {
                output = output.child(error.clone()).child(button(
                    cx,
                    "Retry preview",
                    false,
                    |s, _| s.reset_preview(),
                ));
            } else if self.drag.is_none() {
                output = output.child(if total == 0 {
                    "Select chapters to preview"
                } else {
                    "Rendering preview…"
                });
            }
            panes = panes.child(
                col().flex_1().min_w_0().child(tools).child(
                    div()
                        .id("preview")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(images.child(output)),
                ),
            );
        }
        if !narrow || self.ui.tab == 2 {
            let all = self.export_keys.len() == book.chapters.len();
            let chapters = uniform_list(
                "send-chapters",
                book.chapters.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    let Some(b) = s.db.find(&s.book) else {
                        return vec![];
                    };
                    range
                        .filter_map(|i| {
                            let c = b.chapters.get(i)?;
                            let key = c.key.clone();
                            let selected = s.export_keys.contains(&key);
                            Some(
                                row()
                                    .id(("export-ch", i))
                                    .px_3()
                                    .h(px(36.))
                                    .cursor_pointer()
                                    .hover(|el| el.bg(rgb(SUB)))
                                    .child(if selected { "☑" } else { "☐" })
                                    .child(div().flex_1().truncate().child(c.name.clone()))
                                    .child(quantity(c.pages, "page"))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if !s.export_keys.remove(&key) {
                                            s.export_keys.insert(key.clone());
                                        }
                                        s.first_preview();
                                        cx.notify()
                                    })),
                            )
                        })
                        .collect()
                }),
            )
            .flex_1();
            use library::ExportMethod::{Usb, WiFi};
            let setup = self.settings.reader_setup();
            let mut readers = wrap();
            for device in self.settings.devices() {
                let id = device.id;
                readers = readers.child(button(
                    cx,
                    device.name,
                    self.settings.device == id,
                    move |s, _| {
                        s.settings.device = id.clone();
                        s.reader_changed();
                    },
                ));
            }
            let destination = col()
                .p_3()
                .child(section("Reader"))
                .child(readers.child(button(cx, "Edit readers", false, |s, _| {
                    s.ui.section = 0;
                    s.ui.add_device = false;
                    s.go(Settings);
                })))
                .child(section("Send to"))
                .child(
                    wrap()
                        .child(button(
                            cx,
                            "Folder on this computer",
                            self.ui.destination.is_none(),
                            |s, _| s.ui.destination = None,
                        ))
                        .when(setup.usb, |el| {
                            el.child(button(
                                cx,
                                "USB",
                                self.ui.destination == Some(Usb),
                                |s, _| s.ui.destination = Some(Usb),
                            ))
                        })
                        .when(setup.wifi, |el| {
                            el.child(button(
                                cx,
                                "Wi-Fi",
                                self.ui.destination == Some(WiFi),
                                |s, _| s.ui.destination = Some(WiFi),
                            ))
                        }),
                )
                .when(self.ui.destination == Some(WiFi), |el| {
                    el.child(Input::new(&self.wifi))
                })
                .when(self.ui.destination.is_some(), |el| {
                    el.child(format!("Folder on reader · {}", setup.folder))
                })
                .child(format!(
                    "{} · {}",
                    quantity(self.export_keys.len(), "chapter"),
                    quantity(total, "page")
                ))
                .child(button(
                    cx,
                    format!("Export {}", self.edits.conversion.output().label()),
                    true,
                    |s, cx| {
                        if s.ui.destination == Some(WiFi) {
                            s.send_wifi(cx)
                        } else {
                            s.file_dialog(true, true, cx)
                        }
                    },
                ));
            panes = panes.child(
                col()
                    .bg(rgb(DARK))
                    .gap_0()
                    .w(px(if narrow { w } else { side }))
                    .child(bar("Chapters"))
                    .child(row().p_2().child(button(
                        cx,
                        if all {
                            "Clear selection"
                        } else {
                            "Every chapter"
                        },
                        all,
                        move |s, _| {
                            s.export_keys.clear();
                            if !all && let Some(b) = s.db.find(&s.book) {
                                s.export_keys
                                    .extend(b.chapters.iter().map(|c| c.key.clone()));
                            }
                            s.first_preview()
                        },
                    )))
                    .child(chapters)
                    .child(bar("Send to"))
                    .child(
                        div()
                            .id("destination")
                            .max_h(px((h * 0.50).max(190.)))
                            .overflow_y_scroll()
                            .child(destination),
                    ),
            );
        }
        frame.child(panes)
    }
}
#[cfg(test)]
mod tests {
    use super::chapter_at;
    #[test]
    fn skips_unselected_chapters() {
        let chapters =
            [("one", 2), ("two", 9), ("three", 3)].map(|(key, pages)| library::DownloadedChapter {
                key: key.into(),
                pages,
                ..Default::default()
            });
        let keys = ["one".into(), "three".into()].into_iter().collect();
        assert_eq!(chapter_at(&chapters, &keys, 0).unwrap().key, "one");
        assert_eq!(chapter_at(&chapters, &keys, 1).unwrap().key, "three");
        assert!(chapter_at(&chapters, &keys, 2).is_none());
    }
}
