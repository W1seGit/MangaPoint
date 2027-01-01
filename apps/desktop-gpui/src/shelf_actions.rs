use super::*;

impl Point {
    fn bulk_prompt(&mut self, downloads: bool) {
        let Some(chosen) = self.shelf.chosen.take() else {
            return;
        };
        let ids = if downloads {
            &chosen.removable_downloads
        } else {
            &chosen.ids
        };
        if ids.is_empty() {
            return;
        }
        self.shelf.selected.clear();
        self.shelf.dialog = Some(Dialog::Bulk(ids.clone(), downloads));
    }

    fn export_selection(&mut self) {
        let Some(chosen) = self.shelf.chosen.take() else {
            return;
        };
        self.shelf.selected.clear();
        if let Some((first, others)) = chosen.with_pages.split_first() {
            self.export_only(first.clone());
            for id in others {
                self.add_series(id.clone());
            }
        }
    }

    pub fn selected_bar(&self, w: f32, cx: &Context<Self>) -> Option<Div> {
        let chosen = self.shelf.chosen.as_ref().filter(|c| !c.ids.is_empty())?;
        let visible = self.shelf.indices.clone()?;
        let all = chosen.ids.len() == visible.len();
        let select = row()
            .id("select-all-series")
            .role(Role::Button)
            .tab_index(0)
            .focus_visible(button::focus_outline)
            .debug_selector(|| "select-all-series".into())
            .cursor_pointer()
            .text_size(px(11.89))
            .text_color(rgb(0x817f7f))
            .hover(|el| el.text_color(rgb(INK)))
            .underline()
            .line_height(px(15.))
            .child(if all { "Select none" } else { "Select all" })
            .on_click(cx.listener(move |s, _, _, cx| {
                s.shelf.chosen = None;
                s.shelf.selected.clear();
                if !all {
                    s.shelf.selected.extend(
                        visible
                            .iter()
                            .filter_map(|&i| s.db.series.get(i))
                            .map(|b| b.id.clone()),
                    );
                }
                cx.notify();
            }));
        let summary = col()
            .mr(px(6.))
            .gap_0()
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .line_height(px(18.))
                            .child(format!("{} selected", chosen.ids.len())),
                    )
                    .child(select),
            )
            .child(
                div()
                    .text_color(rgb(0x817f7f))
                    .text_size(px(12.47))
                    .line_height(px(16.))
                    .child(format!(
                        "{} on this computer",
                        wording::human_bytes(chosen.bytes)
                    )),
            );
        let mut buttons = row().gap(px(10.));
        let control = |base: Button, glyph: &str, primary: bool, label: &'static str| {
            let words = w >= 1700. && !label.is_empty();
            let help = match glyph {
                "file-down" => "Edit and export the downloaded chapters of the series you ticked",
                "ellipsis" => "More actions",
                _ => label,
            };
            base.h(px(38.))
                .px(px(if words { 18. } else { 12. }))
                .gap(px(8.))
                .text_size(px(13.775))
                .font_weight(if primary {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .child(icon(
                    glyph,
                    if primary { DARK } else { INK },
                    match glyph {
                        "ellipsis" => 18.,
                        "file-down" => 15.,
                        _ => 16.,
                    },
                ))
                .when(words, |el| el.child(label))
                .aria_label(if label.is_empty() { help } else { label })
                .tooltip(tip(help))
        };
        if !chosen.downloadable.is_empty() {
            buttons = buttons.child(control(
                button_base(cx, "download-selection", true, |s, _| {
                    if let Some(chosen) = &s.shelf.chosen {
                        s.open_download_plan(chosen.downloadable.clone())
                    }
                })
                .debug_selector(|| "download-selection".into()),
                "download",
                true,
                "Download…",
            ));
        }
        if !chosen.with_pages.is_empty() {
            buttons = buttons.child(control(
                button_base(cx, "export-selection", false, |s, _| s.export_selection())
                    .debug_selector(|| "export-selection".into()),
                "file-down",
                false,
                "Export…",
            ));
        }
        let more = button_base(cx, "library-selection-menu", false, |s, _| {
            s.shelf.menu = Some(Menu::Selection)
        })
        .debug_selector(|| "library-selection-menu".into());
        let mut anchor = div().relative().child(control(more, "ellipsis", false, ""));
        if self.shelf.menu == Some(Menu::Selection) {
            let mut menu = col();
            if !chosen.removable_downloads.is_empty() {
                menu = menu.child(
                    item("Delete downloads", "trash", cx, |s, _| s.bulk_prompt(true))
                        .text_color(rgb(0xf08585))
                        .debug_selector(|| "delete-selection-downloads".into())
                        .tooltip(tip("Delete the downloaded chapters but keep the series")),
                );
            }
            menu = menu.child(
                item("Remove from library", "x", cx, |s, _| s.bulk_prompt(false))
                    .text_color(rgb(0xf08585))
                    .debug_selector(|| "remove-selection".into())
                    .tooltip(tip("Take the series out of your library")),
            );
            anchor = anchor.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .child(self.library_popup(menu, 220., true, cx)),
            );
        }
        Some(
            self.action_bar(w)
                .debug_selector(|| "library-actions".into())
                .child(summary)
                .child(buttons.child(anchor)),
        )
    }
}
