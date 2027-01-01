//! The export selection is separate from the book open for reading. A plan
//! retains each series' chapter selection as the user moves between panels.
use super::*;
use illustrations::icon;
use pipeline::Grouping;
use scene::*;
use service::Book;

#[rustfmt::skip]
#[allow(dead_code)]
#[path="../../desktop/src/logic/export.rs"]
mod logic;

mod picker;

#[derive(Default)]
pub struct Plan {
    items: Vec<Item>,
    active: usize,
    picker: Option<picker::Picker>,
    pub folded: [bool; 5],
    pub grouping: usize,
    pub as_pdf: bool,
    sample: Book,
    sample_off: bool,
}
struct Item {
    id: String,
    enabled: bool,
    keys: BTreeSet<String>,
    totals: std::cell::OnceCell<(usize, u64)>,
    chapter: usize,
    page: usize,
}
pub struct Batch {
    pub books: Vec<Book>,
    pub device: device_profiles::DeviceProfile,
    pub grouping: Grouping,
    pub original: Option<pipeline::OriginalFormat>,
}
fn series_cover(book: &Book, settings: &library::Settings) -> Img {
    (if book.info.as_ref().is_some_and(|i| i.has_cover) {
        illustrations::cover(service::files(&service::paths(), settings).cover_path(&book.id))
    } else {
        illustrations::placeholder()
    })
    .flex_none()
    .w(px(34.))
    .h(px(51.))
    .rounded(px(4.))
    .object_fit(ObjectFit::Cover)
}
fn series_text(title: &str, detail: String) -> Div {
    col()
        .min_w_0()
        .flex_1()
        .gap_0()
        .child(
            div()
                .truncate()
                .text_size(px(14.5))
                .line_height(px(18.))
                .font_weight(FontWeight::BOLD)
                .child(title.to_owned()),
        )
        .child(
            div()
                .truncate()
                .text_color(rgb(0x817f7f))
                .text_size(px(12.47))
                .line_height(px(15.))
                .child(detail),
        )
}

impl Point {
    pub fn export_book(&self) -> Option<&Book> {
        if self.book.is_empty() {
            Some(&self.plan.sample)
        } else {
            self.db.find(&self.book)
        }
    }
    pub fn park_export(&mut self) {
        if let Some(item) = self.plan.items.get_mut(self.plan.active)
            && item.id == self.book
        {
            item.keys.clone_from(&self.export_keys);
            item.page = self.ui.page;
            item.chapter = self.ui.chapter;
        }
        self.plan.picker = None;
    }
    // Dock navigation restores a pending plan, never the last book that
    // happened to be open in the reader or library.
    pub fn open_plan(&mut self) {
        self.activate_series(self.plan.active)
    }

    pub fn reconcile_plan(&mut self, old: &LibraryDb) {
        if self.plan.items.is_empty() {
            return;
        }
        let showing = self.page == Export;
        let active = self.plan.items[self.plan.active].id.clone();
        let mut repaint = false;
        let mut current = self.plan.active;
        self.plan.items.retain_mut(|item| {
            let Some(book) = self.db.find(&item.id).filter(|b| !b.chapters.is_empty()) else {
                return false;
            };
            let Some(before) = old.find(&item.id) else {
                return true;
            };
            if before.chapters == book.chapters {
                return true;
            }
            if showing && item.id == active {
                item.keys.clone_from(&self.export_keys);
                item.chapter = self.ui.chapter;
                item.page = self.ui.page;
                repaint = true;
            }
            // Keep explicit exclusions. New downloads are included by default.
            item.totals.take();
            let old_keys = before
                .chapters
                .iter()
                .map(|c| c.key.as_str())
                .collect::<std::collections::HashSet<_>>();
            item.keys = book
                .chapters
                .iter()
                .filter(|c| !old_keys.contains(c.key.as_str()) || item.keys.contains(&c.key))
                .map(|c| c.key.clone())
                .collect();
            let selected = before.chapters.get(item.chapter);
            if let Some(i) = book
                .chapters
                .iter()
                .position(|c| selected.is_some_and(|prev| prev.key == c.key))
            {
                item.chapter = i;
            } else {
                item.chapter = 0;
                item.page = 0;
            }
            true
        });
        if let Some(index) = self.plan.items.iter().position(|i| i.id == active) {
            current = index;
        } else {
            current = current.min(self.plan.items.len().saturating_sub(1));
            repaint = true;
        }
        self.plan.active = current;
        if showing && repaint {
            self.activate_series(current)
        }
    }
    pub fn export_only(&mut self, id: String) {
        let Some(item) = self.plan_item(id) else {
            self.warn("Download some chapters first, then export them.");
            return;
        };
        self.plan.items = vec![item];
        self.plan.active = 0;
        if self.page == Export {
            self.open_plan()
        } else {
            self.go(Export)
        }
    }
    pub fn add_series(&mut self, id: String) {
        if self.plan.items.iter().any(|item| item.id == id) {
            return;
        }
        if let Some(item) = self.plan_item(id) {
            self.plan.items.push(item);
            if self.plan.items.len() == 1 {
                self.activate_series(0);
            }
            self.ui.outputs_dirty = true;
        }
    }
    fn plan_item(&self, id: String) -> Option<Item> {
        let book = self
            .db
            .find(&id)
            .filter(|b| !b.is_sample() && !b.chapters.is_empty())?;
        let past = self.exports.exported_keys(&id);
        let mut keys: BTreeSet<_> = book
            .chapters
            .iter()
            .filter(|c| !past.contains(&c.key))
            .map(|c| c.key.clone())
            .collect();
        if keys.is_empty() {
            keys.extend(book.chapters.iter().map(|c| c.key.clone()))
        }
        Some(Item {
            totals: Default::default(),
            id,
            keys,
            enabled: true,
            // The first preview is independent of the checks for chapters
            // that were already exported. Subsequent visits restore it.
            chapter: 0,
            page: 0,
        })
    }
    fn activate_series(&mut self, index: usize) {
        self.first_preview();
        self.plan.active = index;
        if let Some(item) = self.plan.items.get(index)
            && let Some(book) = self.db.find(&item.id)
        {
            self.book.clone_from(&item.id);
            self.ui.exported = self.exports.exported_keys(&self.book);
            self.export_keys = book
                .chapters
                .iter()
                .filter(|c| item.keys.contains(&c.key))
                .map(|c| c.key.clone())
                .collect();
            self.ui.chapter = item.chapter.min(book.chapters.len().saturating_sub(1));
            self.ui.page = item.page;
            self.edits = service::Edits::from(book);
        } else {
            self.book.clear();
            self.ui.exported.clear();
            self.export_keys = BTreeSet::from(["c1".into()]);
            if self.plan.sample.chapters.is_empty() {
                self.plan.sample = Book {
                    title: library::SAMPLE_TITLE.into(),
                    chapters: vec![library::DownloadedChapter {
                        key: "c1".into(),
                        name: library::SAMPLE_TITLE.into(),
                        number: Some(1.),
                        source_id: "sample".into(),
                        pages: 4,
                        ..Default::default()
                    }],
                    settings: self.settings.conversion.clone(),
                    preset_id: self.settings.default_preset_id.clone(),
                    ..Default::default()
                };
            }
            self.edits = service::Edits::from(&self.plan.sample);
        }
    }
    pub fn update_sample(&mut self) {
        self.edits.apply(&mut self.plan.sample)
    }
    fn remove_series(&mut self, index: usize) {
        self.park_export();
        self.plan.items.remove(index);
        let active = if self.plan.active > index {
            self.plan.active - 1
        } else {
            self.plan
                .active
                .min(self.plan.items.len().saturating_sub(1))
        };
        self.activate_series(active)
    }
    /// Output format and the color switch apply to the entire export selection.
    /// Each series retains its own layout, tone settings, preset and manual crops.
    pub fn edit_outputs(&mut self, change: impl Fn(&mut library::ConversionSettings)) {
        if self.page != Export {
            return;
        }
        if self.plan.items.is_empty() {
            change(&mut self.edits.conversion);
            self.update_sample();
            self.replan_preview();
            return;
        }
        let mut changes = Vec::new();
        for item in &self.plan.items {
            let Some(book) = self.db.series.iter_mut().find(|b| b.id == item.id) else {
                continue;
            };
            let mut next = book.settings.clone();
            change(&mut next);
            if next == book.settings {
                continue;
            }
            book.settings = next;
            book.overridden = book
                .preset_id
                .as_ref()
                .and_then(|id| self.presets.find(id))
                .map(|entry| entry.preset.settings.differing(&book.settings))
                .unwrap_or_default();
            let edits = service::Edits::from(&*book);
            if item.id == self.book {
                self.edits = edits.clone()
            }
            changes.push((item.id.clone(), edits));
        }
        if !changes.is_empty() {
            let _ = self
                .tx
                .try_send((Command::SaveSeries(changes), CancelFlag::new()));
            self.replan_preview();
        }
    }
    pub fn export_batch(&mut self, cx: &App) -> Option<Batch> {
        if self.delivery.active() {
            self.warn("Something is already running. Wait for it to finish, or cancel it.");
            return None;
        }
        self.fit_reader_output();
        self.park_export();
        let grouping = match self.plan.grouping {
            0 => Grouping::Single,
            1 => Grouping::PerChapter,
            _ => match self.every_n.read(cx).value().trim().parse::<usize>() {
                Ok(n) if n > 0 => Grouping::EveryN(n),
                _ => {
                    self.warn("Enter the number of chapters per file, at least 1.");
                    return None;
                }
            },
        };
        let mut books = vec![];
        for item in self.plan.items.iter().filter(|i| i.enabled) {
            let Some(mut book) = self.db.find(&item.id).cloned() else {
                continue;
            };
            book.chapters.retain(|c| item.keys.contains(&c.key));
            if book.chapters.is_empty() {
                continue;
            }
            if book.id == self.book {
                self.edits.apply(&mut book);
            }
            books.push(book);
        }
        if books.is_empty() {
            self.warn("Choose chapters to export");
            return None;
        }
        Some(Batch {
            books,
            grouping,
            original: device_profiles::is_original(&self.settings.device).then_some(
                if self.plan.as_pdf {
                    pipeline::OriginalFormat::Pdf
                } else {
                    pipeline::OriginalFormat::Cbz
                },
            ),
            device: self.settings.device_profile(),
        })
    }
    pub fn series_panel(&self, cx: &Context<Self>) -> Div {
        let mut panel = col().gap(px(6.)).px(px(14.)).pt(px(4.)).pb(px(14.));
        for i in 0..self.plan.items.len().max(1) {
            let active = self.plan.active == i;
            let (book, enabled, selected) = if let Some(item) = self.plan.items.get(i) {
                let Some(book) = self.db.find(&item.id) else {
                    continue;
                };
                (
                    book,
                    item.enabled,
                    if active {
                        self.export_keys.len()
                    } else {
                        item.keys.len()
                    },
                )
            } else {
                (
                    &self.plan.sample,
                    !self.plan.sample_off,
                    self.export_keys.len(),
                )
            };
            let toggle = div()
                .id(("include-series", i))
                .checkbox_role(format!("Include {} in the export", book.title), enabled)
                .tooltip(tip("Include this series in the export"))
                .debug_selector(move || format!("include-series-{i}"))
                .cursor_pointer()
                .mx(px(2.))
                .child(checkbox(enabled))
                .on_click(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(item) = s.plan.items.get_mut(i) {
                        item.enabled ^= true
                    } else {
                        s.plan.sample_off ^= true
                    }
                    cx.notify();
                }));
            panel = panel.child(
                row()
                    .id(("plan-item", i))
                    .button_role(format!("Edit {}", book.title))
                    .aria_selected(active)
                    .tooltip(tip(book.title.clone()))
                    .debug_selector(move || format!("plan-item-{i}"))
                    .cursor_pointer()
                    .gap(px(10.))
                    .pl(px(10.))
                    .pr(px(8.))
                    .py(px(8.))
                    .flex_none()
                    .h(px(69.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgba(0))
                    .when(active, |e| e.bg(rgb(THIRD)).border_color(rgb(0x5a4739)))
                    .when(!active, |el| el.hover(|el| el.bg(rgb(SUB))))
                    .child(toggle)
                    .child(series_cover(book, &self.settings))
                    .child(series_text(
                        &book.title,
                        format!("{selected} of {} chapters", book.chapters.len()),
                    ))
                    .child(
                        button_base(cx, "remove-series", false, move |s, cx| {
                            cx.stop_propagation();
                            if s.plan.items.is_empty() {
                                s.plan.sample_off = false;
                                s.activate_series(0)
                            } else {
                                s.remove_series(i)
                            }
                        })
                        .debug_selector(move || format!("remove-series-{i}"))
                        .aria_label(format!("Remove {} from this export", book.title))
                        .tooltip(tip("Take it out of this export"))
                        .h(px(34.))
                        .px(px(16.))
                        .bg(rgba(0))
                        .text_color(rgb(0x817f7f))
                        .child(button_icon("x", 14.)),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !active {
                            s.park_export();
                            s.activate_series(i);
                            cx.notify()
                        }
                    })),
            );
        }
        panel
    }
    pub fn set_export_keys(&mut self, keys: BTreeSet<String>) {
        self.export_keys = keys;
        self.invalidate_totals();
    }
    pub fn toggle_export_key(&mut self, key: &str) {
        if !self.export_keys.remove(key) {
            self.export_keys.insert(key.to_owned());
        }
        self.invalidate_totals();
    }
    fn invalidate_totals(&mut self) {
        if let Some(item) = self.plan.items.get_mut(self.plan.active) {
            item.totals.take();
        }
    }
    pub fn export_footer(&self, cx: &Context<Self>) -> Div {
        let device = self.settings.device_profile();
        let original = device_profiles::is_original(&device.id);
        let (mut count, mut chapters, mut pages, mut bytes) = (0usize, 0usize, 0usize, 0u64);
        for (i, item) in self
            .plan
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.enabled)
        {
            let Some(b) = self.db.find(&item.id) else {
                continue;
            };
            let keys = if i == self.plan.active {
                &self.export_keys
            } else {
                &item.keys
            };
            if keys.is_empty() {
                continue;
            }
            // Preview scroll, slider movement and progress updates can all
            // trigger fresh frames. Only selection or chapter changes
            // require another walk of the chapter list.
            let &(n, source_bytes) = item.totals.get_or_init(|| {
                b.chapters
                    .iter()
                    .filter(|c| keys.contains(&c.key))
                    .fold((0, 0), |(pages, bytes), c| {
                        (pages + c.pages, bytes + c.bytes)
                    })
            });
            count += 1;
            chapters += keys.len();
            pages += n;
            bytes += if original {
                source_bytes
            } else {
                logic::estimate_series_bytes(n, &b.settings, &device)
            };
        }
        let mut summary = col()
            .debug_selector(|| "export-footer".into())
            .gap_0()
            .flex_none()
            .p(px(14.))
            .border_t_2()
            .border_color(rgb(THIRD));
        for (label, value) in [
            ("Series", count.to_string()),
            ("Chapters", chapters.to_string()),
            ("Pages", pages.to_string()),
            ("Size, about", wording::human_bytes(bytes)),
        ] {
            summary = summary.child(
                row()
                    .h(px(25.))
                    .justify_between()
                    .text_size(px(14.5))
                    .line_height(px(17.))
                    .child(div().text_color(rgb(0x817f7f)).child(label))
                    .child(value),
            );
        }
        let exporting = self.delivery.active();
        let invalid = self.plan.grouping == 2
            && self
                .every_n
                .read(cx)
                .value()
                .trim()
                .parse::<usize>()
                .ok()
                .is_none_or(|n| n == 0);
        let disabled = chapters == 0 || invalid || self.busy || exporting;
        let label = if exporting {
            if self.delivery.running() {
                "Exporting…".to_owned()
            } else {
                "Export paused".to_owned()
            }
        } else if self.busy {
            "Something else is running…".into()
        } else if chapters == 0 {
            "Nothing to export yet".into()
        } else {
            format!("Export {count} series")
        };
        let button = button_base(cx, "export-start", true, |s, cx| s.start_export(cx))
            .px_0()
            .mt(px(10.))
            .h(px(44.))
            .justify_center()
            .gap(px(8.))
            .rounded_full()
            .bg(rgb(INK))
            .text_color(rgb(DARK))
            .text_size(px(14.5))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!exporting && !self.busy && chapters > 0, |e| {
                e.child(button_icon("file-down", 18.))
            })
            .child(label)
            .debug_selector(move || {
                if disabled {
                    "export-disabled".into()
                } else {
                    "export-start".into()
                }
            })
            .disabled_on(disabled, DARK);
        summary.child(button)
    }
}
