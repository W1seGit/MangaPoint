//! The destination is visible before the user starts a transfer. Polling
//! removable volumes is confined to the USB panel and the background pool.
use super::*;
use library::ExportMethod::{Usb, WiFi};
use pipeline::{ExportTarget, export::Drive};

#[derive(Default)]
pub(super) struct Destination {
    poll: Option<Task<()>>,
    drives: Vec<Drive>,
    present: bool,
    pub(super) folder: Option<Entity<InputState>>,
}
impl Point {
    pub fn stop_drive_scan(&mut self) {
        self.ui.target.poll = None;
        self.ui.target.present = false;
        self.ui.target.drives.clear();
    }
    pub(super) fn sync_drives(&mut self, cx: &mut Context<Self>) {
        if self.ui.destination != Some(Usb) {
            self.stop_drive_scan();
            return;
        }
        if self.ui.target.poll.is_some() {
            return;
        }
        self.ui.target.poll = Some(cx.spawn(async move |view, cx| {
            loop {
                let Ok((id, chosen)) = view.read_with(cx, |s, _| {
                    (
                        s.settings.device.clone(),
                        s.settings.reader_setup().reader_dir,
                    )
                }) else {
                    break;
                };
                let path = chosen.clone();
                let (now, found) = cx
                    .background_executor()
                    .spawn(async move {
                        (
                            pipeline::export::removable_drives(),
                            path.is_some_and(|p| p.is_dir()),
                        )
                    })
                    .await;
                if view
                    .update(cx, |s, cx| {
                        if s.ui.destination != Some(Usb)
                            || s.settings.device != id
                            || s.settings.reader_setup().reader_dir != chosen
                        {
                            return;
                        }
                        let mut present = found;
                        if !found && let Some(drive) = now.first() {
                            s.set_mount(drive.mount.clone());
                            present = true;
                        }
                        if s.ui.target.present != present || s.ui.target.drives != now {
                            s.ui.target.drives = now;
                            s.ui.target.present = present;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
            }
        }));
    }
    pub fn set_mount(&mut self, path: PathBuf) {
        self.settings
            .update_reader_setup(|r| r.reader_dir = Some(path));
        self.ui.target.present = true;
        self.persist_destination();
    }
    fn persist_destination(&self) {
        let _ = self.tx.try_send((
            Command::Settings(Box::new(self.settings.clone())),
            CancelFlag::new(),
        ));
    }
    pub(super) fn save_reader_target(&mut self, cx: &App) {
        if self.ui.destination.is_none() || self.ui.wifi_for.as_ref() != Some(&self.settings.device)
        {
            return;
        }
        let Some(field) = &self.ui.target.folder else {
            return;
        };
        let folder = field.read(cx).value().trim().to_owned();
        let url = self.wifi.read(cx).value().trim().to_owned();
        let mut setup = self.settings.reader_setup();
        let before = setup.clone();
        if !folder.is_empty() {
            setup.folder = folder;
        }
        if self.ui.destination == Some(WiFi) {
            setup.wifi_url = (!url.is_empty()).then_some(url);
        }
        if setup != before {
            self.settings.update_reader_setup(|r| *r = setup);
            self.persist_destination();
        }
    }
    fn output_path(&self) -> PathBuf {
        self.settings
            .export
            .output_dir
            .clone()
            .unwrap_or_else(|| service::paths().default_export_dir())
    }
    pub fn start_export(&mut self, cx: &Context<Self>) {
        self.save_reader_target(cx);
        let setup = self.settings.reader_setup();
        let target = match self.ui.destination {
            None => ExportTarget::Folder {
                path: self.output_path(),
            },
            Some(Usb) => {
                let Some(mount) = setup.reader_dir.filter(|_| self.ui.target.present) else {
                    self.status = "Connect the reader or choose its drive first.".into();
                    return;
                };
                ExportTarget::Device {
                    mount,
                    folder: setup.folder,
                }
            }
            Some(WiFi) => {
                let url = setup.wifi_url.unwrap_or_default();
                if !url.starts_with("http://") && !url.starts_with("https://") {
                    self.status = "Enter the reader URL including http:// or https://".into();
                    return;
                }
                ExportTarget::WebDav {
                    base_url: url,
                    folder: setup.folder,
                }
            }
        };
        let Some(batch) = self.export_batch(cx) else {
            return;
        };
        self.go(Tasks);
        self.send(Command::Export(batch, target), "Exporting…");
    }
    pub(super) fn destination_picker(&self, cx: &Context<Self>) -> Div {
        let setup = self.settings.reader_setup();
        let chosen = self.ui.destination;
        let mut body = col().gap_1().mt_1().child(div().text_xs().child("Send to"));
        for (name, icon, target) in [
            ("Folder on this computer", "folder-open", None),
            (
                "On my reader",
                "hard-drive",
                Some(if setup.usb { Usb } else { WiFi }),
            ),
        ] {
            if target.is_some() && !setup.usb && !setup.wifi {
                continue;
            }
            let active = target.is_some() == chosen.is_some();
            body = body.child(
                button_base(cx, name, active, move |s, cx| {
                    s.save_reader_target(cx);
                    if target.is_none() || s.ui.destination.is_none() {
                        s.ui.destination = target;
                    }
                })
                .debug_selector(move || name.into())
                .px_3()
                .gap_2()
                .justify_start()
                .when(!active, |el| el.bg(rgb(DARK)))
                .child(illustrations::icon(
                    icon,
                    if active { DARK } else { INK },
                    16.,
                ))
                .child(name),
            );
        }
        let Some(via) = chosen else {
            let path = self.output_path().display().to_string();
            return body.child(
                row()
                    .gap_1()
                    .mt_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .id("target-path")
                            .child(path.clone())
                            .tooltip(move |w, cx| {
                                gpui_component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                            }),
                    )
                    .child(
                        button(cx, "Choose folder…", false, |s, cx| {
                            s.pick_storage(true, cx)
                        })
                        .px_2()
                        .text_xs(),
                    ),
            );
        };
        if setup.usb && setup.wifi {
            body = body.child(
                row()
                    .child(button(cx, "USB", via == Usb, |s, cx| {
                        s.save_reader_target(cx);
                        s.ui.destination = Some(Usb)
                    }))
                    .child(button(cx, "Wi-Fi", via == WiFi, |s, _| {
                        s.ui.destination = Some(WiFi)
                    })),
            );
        }
        if via == Usb {
            let path = setup
                .reader_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "No drive found yet".into());
            body = body.child(
                row()
                    .gap_1()
                    .mt_1()
                    .child(div().flex_1().min_w_0().truncate().child(path))
                    .child(
                        button(cx, "Choose…", false, |s, cx| {
                            s.file_dialog(true, true, cx)
                        })
                        .px_2(),
                    ),
            );
            if !self.ui.target.present && setup.reader_dir.is_some() {
                body = body.child("The selected drive is not connected.");
            }
            for drive in &self.ui.target.drives {
                let mount = drive.mount.clone();
                let name = if drive.name.is_empty() {
                    mount.display().to_string()
                } else {
                    drive.name.clone()
                };
                let active = setup.reader_dir.as_ref() == Some(&mount);
                body = body.child(
                    button_base(cx, mount.display().to_string(), active, move |s, _| {
                        s.set_mount(mount.clone())
                    })
                    .px_2()
                    .gap_1()
                    .text_xs()
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(format!(
                        "{} free",
                        wording::human_bytes(drive.available_bytes)
                    )),
                );
            }
        } else {
            body = body.child("Reader URL").child(Input::new(&self.wifi));
        }
        body.child("Folder on the reader")
            .when_some(self.ui.target.folder.as_ref(), |el, field| {
                el.child(Input::new(field))
            })
    }
}
