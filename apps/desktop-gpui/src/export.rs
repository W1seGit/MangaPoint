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

#[derive(Default)]
pub struct Plan {
    items: Vec<Item>,
    active: usize,
    pub adding: bool,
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
    chapter: usize,
    page: usize,
}
pub struct Batch {
    pub books: Vec<Book>,
    pub device: device_profiles::DeviceProfile,
    pub grouping: Grouping,
    pub original: Option<pipeline::OriginalFormat>,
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
        self.plan.adding = false;
    }
    pub fn open_plan(&mut self) {
        let active = self.plan.items.get(self.plan.active).map(|i| i.id.clone());
        self.plan
            .items
            .retain(|i| self.db.find(&i.id).is_some_and(|b| !b.chapters.is_empty()));
        self.plan.active = self
            .plan
            .items
            .iter()
            .position(|i| Some(&i.id) == active.as_ref())
            .unwrap_or(0);
        if self.plan.items.is_empty()
            && !self.book.is_empty()
            && self
                .db
                .find(&self.book)
                .is_some_and(|b| !b.chapters.is_empty())
        {
            self.add_series(self.book.clone());
        } else {
            self.activate_series(self.plan.active)
        }
    }
    pub fn export_only(&mut self, id: String) {
        self.plan.items.clear();
        self.book = id;
        self.go(Export)
    }
    pub fn add_series(&mut self, id: String) {
        self.plan.adding = false;
        if let Some(index) = self.plan.items.iter().position(|i| i.id == id) {
            self.park_export();
            self.activate_series(index);
            return;
        }
        let Some(book) = self.db.find(&id) else {
            return;
        };
        if book.chapters.is_empty() {
            return;
        }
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
        let chapter = book
            .chapters
            .iter()
            .position(|c| keys.contains(&c.key))
            .unwrap_or(0);
        self.plan.items.push(Item {
            id,
            keys,
            enabled: true,
            chapter,
            page: 0,
        });
        if self.plan.items.len() == 1 {
            self.activate_series(0)
        }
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
            self.reset_preview();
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
            self.reset_preview();
        }
    }
    pub fn export_batch(&mut self, cx: &App) -> Option<Batch> {
        if self.busy {
            return None;
        }
        self.park_export();
        let grouping = match self.plan.grouping {
            0 => Grouping::Single,
            1 => Grouping::PerChapter,
            _ => match self.every_n.read(cx).value().trim().parse::<usize>() {
                Ok(n) if n > 0 => Grouping::EveryN(n),
                _ => {
                    self.status = "Enter the number of chapters per file, at least 1.".into();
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
            self.status = "Choose chapters to export".into();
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
        let mut panel = col().gap(px(4.)).p_2();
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
            let toggle = button_base(cx, "include-series", false, move |s, cx| {
                cx.stop_propagation();
                if let Some(item) = s.plan.items.get_mut(i) {
                    item.enabled ^= true
                } else {
                    s.plan.sample_off ^= true
                }
            })
            .debug_selector(move || format!("include-series-{i}"))
            .px_0()
            .size(px(16.))
            .rounded_sm()
            .border_1()
            .border_color(rgb(INK))
            .bg(rgb(DARK))
            .when(enabled, |e| e.bg(rgb(INK)).child(icon("check", DARK, 13.)));
            panel = panel.child(
                row()
                    .id(("plan-item", i))
                    .debug_selector(move || format!("plan-item-{i}"))
                    .cursor_pointer()
                    .gap_2()
                    .p_2()
                    .rounded_lg()
                    .when(active, |el| el.bg(rgb(THIRD)))
                    .hover(|el| el.bg(rgb(SUB)))
                    .child(toggle)
                    .child(
                        (if book.is_sample() {
                            illustrations::placeholder()
                        } else {
                            illustrations::cover(
                                service::files(&service::paths(), &self.settings)
                                    .cover_path(&book.id),
                            )
                        })
                        .w(px(34.))
                        .h(px(50.))
                        .rounded(px(5.))
                        .object_fit(ObjectFit::Cover),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(LIGHT))
                                    .child(book.title.clone()),
                            )
                            .child(div().text_xs().child(format!(
                                "{selected} of {}",
                                quantity(book.chapters.len(), "chapter")
                            ))),
                    )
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
                        .px_0()
                        .size(px(24.))
                        .child(icon("x", INK, 14.)),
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
    pub fn export_footer(&self, cx: &Context<Self>) -> Div {
        let device = self.settings.device_profile();
        let (mut count, mut chapters, mut pages, mut bytes) = (0usize, 0usize, 0usize, 0u64);
        for (i, item) in self.plan.items.iter().enumerate() {
            if !item.enabled {
                continue;
            }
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
            count += 1;
            chapters += keys.len();
            let n = b
                .chapters
                .iter()
                .filter(|c| keys.contains(&c.key))
                .map(|c| c.pages)
                .sum::<usize>();
            pages += n;
            bytes += if device_profiles::is_original(&device.id) {
                b.chapters
                    .iter()
                    .filter(|c| keys.contains(&c.key))
                    .map(|c| c.bytes)
                    .sum()
            } else {
                logic::estimate_series_bytes(n, &b.settings, &device)
            };
        }
        let mut summary = col().gap_1().p_3().border_t_1().border_color(rgb(SUB));
        for (label, value) in [
            ("Series", count.to_string()),
            ("Chapters", chapters.to_string()),
            ("Pages", pages.to_string()),
            ("Size, about", wording::human_bytes(bytes)),
        ] {
            summary = summary.child(
                row()
                    .justify_between()
                    .text_xs()
                    .child(label)
                    .child(div().text_color(rgb(LIGHT)).child(value)),
            )
        }
        let disabled = chapters == 0 || self.busy;
        summary.child(
            button(
                cx,
                if chapters == 0 {
                    "Nothing to export yet".into()
                } else {
                    format!("Export {count} series")
                },
                true,
                move |s, cx| {
                    if !disabled {
                        if s.ui.destination == Some(library::ExportMethod::WiFi) {
                            s.send_wifi(cx)
                        } else {
                            s.file_dialog(true, true, cx)
                        }
                    }
                },
            )
            .mt_2()
            .when(disabled, |e| e.opacity(0.5).cursor_default()),
        )
    }
}
