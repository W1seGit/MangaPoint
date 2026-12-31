//! Native preset controls. Keep edits on the UI thread and send snapshots to
//! the profile worker in the same order as the series changes that use them.
use super::*;
use library::ConversionSettings;

pub(super) enum Prompt {
    Load(Option<String>, String, ConversionSettings),
    Save(String, String),
    Delete(String, String),
}

impl Point {
    fn persist_presets(&mut self) {
        if self
            .tx
            .try_send((
                Command::SavePresets(self.presets.clone()),
                CancelFlag::new(),
            ))
            .is_err()
        {
            self.problem("Could not save presets. Service unavailable.");
        }
    }
    pub fn create_preset(&mut self, name: &str, settings: ConversionSettings, select: bool) {
        match self.presets.save_new(name, settings) {
            Ok(id) => {
                self.persist_presets();
                if select {
                    self.edits.preset = Some(id);
                    self.save_edits();
                } else {
                    self.success(format!("Saved \"{name}\" to your presets."));
                }
            }
            Err(e) => self.problem(e.to_string()),
        }
    }

    fn new_preset(&mut self) {
        let all = self.presets.all();
        let mut name = "My preset".to_string();
        let mut n = 2;
        while all
            .iter()
            .any(|p| p.preset.name.eq_ignore_ascii_case(&name))
        {
            name = format!("My preset {n}");
            n += 1;
        }
        self.create_preset(&name, self.edits.conversion.clone(), true);
    }

    pub fn sync_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ui.renaming == self.edits.preset {
            return;
        }
        let entry = self
            .edits
            .preset
            .as_deref()
            .and_then(|id| self.presets.presets.iter().find(|p| p.id == id));
        self.ui.renaming = entry.map(|p| p.id.clone());
        if let Some(preset) = entry {
            self.preset_name.update(cx, |field, cx| {
                field.set_value(preset.name.clone(), window, cx)
            });
        }
    }
    pub fn rename_preset(&mut self, name: &str) {
        let Some(id) = &self.ui.renaming else { return };
        if self
            .presets
            .find(id)
            .is_none_or(|p| p.builtin || p.preset.name == name)
        {
            return;
        }
        match self.presets.rename(id, name) {
            Ok(()) => self.persist_presets(),
            Err(e) => self.problem(e.to_string()),
        }
        self.ui.renaming = None;
    }

    fn accept_preset(&mut self) {
        match self.ui.preset_prompt.take() {
            Some(Prompt::Load(id, _, settings)) => {
                self.edits.preset = id;
                self.edits.conversion = settings;
                self.save_edits();
                self.fit_reader_output();
                return;
            }
            Some(Prompt::Save(id, _)) => {
                if let Err(e) = self.presets.overwrite(&id, self.edits.conversion.clone()) {
                    self.problem(e.to_string());
                    return;
                }
            }
            Some(Prompt::Delete(id, _)) => {
                if let Err(e) = self.presets.delete(&id) {
                    self.problem(e.to_string());
                    return;
                }
                if self.edits.preset.as_ref() == Some(&id) {
                    self.edits.preset = None;
                    self.edits.overridden.clear();
                }
                if self.settings.default_preset_id.as_ref() == Some(&id) {
                    self.settings.default_preset_id = None;
                }
                self.settings.device_presets.retain(|_, v| v != &id);
                self.save();
            }
            None => return,
        }
        self.persist_presets();
        self.db.follow_presets(&self.presets);
        if let Some(book) = self.db.find(&self.book) {
            self.edits = service::Edits::from(book);
        }
        self.save_edits();
    }
    pub fn close_preset_prompt(&mut self) -> bool {
        self.ui.preset_prompt.take().is_some()
    }
    pub fn preset_prompt(&self, cx: &Context<Self>) -> Option<Div> {
        let (title, note, action, cancel) = match self.ui.preset_prompt.as_ref()? {
            Prompt::Load(_, name, _) => (
                format!("Load “{name}”?"),
                "Loading a preset replaces this series' current settings with the preset's. Changes you made and did not save to a preset are lost.",
                "Load",
                "Cancel",
            ),
            Prompt::Save(_, name) => (
                format!("Save to “{name}”?"),
                "The preset is replaced with this series' current settings. Every series that uses the preset follows it.",
                "Save",
                "Cancel",
            ),
            Prompt::Delete(_, name) => (
                format!("Delete “{name}”?"),
                "The preset is removed. Series that used it keep their settings.",
                "Delete",
                "Keep",
            ),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x00000099))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    col()
                        .w(px(480.))
                        .max_w(relative(0.92))
                        .bg(rgb(BG))
                        .rounded(px(25.))
                        .p_6()
                        .child(label(title))
                        .child(note)
                        .child(
                            row()
                                .justify_end()
                                .child(
                                    button(cx, cancel, false, |s, _| s.ui.preset_prompt = None)
                                        .debug_selector(|| "preset-cancel".into()),
                                )
                                .child(
                                    button(cx, action, true, |s, _| s.accept_preset())
                                        .debug_selector(|| "preset-confirm".into()),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn preset_panel(&self, cx: &Context<Self>) -> Div {
        let last = self
            .exports
            .records
            .iter()
            .rev()
            .find(|r| r.series_id == self.book && r.settings.is_some());
        let last_on = last.is_some_and(|r| {
            r.preset_id == self.edits.preset
                && (r.settings.as_ref() == Some(&self.edits.conversion)
                    || self.edits.preset.is_none())
        });
        let mut list = col().gap(px(6.)).p_2();
        if let Some(rec) = last
            && let Some(settings) = &rec.settings
        {
            let id = rec.preset_id.clone();
            let settings = settings.clone();
            list = list.child(
                button(cx, "Last export", last_on, move |s, _| {
                    s.load_preset(id.clone(), "Last export".into(), settings.clone());
                })
                .justify_start()
                .rounded_lg(),
            );
        }
        for entry in self.presets.all() {
            let p = entry.preset;
            let active = !last_on && self.edits.preset.as_ref() == Some(&p.id);
            let mut head = row().min_h(px(26.)).w_full().gap_1();
            if active && !entry.builtin {
                head = head.child(
                    div()
                        .debug_selector(|| "preset-name".into())
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.preset_name)),
                );
            } else {
                let (id, name, settings) = (p.id.clone(), p.name.clone(), p.settings.clone());
                let key = id.clone();
                head = head.child(
                    div()
                        .id("choose")
                        .debug_selector(move || format!("preset-{key}"))
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .line_height(px(26.))
                        .truncate()
                        .child(p.name.clone())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.load_preset(Some(id.clone()), name.clone(), settings.clone());
                            cx.notify();
                        })),
                );
            }
            if active && p.settings != self.edits.conversion {
                head = head.child(div().text_xs().text_color(rgb(0xe3b341)).child("edited"));
            }
            if !entry.builtin {
                for icon in ["save", "trash"] {
                    let (id, name) = (p.id.clone(), p.name.clone());
                    head = head.child(
                        button_base(cx, icon, false, move |s, _| {
                            s.ui.preset_prompt = Some(if icon == "save" {
                                Prompt::Save(id.clone(), name.clone())
                            } else {
                                Prompt::Delete(id.clone(), name.clone())
                            });
                        })
                        .debug_selector(move || format!("preset-{icon}"))
                        .size(px(28.))
                        .px_0()
                        .rounded_md()
                        .bg(transparent_black())
                        .when(!active, |el| {
                            el.opacity(0.).group_hover("preset", |el| el.opacity(1.))
                        })
                        .child(illustrations::icon(
                            icon,
                            if icon == "save" { INK } else { 0xe48678 },
                            15.,
                        )),
                    );
                }
            }
            if active {
                head = head.child(illustrations::icon("check", LIGHT, 14.));
            }
            list = list.child(
                col()
                    .flex_none()
                    .id(p.id)
                    .group("preset")
                    .gap_2()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(if active { INK } else { SUB }))
                    .px_3()
                    .py(px(9.))
                    .bg(rgb(if active { SUB } else { DARK }))
                    .hover(|el| el.bg(rgb(SUB)))
                    .child(head)
                    .when(active && !p.description.is_empty(), |el| {
                        el.child(div().text_size(px(13.)).child(p.description))
                    }),
            );
        }
        list.child(
            button_base(cx, "new-preset", false, |s, _| s.new_preset())
                .debug_selector(|| "new-preset".into())
                .h(px(38.))
                .border_1()
                .border_color(rgb(SUB))
                .rounded(px(10.))
                .bg(transparent_black())
                .gap_2()
                .child(illustrations::icon("plus", INK, 14.))
                .child("New preset"),
        )
    }
    fn load_preset(&mut self, id: Option<String>, name: String, settings: ConversionSettings) {
        let same = self.edits.conversion == settings;
        self.ui.preset_prompt = Some(Prompt::Load(id, name, settings));
        if same {
            self.accept_preset()
        }
    }
}
