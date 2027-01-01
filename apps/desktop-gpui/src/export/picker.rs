//! The picker sits over the live editor. Project the eligible titles when
//! opening or receiving a library snapshot and build only the visible rows.
use super::*;
use dialogs::{Tone, modal_actions, modal_button, modal_title};
use std::collections::HashSet;

const ROW: f32 = 75.;
pub(super) struct Picker {
    available: Arc<Vec<usize>>,
    closing: Option<Instant>,
}

impl Point {
    fn available_series(&self) -> Arc<Vec<usize>> {
        let included: HashSet<_> = self.plan.items.iter().map(|i| &i.id).collect();
        Arc::new(
            self.db
                .series
                .iter()
                .enumerate()
                .filter(|(_, b)| {
                    !b.is_sample() && !b.chapters.is_empty() && !included.contains(&b.id)
                })
                .map(|(i, _)| i)
                .collect(),
        )
    }
    pub fn picking_series(&self) -> bool {
        self.plan.picker.is_some()
    }
    pub fn open_picker(&mut self) {
        self.plan.picker = Some(Picker {
            available: self.available_series(),
            closing: None,
        });
        self.focus_page = true;
    }
    pub fn refresh_picker(&mut self) {
        let available = self.available_series();
        if let Some(picker) = &mut self.plan.picker
            && picker.closing.is_none()
        {
            picker.available = available;
        }
    }
    pub fn close_picker(&mut self) {
        if self.settings.animations == library::Animations::Clean {
            if let Some(picker) = &mut self.plan.picker {
                picker.closing.get_or_insert_with(Instant::now);
            }
        } else {
            self.plan.picker = None;
        }
    }
    fn picker_row(&self, i: usize, cx: &Context<Self>) -> Div {
        let Some(b) = self.db.series.get(i) else {
            return div().h(px(ROW));
        };
        let id = b.id.clone();
        div().h(px(ROW)).child(
            row()
                .id(("available", i))
                .button_role(format!("Add {} to this export", b.title))
                .debug_selector(move || format!("available-{i}"))
                .h(px(ROW - 6.))
                .w_full()
                .gap(px(12.))
                .px(px(10.))
                .py(px(8.))
                .cursor_pointer()
                .border_1()
                .border_color(rgb(THIRD))
                .rounded(px(8.))
                .hover(|e| e.bg(rgb(SUB)).border_color(rgb(0x5a4739)))
                .child(series_cover(b, &self.settings))
                .child(series_text(
                    &b.title,
                    format!(
                        "{} · {}",
                        quantity(b.chapters.len(), "chapter"),
                        wording::human_bytes(b.bytes())
                    ),
                ))
                .child(icon("plus", INK, 16.).flex_none())
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.plan.picker.as_ref().is_some_and(|p| p.closing.is_none()) {
                        s.add_series(id.clone());
                        s.close_picker();
                        cx.notify();
                    }
                })),
        )
    }
    pub fn export_picker(
        &mut self,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let picker = self.plan.picker.as_ref()?;
        let exit = picker
            .closing
            .map(|start| start.elapsed().as_secs_f32() / 0.18);
        if let Some(t) = exit {
            if t >= 1. {
                self.plan.picker = None;
                return None;
            }
            window.request_animation_frame();
        }
        let available = picker.available.clone();
        let mut body = col()
            .gap_0()
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.close_picker();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                row()
                    .h(px(34.))
                    .gap(px(10.))
                    .mb(px(6.))
                    .child(modal_title("Add a series to this export").flex_1().mb_0())
                    .child(
                        button_base(cx, "close-adding", false, |s, _| s.close_picker())
                            .debug_selector(|| "close-adding".into())
                            .aria_label("Close")
                            .tooltip(tip("Close"))
                            .bg(rgba(0))
                            .child(icon("x", 0x817f7f, 16.)),
                    ),
            );
        if available.is_empty() {
            body = body.child(
                div()
                    .debug_selector(|| "no-available-series".into())
                    .text_color(rgb(0x817f7f))
                    .line_height(px(21.))
                    .child("Every downloaded series is already in this export."),
            );
        } else {
            let height = (available.len() as f32 * ROW).min((h - 184.).max(ROW));
            body = body.child(
                uniform_list(
                    "available-series",
                    available.len(),
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|j| s.picker_row(available[j], cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .w_full()
                .h(px(height)),
            );
        }
        body = body.child(
            modal_actions()
                .when(!picker.available.is_empty(), |d| d.mt(px(12.)))
                .child(modal_button(
                    cx,
                    "done-adding",
                    "Done",
                    Tone::Primary,
                    |s, _| s.close_picker(),
                )),
        );
        Some(self.modal_with_exit(cx, 460., body, exit))
    }
}
