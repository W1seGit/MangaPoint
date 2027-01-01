//! Export works in source-page coordinates. Preview rendering runs outside the
//! catalog worker so dragging a crop never queues stale work behind a download.
use super::*;
use scene::*;
#[path = "export_card.rs"]
mod card;
#[path = "conversion.rs"]
mod conversion;
#[path = "destination.rs"]
mod destination;
#[path = "diagrams.rs"]
mod diagrams;
#[path = "editor.rs"]
mod editor;
#[path = "crop_inspector.rs"]
mod inspector;
#[path = "presets.rs"]
mod presets;
#[path = "split.rs"]
mod split;
#[path = "zoom.rs"]
mod zoom;
pub use split::{DOCK, Layout};

#[derive(Default)]
pub(super) struct Ui {
    pub page: usize,
    editor: editor::Editor,
    split: split::Split,
    target: destination::Destination,
    controls: conversion::Controls,
    zoom: zoom::Fields,
    preset_prompt: Option<presets::Prompt>,
    renaming: Option<presets::NameEdit>,
    pub chapter: usize,
    pub outputs_dirty: bool,
    range_error: Option<String>,
    chapters_scroll: UniformListScrollHandle,
    panel_scroll: [ScrollHandle; 5],
    pub exported: std::collections::HashSet<String>,
    cache: preview::Cache,
    count: usize,
    crop_key: Option<(String, String)>,
    crop_scope: library::CropScope,
    inspector: inspector::Inputs,
    dimensions: Option<(u32, u32)>,
    pub section: usize,
    pub add_device: bool,
    pub reader_options: bool,
    pub reader_chapters: bool,
    pub hidden: bool,
    preview_job: Option<Task<()>>,
    preview_delay: std::time::Duration,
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
#[path = "export_panels.rs"]
mod panels;
#[path = "send_panel.rs"]
mod send_panel;
pub(crate) use inspector::stepper;
use panels::bar;
pub(crate) use send_panel::{segment, segments};
fn export_range(
    input: &str,
    chapters: &[library::DownloadedChapter],
) -> Result<BTreeSet<String>, String> {
    let numbers: Vec<_> = chapters.iter().map(|c| c.number).collect();
    let found = chapter_rules::select_by_text(input, &numbers)?;
    if found.is_empty() {
        return Err("no chapter of this series has a number in that range".into());
    }
    Ok(found.into_iter().map(|i| chapters[i].key.clone()).collect())
}
impl Point {
    pub fn apply_export_range(&mut self, cx: &App) {
        let Some(book) = self.export_book() else {
            return;
        };
        match export_range(&self.export_range.read(cx).value(), &book.chapters) {
            Ok(keys) => {
                self.set_export_keys(keys);
                self.ui.range_error = None;
            }
            Err(msg) => {
                self.ui.range_error = Some(msg);
                // If the list was at its end, keep its last row visible as
                // the sticky toolbar grows to fit the validation message.
                let scroll = &self.ui.chapters_scroll;
                let handle = scroll.0.borrow().base_handle.clone();
                let max = handle.max_offset().y;
                if max > px(0.) && handle.offset().y <= -max {
                    scroll.scroll_to_bottom();
                }
            }
        }
    }
    pub fn first_preview(&mut self) {
        self.ui.controls.manual = false;
        self.ui.range_error = None;
        self.ui.chapters_scroll = UniformListScrollHandle::new();
        self.ui.page = 0;
        self.ui.chapter = 0;
        self.ui.wifi_for = None;
        self.reset_preview();
    }
    pub fn release_preview(&mut self) {
        self.clear_samples();
        self.reset_preview();
        self.ui.cache = Default::default();
        self.ui.generation = 0;
    }
    pub fn reset_preview(&mut self) {
        self.ui.preview_delay = std::time::Duration::ZERO;
        self.ui.inspector.pending = None;
        if std::mem::take(&mut self.ui.inspector.margins_dirty) {
            self.persist_edits();
        }
        self.ui.editor.clear();
        self.ui.count = 0;
        self.ui.crop_key = None;
        self.ui.dimensions = None;
        self.crop = Default::default();
        self.refresh_crop();
    }
    /// A conversion edit is still the same chapter. Release the worker's
    /// prepared pictures but keep the bounded set of visible drawings.
    pub fn replan_preview(&mut self) {
        self.ui.preview_delay = std::time::Duration::ZERO;
        if !self.ui.editor.replan() {
            self.reset_preview();
            return;
        }
        self.ui.generation = self.ui.cache.invalidate();
        self.ui.preview_job = None;
        self.ui.preview_error = None;
    }
    pub fn refresh_crop(&mut self) {
        // During a crop keep the current result on screen until the new
        // pixels arrive. The source and the chapter plan are unchanged.
        if self.ui.editor.ready() && self.ui.crop_key.is_some() {
            self.ui.editor.request_crop(self.ui.page);
            self.ui.preview_error = None;
            return;
        }
        self.ui.generation = self.ui.cache.invalidate();
        self.ui.preview_job = None;
        self.ui.preview_error = None;
        self.preview = None;
    }
    fn apply_crop(&mut self, crop: Option<library::CropRect>) {
        let Some((chapter, key)) = &self.ui.crop_key else {
            return;
        };
        self.edits.crops.set(self.ui.crop_scope, chapter, key, crop);
        self.crop = self.edits.crops.effective(chapter, key).unwrap_or_default();
        self.save_edits();
    }
    pub fn ensure_preview(&mut self, cx: &Context<Self>) {
        if (self.ui.editor.ready() && !self.ui.editor.replanning())
            || self.ui.preview_job.is_some()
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
        enum First {
            Converted(Arc<preview::Sheet>),
            Original(preview::Originals),
        }
        let sample = self.book.is_empty();
        let request =
            (!device_profiles::is_original(&self.settings.device)).then(|| preview::Request {
                generation,
                sample,
                opts: pipeline::process_options_for(
                    &self.settings.device_profile(),
                    &self.edits.conversion,
                ),
                chapter: key.clone(),
                crops: self.edits.crops.clone(),
            });
        let chapter = key.clone();
        let cache = self.ui.cache.clone();
        let delay = std::mem::take(&mut self.ui.preview_delay);
        self.ui.preview_job = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    let paths = if sample {
                        vec![]
                    } else {
                        files.page_files(&id, &chapter)
                    };
                    match request {
                        Some(request) => cache.prepare(&paths, request).map(First::Converted),
                        None => cache
                            .originals(paths, sample, generation)
                            .map(First::Original),
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.ui.generation != generation || s.page != Export {
                    return;
                }
                s.ui.preview_job = None;
                match result {
                    Ok(First::Converted(sheet)) => s.start_editor(sheet, key),
                    Ok(First::Original(listing)) => s.start_originals(listing),
                    Err(error) => {
                        s.reset_preview();
                        s.ui.preview_error = Some(error.to_string());
                    }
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
                formats.is_empty() || formats.iter().any(|f| f.eq_ignore_ascii_case(fmt.label()))
            })
            .collect()
    }
    /// The conversion controls can emit a burst of changes. Match
    /// their 180 ms quiet period without delaying a page or a crop.
    pub fn save_conversion(&mut self) {
        self.save_edits();
        self.ui.preview_delay = std::time::Duration::from_millis(180);
    }
    fn save_edits(&mut self) {
        self.ui.inspector.pending = None;
        self.ui.inspector.margins_dirty = false;
        self.persist_edits();
        self.replan_preview();
    }
    fn persist_edits(&mut self) {
        if self.book.is_empty() {
            self.update_sample();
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
        self.fit_transfer_method();
        self.sync_drives(cx);
        if self.ui.wifi_for.as_ref() != Some(&self.settings.device) {
            let setup = self.settings.reader_setup();
            if self.ui.target.folder.is_none() {
                let field = cx.new(|cx| InputState::new(window, cx));
                for input in [&field, &self.wifi] {
                    cx.subscribe(input, |s, _, e: &InputEvent, cx| {
                        if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                            && s.page == Export
                        {
                            s.save_reader_target(cx);
                            cx.notify();
                        } else if matches!(e, InputEvent::Change) && s.page == Export {
                            cx.notify();
                        }
                    })
                    .detach();
                }
                self.ui.target.folder = Some(field);
            }
            if let Some(field) = &self.ui.target.folder {
                field.update(cx, |f, cx| f.set_value(setup.folder, window, cx));
            }
            self.wifi.update(cx, |field, cx| {
                field.set_value(setup.wifi_url.unwrap_or_default(), window, cx)
            });
            self.ui.wifi_for = Some(self.settings.device.clone());
            self.ui.outputs_dirty = true;
        }
        if std::mem::take(&mut self.ui.outputs_dirty) {
            self.fit_reader_output();
        }
    }
    pub fn export_view(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let Some(book) = self.export_book() else {
            return col();
        };
        let narrow = w < 1080.;
        let (left, middle, right) = self.ui.split.layout.widths(w);
        let heights = self.ui.split.heights;
        let original = device_profiles::is_original(&self.settings.device);
        let mut frame = col().relative().gap_0().size_full().text_size(px(14.5));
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
                    .flex_none()
                    .border_r_1()
                    .border_color(rgb(THIRD))
                    .when(!original, |el| {
                        el.child(bar(self, 0, cx))
                            .when(heights[0] > 0., |el| {
                                el.child(self.panel_body(0, self.preset_panel(cx), cx))
                            })
                            .child(bar(self, 1, cx))
                            .when(heights[1] > 0., |el| {
                                el.child(self.panel_body(1, self.options(cx), cx))
                            })
                    })
                    .child(bar(self, 2, cx))
                    .when(heights[2] > 0., |el| {
                        el.child(self.panel_body(2, self.series_panel(cx), cx))
                    }),
            );
        }
        if !narrow || self.ui.tab == 0 {
            panes = panes.child(self.editor_pane(middle, narrow, cx));
        }
        if !narrow || self.ui.tab == 2 {
            let destination = self.send_panel(right, original, cx);
            panes = panes.child(
                col()
                    .bg(rgb(DARK))
                    .gap_0()
                    .w(px(right))
                    .flex_none()
                    .border_l_1()
                    .border_color(rgb(THIRD))
                    .child(bar(self, 3, cx))
                    .when(heights[3] > 0., |el| {
                        el.child(self.chapters_panel(book.chapters.len(), right - 1., cx))
                    })
                    // The one-pixel resize divider overlaps the preceding panel.
                    .child(
                        bar(self, 4, cx)
                            .when(heights[3] > 0. && heights[4] > 0., |b| b.mt(px(-1.))),
                    )
                    .when(heights[4] > 0., |el| {
                        el.child(self.panel_body(4, destination, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(split::FOOTER))
                            .flex()
                            .flex_col()
                            .justify_end()
                            .child(self.export_footer(cx)),
                    ),
            );
        }
        frame
            .child(panes)
            .children(self.dividers(w, h, cx))
            .children(self.scrub_overlay(cx))
            .children(self.crop_drag_overlay(cx))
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
