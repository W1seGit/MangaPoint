//! Export works in source-page coordinates. Preview rendering runs outside the
//! catalog worker so dragging a crop never queues stale work behind a download.
use super::*;
use scene::*;
#[path = "conversion.rs"]
mod conversion;
#[path = "editor.rs"]
mod editor;

#[derive(Default)]
pub(super) struct Ui {
    pub page: usize,
    editor: editor::Editor,
    controls: conversion::Controls,
    pub chapter: usize,
    pub exported: std::collections::HashSet<String>,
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
impl Ui {
    pub fn new() -> Self {
        Self {
            compare: true,
            ..Default::default()
        }
    }
}
// Keep the editor's page geometry and the panel layout in agreement.
fn panels(w: f32) -> (f32, f32, f32) {
    if w < 1080. {
        (w, w, w)
    } else if w <= 1500. {
        (290., w - 640., 350.)
    } else {
        (340., w - 740., 400.)
    }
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
fn bar(s: &Point, i: usize, cx: &Context<Point>) -> Div {
    let (title, asset) = [
        ("Presets", "layers"),
        ("Edit", "sliders-horizontal"),
        ("Series", "book-open"),
        ("Chapters", "list-checks"),
        ("Send to", "file-down"),
    ][i];
    let closed = s.plan.folded[i];
    row()
        .bg(rgb(THIRD))
        .gap_0()
        .h(px(40.))
        .w_full()
        .flex_none()
        .pr_2()
        .child(
            row()
                .id(("panel", i))
                .debug_selector(move || format!("panel-{i}"))
                .px_3()
                .h_full()
                .flex_1()
                .gap_2()
                .cursor_pointer()
                .child(illustrations::icon(
                    if closed {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    },
                    INK,
                    14.,
                ))
                .child(illustrations::icon(asset, INK, 16.))
                .child(
                    div()
                        .font_family(PIXEL)
                        .text_size(px(14.))
                        .text_color(rgb(LIGHT))
                        .child(title.to_uppercase()),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.plan.folded[i] ^= true;
                    cx.notify()
                })),
        )
        .when(i == 3, |el| {
            el.child(div().text_xs().child(format!(
                "{} of {}",
                s.export_keys.len(),
                s.export_book().map_or(0, |b| b.chapters.len())
            )))
        })
        .when(i == 2, |el| {
            el.child(
                button_base(cx, "add-series", false, |s, _| s.plan.adding = true)
                    .debug_selector(|| "add-series".into())
                    .gap_1()
                    .h(px(26.))
                    .px_2()
                    .child(illustrations::icon("plus", INK, 14.))
                    .child("Add"),
            )
        })
}
fn export_range(
    input: &str,
    chapters: &[library::DownloadedChapter],
) -> Result<BTreeSet<String>, String> {
    let numbers: Vec<_> = chapters.iter().map(|c| c.number).collect();
    let found = chapter_rules::select_by_text(input, &numbers)?;
    if found.is_empty() {
        return Err("No chapter of this series has a number in that range".into());
    }
    Ok(found.into_iter().map(|i| chapters[i].key.clone()).collect())
}
fn image_from_preview(image: pipeline::PreviewImage) -> Arc<Image> {
    let format = ImageFormat::from_mime_type(image.mime).unwrap_or(ImageFormat::Png);
    Arc::new(Image::from_bytes(format, image.bytes))
}
impl Point {
    pub fn apply_export_range(&mut self, cx: &App) {
        let Some(book) = self.export_book() else {
            return;
        };
        match export_range(&self.export_range.read(cx).value(), &book.chapters) {
            Ok(keys) => {
                self.export_keys = keys;
                self.status.clear();
            }
            Err(msg) => self.status = msg,
        }
    }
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
        self.ui.editor.clear();
        self.source = None;
        self.ui.count = 0;
        self.ui.crop_key = None;
        self.ui.dimensions = None;
        self.crop = Default::default();
        self.refresh_crop();
    }
    pub fn refresh_crop(&mut self) {
        self.ui.editor.remove_page(self.ui.page);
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
                self.jump_preview(self.ui.page + 1);
                return;
            } else if self
                .export_book()
                .is_some_and(|b| self.ui.chapter + 1 < b.chapters.len())
            {
                self.ui.chapter += 1;
                self.ui.page = 0
            } else {
                return;
            }
        } else if self.ui.page > 0 {
            self.jump_preview(self.ui.page - 1);
            return;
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
        if self.ui.editor.ready()
            || self.ui.preview_job.is_some()
            || self.preview.is_some()
            || self.drag.is_some()
            || self.ui.preview_error.is_some()
        {
            return;
        }
        let Some(book) = self.export_book() else {
            return;
        };
        let Some(chapter) = book.chapters.get(self.ui.chapter) else {
            return;
        };
        let (id, key) = (book.id.clone(), chapter.key.clone());
        let files = service::files(&service::paths(), &self.settings);
        let generation = self.ui.generation;
        let request = preview::Request {
            generation,
            sample: self.book.is_empty(),
            original: device_profiles::is_original(&self.settings.device),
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
        let delay = if self.ui.crop_key.is_some() { 35 } else { 0 };
        self.ui.preview_job = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let paths = if request.sample {
                        vec![]
                    } else {
                        files.page_files(&id, &request.chapter)
                    };
                    cache.render(&paths, request)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.ui.generation != generation || s.page != Export {
                    return;
                }
                match result {
                    Ok(frame) if frame.sheet.is_some() => {
                        s.ui.count = frame.count;
                        s.ui.page = frame.index;
                        s.ui.dimensions = Some((frame.output.width, frame.output.height));
                        s.start_editor(frame, key);
                    }
                    Ok(frame) => {
                        s.ui.count = frame.count;
                        s.ui.page = frame.index;
                        s.crop = frame.crop;
                        if !frame.key.is_empty() && s.ui.crop_key.is_none() {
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
        if self.book.is_empty() {
            self.update_sample();
            self.reset_preview();
            return;
        }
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
            Command::SaveSeries(vec![(self.book.clone(), self.edits.clone())]),
            CancelFlag::new(),
        ));
        self.reset_preview();
    }
    pub fn fit_reader_output(&mut self) {
        if self.page != Export
            || self.book.is_empty()
            || device_profiles::is_original(&self.settings.device)
        {
            return;
        }
        let available = self.reader_outputs();
        if let Some(&first) = available.first() {
            self.edit_outputs(|conversion| {
                if !available.contains(&conversion.output()) {
                    conversion.set_output(first)
                }
            });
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
    fn preset_panel(&self, cx: &Context<Self>) -> Div {
        let mut list = col().gap_1().p_2();
        let last = self
            .exports
            .records
            .iter()
            .rev()
            .find(|r| r.series_id == self.book)
            .and_then(|r| r.settings.clone());
        if let Some(settings) = last {
            list = list.child(
                button(cx, "Last export", false, move |s, _| {
                    s.edits.conversion = settings.clone();
                    s.edits.preset = None;
                    s.save_edits();
                    s.fit_reader_output();
                })
                .justify_start()
                .rounded_lg(),
            );
        }
        for entry in self.presets.all() {
            let p = entry.preset;
            let active = self.edits.preset.as_ref() == Some(&p.id);
            list = list.child(
                button_base(cx, p.id.clone(), false, move |s, _| {
                    s.edits.preset = Some(p.id.clone());
                    let format = s.edits.conversion.output();
                    s.edits.conversion = p.settings.clone();
                    s.edits.conversion.set_output(format);
                    s.save_edits()
                })
                .justify_start()
                .rounded_lg()
                .border_1()
                .border_color(rgb(if active { INK } else { THIRD }))
                .px_3()
                .bg(rgb(if active { SUB } else { DARK }))
                .child(div().truncate().child(p.name))
                .when(!p.description.is_empty(), |e| {
                    e.tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(p.description.clone()).build(w, cx)
                    })
                }),
            );
        }
        list.child(
            row()
                .gap_1()
                .mt_1()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(Input::new(&self.preset_name)),
                )
                .child(
                    button(cx, "Save preset", false, |s, cx| {
                        s.send(
                            Command::SavePreset(
                                s.preset_name.read(cx).value().to_string(),
                                s.edits.conversion.clone(),
                            ),
                            "Saving…",
                        )
                    })
                    .px_2(),
                ),
        )
    }
    fn output_format(&self, cx: &Context<Self>) -> Div {
        let mut formats = wrap();
        for fmt in self.reader_outputs() {
            formats = formats.child(
                button(
                    cx,
                    fmt.label(),
                    self.edits.conversion.output() == fmt,
                    move |s, _| s.edit_outputs(|conversion| conversion.set_output(fmt)),
                )
                .px_2()
                .h(px(28.))
                .debug_selector(move || fmt.label().into()),
            );
        }
        let conversion = &self.edits.conversion;
        col().gap_2().child(formats).when(
            conversion.offers_color(&self.settings.device_profile()),
            |el| {
                el.child(button(
                    cx,
                    "Black and white",
                    conversion.black_and_white,
                    |s, _| {
                        let gray = !s.edits.conversion.black_and_white;
                        s.edit_outputs(|conversion| conversion.black_and_white = gray)
                    },
                ))
            },
        )
    }
    fn manual_crop(&self, cx: &Context<Self>) -> Div {
        let mut options = col().gap_2();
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
        let Some(book) = self.export_book() else {
            return col();
        };
        let total: usize = book
            .chapters
            .iter()
            .filter(|c| self.export_keys.contains(&c.key))
            .map(|c| c.pages)
            .sum();
        let narrow = w < 1080.;
        let (left, middle, right) = panels(w);
        let original = device_profiles::is_original(&self.settings.device);
        let available = middle - 48.;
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
                                .debug_selector(move || format!("tab-{i}"))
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
                    .w(px(left))
                    .when(original, |el|{
                        el.child(col().p_4().flex_1().child(section("Original quality"))
                        .child("Pages are kept as downloaded, in color, without resizing or e-ink conversion."))
                    })
                    .when(!original, |el|{el.child(bar(self, 0, cx))
                    .when(!self.plan.folded[0], |el| {
                        el.child(
                            div()
                                .id("presets")
                                .max_h(px(h * 0.25))
                                .overflow_y_scroll()
                                .child(self.preset_panel(cx)),
                        )
                    })
                    .child(bar(self, 1, cx))
                    .when(!self.plan.folded[1], |el| {
                        el.child(
                            div()
                                .id("edit-panel")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(self.options(cx)),
                        )
                    })
                    })
                    .child(bar(self, 2, cx))
                    .when(!self.plan.folded[2], |el| {
                        el.child(
                            div()
                                .id("series-list")
                                .h(px((h*0.16).clamp(84.,140.)))
                                .overflow_y_scroll()
                                .child(self.series_panel(cx)),
                        )
                    }),
            );
        }
        if (!narrow || self.ui.tab == 0) && !original {
            panes = panes.child(self.editor_pane(middle, narrow, cx));
        } else if !narrow || self.ui.tab == 0 {
            let title = book
                .chapters
                .get(self.ui.chapter)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            let tools = wrap()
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
                );
            let images = col().items_center().w_full();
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
                    let Some(b) = s.export_book() else {
                        return vec![];
                    };
                    range
                        .filter_map(|i| {
                            let c = b.chapters.get(i)?;
                            let key = c.key.clone();
                            let selected = s.export_keys.contains(&key);
                            let shown = s.ui.chapter == i;
                            let already = s.ui.exported.contains(&key);
                            let check = button_base(cx, "include", selected, move |s, cx| {
                                cx.stop_propagation();
                                if !s.export_keys.remove(&key) {
                                    s.export_keys.insert(key.clone());
                                }
                            })
                            .debug_selector(move || format!("include-chapter-{i}"))
                            .size(px(16.))
                            .px_0()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(INK))
                            .when(selected, |el| {
                                el.child(illustrations::icon("check", DARK, 13.))
                            });
                            Some(
                                row()
                                    .id(("export-ch", i))
                                    .debug_selector(move || format!("show-chapter-{i}"))
                                    .w_full()
                                    .gap_2()
                                    .px_2()
                                    .h(px(36.))
                                    .cursor_pointer()
                                    .text_size(px(13.))
                                    .when(shown, |el| {
                                        el.bg(rgb(SUB)).border_l_2().border_color(rgb(INK))
                                    })
                                    .when(!selected, |el| el.opacity(0.65))
                                    .hover(|el| el.bg(rgb(THIRD)))
                                    .child(check)
                                    .child(
                                        div().w(px(36.)).truncate().child(
                                            c.number
                                                .map(wording::format_number)
                                                .unwrap_or_else(|| "–".into()),
                                        ),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(c.name.clone()),
                                    )
                                    .when(already, |el| {
                                        el.child(
                                            div()
                                                .rounded_full()
                                                .px_1()
                                                .bg(rgb(THIRD))
                                                .text_xs()
                                                .child("exported"),
                                        )
                                    })
                                    .child(div().text_xs().child(wording::human_bytes(
                                        if b.is_sample() {
                                            preview::sample_bytes().unwrap_or(0)
                                        } else {
                                            c.bytes
                                        },
                                    )))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if s.ui.chapter != i {
                                            s.ui.chapter = i;
                                            s.ui.page = 0;
                                            s.reset_preview();
                                        }
                                        s.ui.tab = 0;
                                        cx.notify();
                                    })),
                            )
                        })
                        .collect()
                }),
            )
            .flex_1();
            use library::ExportMethod::{Usb, WiFi};
            let setup = self.settings.reader_setup();
            let mut readers = col().gap_1().child(
                button_base(cx, "original-quality", original, |s, _| {
                    s.settings.device = device_profiles::PHONE_ORIGINAL_ID.into();
                    s.reader_changed();
                })
                .debug_selector(|| "original-quality".into())
                .justify_start()
                .px_3()
                .rounded_lg()
                .h(px(70.))
                .bg(rgb(if original { SUB } else { DARK }))
                .border_1()
                .border_color(rgb(if original { INK } else { THIRD }))
                .text_color(rgb(LIGHT))
                .child(
                    col()
                        .gap_0()
                        .flex_1()
                        .min_w_0()
                        .child("Phone or tablet · original quality")
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(INK))
                                .child("Color pages exactly as downloaded, as a CBZ or PDF."),
                        ),
                ),
            );
            for device in self.settings.devices() {
                let inches = device.inches_label();
                let id = device.id.clone();
                readers = readers.child(
                    button_base(cx, id.clone(), self.settings.device == id, move |s, _| {
                        s.settings.device = id.clone();
                        s.reader_changed();
                    })
                    .rounded_lg()
                    .px_3()
                    .justify_between()
                    .bg(rgb(if device.id == self.settings.device {
                        SUB
                    } else {
                        DARK
                    }))
                    .border_1()
                    .border_color(rgb(if device.id == self.settings.device {
                        INK
                    } else {
                        THIRD
                    }))
                    .text_color(rgb(LIGHT))
                    .child(div().min_w_0().truncate().child(device.name))
                    .child(div().text_xs().child(inches)),
                );
            }
            let destination = col()
                .p_3()
                .child(readers.child(button(cx, "+  New device", false, |s, _| {
                    s.ui.section = 0;
                    s.ui.add_device = true;
                    s.go(Settings);
                })))
                .when(original, |el| {
                    el.child(section("File format")).child(
                        wrap()
                            .child(button(cx, "CBZ", !self.plan.as_pdf, |s, _| {
                                s.plan.as_pdf = false
                            }))
                            .child(
                                button(cx, "PDF", self.plan.as_pdf, |s, _| s.plan.as_pdf = true)
                                    .debug_selector(|| "original-pdf".into()),
                            ),
                    )
                })
                .when(!original, |el| el.child(self.output_format(cx)))
                .child(section("Destination"))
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
                .child(section("Files"))
                .child(
                    wrap().children(
                        ["One per series", "One per chapter", "Every N chapters"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, name)| {
                                button(cx, name, self.plan.grouping == i, move |s, _| {
                                    s.plan.grouping = i
                                })
                                .px_3()
                            }),
                    ),
                )
                .when(self.plan.grouping == 2, |el| {
                    el.child(
                        row()
                            .child("Chapters per file")
                            .child(div().w(px(84.)).child(Input::new(&self.every_n))),
                    )
                });
            panes = panes.child(
                col()
                    .bg(rgb(DARK))
                    .gap_0()
                    .w(px(right))
                    .child(bar(self, 3, cx))
                    .when(!self.plan.folded[3], |el| {
                        el.child(
                            row()
                                .p_2()
                                .gap_1()
                                .child(
                                    button_base(cx, "every-chapter", false, move |s, _| {
                                        s.export_keys = if all {
                                            BTreeSet::new()
                                        } else {
                                            s.export_book()
                                                .into_iter()
                                                .flat_map(|b| {
                                                    b.chapters.iter().map(|c| c.key.clone())
                                                })
                                                .collect()
                                        };
                                        s.status.clear();
                                    })
                                    .debug_selector(|| "select-all-chapters".into())
                                    .bg(rgb(DARK))
                                    .gap_1()
                                    .px_1()
                                    .text_size(px(13.))
                                    .child(
                                        div()
                                            .size(px(16.))
                                            .border_1()
                                            .border_color(rgb(INK))
                                            .rounded_sm()
                                            .when(all, |el| {
                                                el.bg(rgb(INK))
                                                    .child(illustrations::icon("check", DARK, 13.))
                                            }),
                                    )
                                    .child("Every chapter"),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "export-range".into())
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&self.export_range)),
                                )
                                .child(
                                    button(cx, "Select", false, |s, cx| s.apply_export_range(cx))
                                        .text_size(px(12.))
                                        .px_2(),
                                ),
                        )
                        .child(chapters)
                    })
                    .child(bar(self, 4, cx))
                    .when(!self.plan.folded[4], |el| {
                        el.child(
                            div()
                                .id("destination")
                                .min_h_0()
                                .when(!self.plan.folded[3], |v| v.max_h(px((h * 0.425).max(155.))))
                                .overflow_y_scroll()
                                .child(destination),
                        )
                    })
                    .child(self.export_footer(cx)),
            );
        }
        frame.child(panes)
    }
}
#[cfg(test)]
mod tests {
    use super::export_range;
    #[test]
    fn chapter_ranges_do_not_silently_empty_a_batch() {
        let chapters =
            [("one", 1.), ("two", 1.5), ("three", 3.)].map(|(key, n)| library::DownloadedChapter {
                key: key.into(),
                number: Some(n),
                ..Default::default()
            });
        let keys = export_range("1, 3-", &chapters).unwrap();
        assert!(keys.contains("one") && keys.contains("three") && !keys.contains("two"));
        assert!(export_range("9-", &chapters).is_err());
        assert!(export_range("4-1", &chapters).is_err());
    }
}
