//! A conversion has its own pause and cancellation state. A download, a
//! reader bookmark or another UI command must not resume or cancel it.
use super::*;
use mangapoint_desktop_core::{drive_identity::DriveIdentity, export::SavedExport};
use scene::*;

#[derive(Default)]
pub struct Delivery {
    pub plan: SavedExport,
    pub flag: Option<CancelFlag>,
    pub message: String,
    pub progress: transfers::Progress,
    pub changed: Option<(PathBuf, DriveIdentity, DriveIdentity)>,
}

impl Delivery {
    pub fn active(&self) -> bool {
        self.flag.is_some() || !self.plan.items.is_empty()
    }
    pub fn running(&self) -> bool {
        self.flag
            .as_ref()
            .is_some_and(|f| !f.is_paused() && !f.is_cancelled())
    }
}

impl Point {
    pub fn dispatch_export(&mut self, command: Command) {
        if self.delivery.flag.is_some()
            || (matches!(command, Command::Export(..)) && self.delivery.active())
        {
            self.status = "An export is already waiting. Resume or remove it in Tasks.".into();
            return;
        }
        let flag = CancelFlag::new();
        if self.tx.try_send((command, flag.clone())).is_ok() {
            self.delivery.flag = Some(flag);
            self.delivery.message = "Preparing…".into();
            self.delivery.changed = None;
            self.status.clear();
        } else {
            self.status = "Service unavailable".into();
        }
    }

    pub fn finish_export(&mut self, result: anyhow::Result<String>) {
        self.delivery.flag = None;
        self.delivery.progress = Default::default();
        self.delivery.message = result.unwrap_or_else(|e| format!("{e:#}"));
        self.status.clone_from(&self.delivery.message);
        if !self.status.is_empty() {
            self.history.insert(0, self.status.clone());
            self.history.truncate(60);
        }
    }

    fn toggle_delivery(&mut self) {
        if let Some(flag) = &self.delivery.flag {
            if flag.is_paused() {
                flag.resume()
            } else {
                flag.pause()
            }
        } else {
            self.dispatch_export(Command::ResumeExport(None));
        }
    }

    fn remove_delivery(&mut self, id: &str) {
        let _ = self
            .tx
            .try_send((Command::RemoveExport(id.to_owned()), CancelFlag::new()));
    }

    pub fn delivery_queue(&self, cx: &Context<Self>) -> Div {
        let state = &self.delivery;
        let paused = !state.running();
        let mut queue = col().gap(px(10.)).mt(px(24.)).child(
            div()
                .font_family(PIXEL)
                .text_color(white())
                .text_size(px(19.))
                .child("Exporting"),
        );
        if state.plan.items.is_empty() {
            if let Some((_, title)) = &state.progress.export {
                queue = queue.child(self.delivery_row(title.clone(), None, paused, cx));
            } else {
                queue = queue.child(state.message.clone());
            }
        }
        for (index, item) in state.plan.items.iter().enumerate() {
            let id = item.series_id.clone();
            let title = self
                .db
                .find(&id)
                .map_or_else(|| id.clone(), |book| book.title.clone());
            if index == 0 {
                queue = queue.child(self.delivery_row(title, Some(id), paused, cx));
            } else {
                queue = queue.child(
                    row()
                        .child(div().flex_1().truncate().child(title))
                        .child(
                            div()
                                .text_color(rgb(0x817f7f))
                                .child(quantity(item.keys.len(), "chapter")),
                        )
                        .child(
                            button_base(cx, format!("drop-waiting-{index}"), false, move |s, _| {
                                s.remove_delivery(&id)
                            })
                            .debug_selector(move || format!("drop-waiting-{index}"))
                            .child("Remove"),
                        ),
                );
            }
        }
        queue
    }

    fn delivery_row(
        &self,
        title: String,
        id: Option<String>,
        paused: bool,
        cx: &Context<Self>,
    ) -> Div {
        let fraction = self.delivery.progress.fraction();
        col()
            .gap(px(8.))
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        button_base(cx, "pause-export", false, |s, _| s.toggle_delivery())
                            .debug_selector(|| "pause-export".into())
                            .gap_2()
                            .child(illustrations::icon(
                                if paused { "play" } else { "pause" },
                                INK,
                                15.,
                            ))
                            .child(if paused { "Resume" } else { "Pause" }),
                    )
                    .when_some(id, |r, id| {
                        r.child(
                            button_base(cx, "remove-export", false, move |s, _| {
                                s.remove_delivery(&id)
                            })
                            .debug_selector(|| "remove-export".into())
                            .child(if paused {
                                "Remove"
                            } else {
                                "Cancel"
                            }),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .bg(rgb(THIRD))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(rgb(INK))
                            .w(relative(fraction)),
                    ),
            )
            .child(div().text_color(rgb(0x817f7f)).child(if paused {
                "Paused".to_owned()
            } else {
                self.delivery.message.clone()
            }))
    }

    pub fn drive_confirmation(&self, cx: &Context<Self>) -> Option<Div> {
        let (path, was, now) = self.delivery.changed.as_ref()?;
        let message = format!(
            "This export began on {}. The drive at {} now is {}. Send the files there anyway?",
            was.describe(),
            path.display(),
            now.describe()
        );
        let expected = now.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x100d0bc7))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    col()
                        .w(px(460.))
                        .p_6()
                        .bg(rgb(SUB))
                        .rounded(px(25.))
                        .child(label("Is this the same drive?"))
                        .child(message)
                        .child(
                            row()
                                .justify_end()
                                .child(
                                    button_base(cx, "cancel-drive", false, |s, _| {
                                        s.delivery.changed = None
                                    })
                                    .debug_selector(|| "cancel-drive".into())
                                    .child("Cancel"),
                                )
                                .child(
                                    button_base(cx, "confirm-drive", true, move |s, _| {
                                        s.dispatch_export(Command::ResumeExport(Some(
                                            expected.clone(),
                                        )));
                                    })
                                    .debug_selector(|| "confirm-drive".into())
                                    .child("Send anyway"),
                                ),
                        ),
                ),
        )
    }
}
