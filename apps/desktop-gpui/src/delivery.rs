//! A conversion has its own pause and cancellation state. A download, a
//! reader bookmark or another UI command must not resume or cancel it.
use super::*;
use mangapoint_desktop_core::{drive_identity::DriveIdentity, export::SavedExport};
use scene::*;

#[derive(Default)]
pub struct Delivery {
    pub plan: SavedExport,
    pub flag: Option<CancelFlag>,
    pub current: Option<(String, String)>,
    pub error: Option<(String, String, String)>,
    pub progress: logic::JobProgress,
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
            self.warn("An export is already waiting. Resume or remove it in Tasks.");
            return;
        }
        let flag = CancelFlag::new();
        if self.tx.try_send((command, flag.clone())).is_ok() {
            self.delivery.flag = Some(flag);
            self.delivery.error = None;
            self.delivery.changed = None;
            self.status.clear();
        } else {
            self.problem("Service unavailable");
        }
    }

    pub fn finish_export(&mut self, result: anyhow::Result<String>) {
        let failed = result.is_err()
            && self
                .delivery
                .flag
                .as_ref()
                .is_none_or(|f| !f.is_cancelled());
        let current = self.delivery.current.take();
        self.delivery.flag = None;
        self.delivery.progress = Default::default();
        self.completed(result);
        if failed {
            let (id, title) = current
                .or_else(|| {
                    let id = &self.delivery.plan.items.first()?.series_id;
                    Some((id.clone(), self.db.find(id)?.title.clone()))
                })
                .unwrap_or_else(|| (String::new(), "Export".into()));
            self.delivery.error = Some((id, title, self.status.clone()));
        }
    }

    pub fn toggle_delivery(&mut self) {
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

    pub fn remove_delivery(&mut self, id: &str) {
        let _ = self
            .tx
            .try_send((Command::RemoveExport(id.to_owned()), CancelFlag::new()));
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
            self.confirmation(
                cx,
                "Is this the same drive?",
                message,
                modal_actions()
                    .child(modal_button(
                        cx,
                        "cancel-drive",
                        "Cancel",
                        Tone::Normal,
                        |s, _| s.delivery.changed = None,
                    ))
                    .child(modal_button(
                        cx,
                        "confirm-drive",
                        "Send anyway",
                        Tone::Primary,
                        move |s, _| {
                            s.dispatch_export(Command::ResumeExport(Some(expected.clone())));
                        },
                    )),
            ),
        )
    }
}
