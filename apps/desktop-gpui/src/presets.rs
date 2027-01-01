//! Native preset controls. Keep edits on the UI thread and send snapshots to
//! the profile worker in the same order as the series changes that use them.
use super::*;
use library::ConversionSettings;

pub(super) struct NameEdit {
    id: String,
    submitted: String,
}

pub(super) enum Prompt {
    Load(Option<String>, String, ConversionSettings),
    Save(String, String),
    Delete(String, String),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Last,
    Builtin,
    Mine,
}

struct PresetCard {
    id: Option<String>,
    name: String,
    description: String,
    settings: ConversionSettings,
    active: bool,
    kind: Kind,
}

impl Point {
    fn persist_presets(&mut self, confirmation: Option<String>) {
        if self
            .tx
            .try_send((
                Command::SavePresets {
                    presets: self.presets.clone(),
                    confirmation,
                },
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
                self.persist_presets(
                    (!select).then(|| format!("Saved \"{name}\" to your presets.")),
                );
                if select {
                    self.edits.preset = Some(id);
                    self.save_edits();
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
        if self.ui.renaming.as_ref().map(|draft| &draft.id) == self.edits.preset.as_ref() {
            return;
        }
        let entry = self
            .edits
            .preset
            .as_deref()
            .and_then(|id| self.presets.presets.iter().find(|p| p.id == id));
        self.ui.renaming = entry.map(|p| NameEdit {
            id: p.id.clone(),
            submitted: p.name.clone(),
        });
        if let Some(preset) = entry {
            self.preset_name.update(cx, |field, cx| {
                field.set_value(preset.name.clone(), window, cx)
            });
        }
    }
    pub fn rename_preset(&mut self, name: &str) {
        let Some(edit) = &mut self.ui.renaming else {
            return;
        };
        // Enter and blur can submit the same edit. Leave invalid text
        // available for correction without reporting the error twice.
        if edit.submitted == name {
            return;
        }
        edit.submitted = name.to_owned();
        match self.presets.rename(&edit.id, name) {
            Ok(()) => {
                // Only reset the caret when the stored text differs
                // (for example after trimming repeated whitespace).
                if self
                    .presets
                    .find(&edit.id)
                    .is_some_and(|p| p.preset.name != name)
                {
                    self.ui.renaming = None;
                }
                self.persist_presets(None);
            }
            Err(e) => self.problem(e.to_string()),
        }
    }

    fn accept_preset(&mut self) {
        let message = match self.ui.preset_prompt.take() {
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
                "Preset saved."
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
                "Preset deleted."
            }
            None => return,
        };
        self.persist_presets(Some(message.into()));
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
        let tone = if matches!(self.ui.preset_prompt, Some(Prompt::Delete(..))) {
            Tone::Danger
        } else {
            Tone::Primary
        };
        Some(
            self.confirmation(
                cx,
                title,
                note,
                modal_actions()
                    .child(modal_button(
                        cx,
                        "preset-cancel",
                        cancel,
                        Tone::Normal,
                        |s, _| s.ui.preset_prompt = None,
                    ))
                    .child(modal_button(cx, "preset-confirm", action, tone, |s, _| {
                        s.accept_preset()
                    })),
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
        let mut list = col().gap(px(6.)).px(px(14.)).pt(px(4.)).pb(px(14.));
        if let Some(record) = last
            && let Some(settings) = record.settings.clone()
        {
            let ago = wording::ago(service::now(), record.at);
            let description = format!(
                "The settings this series was last exported with ({ago}), so the next part matches the first. Only an export changes it."
            );
            list = list.child(self.preset_card(
                PresetCard {
                    name: "Last export".into(),
                    id: record.preset_id.clone(),
                    settings,
                    description,
                    kind: Kind::Last,
                    active: last_on,
                },
                cx,
            ));
        }
        for entry in self.presets.all() {
            let p = entry.preset;
            let active = !last_on && self.edits.preset.as_ref() == Some(&p.id);
            list = list.child(self.preset_card(
                PresetCard {
                    id: Some(p.id),
                    name: p.name,
                    settings: p.settings,
                    description: p.description,
                    kind: if entry.builtin {
                        Kind::Builtin
                    } else {
                        Kind::Mine
                    },
                    active,
                },
                cx,
            ));
        }
        list.child(card::Add(
            card::new_button(cx, "new-preset", "New preset", |s, _| s.new_preset())
                .tooltip(tip("Keep this series' settings as a preset of your own")),
        ))
    }
    fn preset_card(&self, card: PresetCard, cx: &Context<Self>) -> card::Card {
        let PresetCard {
            id,
            name,
            settings,
            description,
            kind,
            active,
        } = card;
        let edited = active && settings != self.edits.conversion;
        let last = kind == Kind::Last;
        let key = if last {
            "preset-last-export".to_owned()
        } else {
            format!("preset-{}", id.as_deref().unwrap_or_default())
        };
        let mut head = row().gap(px(8.)).min_h(px(26.)).w_full();
        if kind == Kind::Mine && active {
            head = head.child(
                div()
                    .id("preset-editor")
                    .tooltip(tip("Click to rename"))
                    .debug_selector(|| "preset-name".into())
                    .h(px(26.))
                    .ml(px(-7.))
                    .min_w_0()
                    .flex_1()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgba(0))
                    .hover(|e| e.border_color(rgb(0x5a4739)))
                    .child(
                        Input::new(&self.preset_name)
                            .aria_label("Preset name")
                            .appearance(false)
                            .h(px(24.))
                            .relative()
                            .left(px(-4.))
                            .top(px(-3.))
                            .text_color(rgb(INK)),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation()),
            );
        } else {
            head = head.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .line_height(px(17.))
                    .child(name.clone()),
            );
        }
        if edited {
            head = head.child(
                div()
                    .debug_selector(|| "preset-edited".into())
                    .flex_none()
                    .bg(rgb(THIRD))
                    .rounded_full()
                    .px(px(8.))
                    .text_size(px(11.31))
                    .line_height(px(16.))
                    .text_color(rgb(0xe3b341))
                    .child("edited"),
            );
        }
        let mut actions = Vec::new();
        if kind == Kind::Mine
            && let Some(key) = &id
        {
            for (glyph, color, tip) in [
                ("save", INK, "Save this series' settings to this preset"),
                ("trash", 0xf08585, "Delete this preset"),
            ] {
                let (id, name) = (key.clone(), name.clone());
                actions.push((
                    color,
                    row()
                        .id(glyph)
                        .button_role(tip)
                        .debug_selector(move || format!("preset-{glyph}"))
                        .size(px(28.))
                        .rounded(px(6.))
                        .justify_center()
                        .cursor_pointer()
                        .child(button_icon(glyph, 15.))
                        .tooltip(move |w, cx| {
                            gpui_component::tooltip::Tooltip::new(tip).build(w, cx)
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.ui.preset_prompt = Some(if glyph == "save" {
                                Prompt::Save(id.clone(), name.clone())
                            } else {
                                Prompt::Delete(id.clone(), name.clone())
                            });
                            cx.notify()
                        })),
                ));
            }
        }
        let description = (active && !description.is_empty()).then(|| {
            div()
                .when(last, |e| {
                    e.debug_selector(|| "last-export-description".into())
                })
                .mt(px(8.))
                .mb(px(2.))
                .text_size(px(11.89))
                .line_height(px(17.835))
                .text_color(rgb(0x817f7f))
                .child(description)
        });
        let body = col()
            .id(SharedString::from(key.clone()))
            .button_role(name.clone())
            .aria_toggled(active.into())
            .debug_selector(move || key.clone())
            .on_click(cx.listener(move |s, _, _, cx| {
                s.load_preset(id.clone(), name.clone(), settings.clone());
                cx.notify()
            }));
        card::Card {
            body,
            head,
            description,
            active,
            last,
            actions,
        }
    }
    fn load_preset(&mut self, id: Option<String>, name: String, settings: ConversionSettings) {
        let same = self.edits.conversion == settings;
        self.ui.preset_prompt = Some(Prompt::Load(id, name, settings));
        if same {
            self.accept_preset()
        }
    }
}
