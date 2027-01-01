//! The destination is visible before the user starts a transfer. Polling
//! removable volumes is confined to the USB panel and the background pool.
use super::send_panel::{LINE, MUTED, caption, option, segment, segments, stack};
use super::*;
use illustrations::icon;
use library::ExportMethod::{Usb, WiFi};
use mangapoint_desktop_core::reader_target::{USB_HELP, UsbStatus, WIFI_HELP, usb_status};
use pipeline::{ExportTarget, export::Drive};

const GONE: &str = "The reader is not connected. Plug it in (drive mode), or choose another place.";
const USB_WAIT: &str =
    "Looking for your reader. Plug it in with USB (drive mode) and it will be picked up here.";
const WIFI_NOTE: &str = "Wi-Fi is slow: a whole series can take an hour or more to send. We recommend USB, or Wi-Fi for a few chapters at a time.";
#[derive(Default)]
pub(super) struct Destination {
    pub(super) readers: ScrollHandle,
    choosing: bool,
    poll: Option<Task<()>>,
    drives: Vec<Drive>,
    present: bool,
    pub(super) folder: Option<Entity<InputState>>,
}
impl Point {
    fn browse_reader(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let reader = self.settings.device.clone();
        let start = self.settings.reader_setup().reader_dir;
        cx.spawn(async move |this, cx| {
            let folder = mangapoint_desktop_core::chooser::Folder::Reader
                .pick(start)
                .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if let Some(dest) = folder {
                    if s.settings.device == reader {
                        s.set_mount(dest);
                    } else {
                        s.warn("The selected reader changed. Choose its drive again.");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stop_drive_scan(&mut self) {
        self.ui.target.choosing = false;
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
                    self.warn("Connect the reader or choose its drive first.");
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
                    self.warn("Enter the reader URL including http:// or https://");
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
        self.dispatch_export(Command::Export(batch, target));
    }
    pub fn fit_transfer_method(&mut self) {
        let Some(chosen) = self.ui.destination else {
            return;
        };
        let setup = self.settings.reader_setup();
        self.ui.destination = match chosen {
            Usb if !setup.usb => setup.wifi.then_some(WiFi),
            WiFi if !setup.wifi => setup.usb.then_some(Usb),
            _ => Some(chosen),
        };
    }
    pub fn close_drive_menu(&mut self) -> bool {
        std::mem::take(&mut self.ui.target.choosing)
    }

    fn drive_menu(&self, width: f32, cx: &Context<Self>) -> AnyElement {
        use gpui_component::FocusTrapElement;
        let (index, scope) = self.dialogs.mount(cx);
        let chosen = self.settings.reader_setup().reader_dir;
        let mut menu = menu_surface()
            .gap_0()
            .w(px(width))
            .max_h(px(340.))
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.close_drive_menu();
                cx.stop_propagation();
                cx.notify()
            }));
        let mut entries = col()
            .id("drive-menu-rows")
            .gap(px(2.))
            .min_h_0()
            .overflow_y_scroll();
        for (i, drive) in self.ui.target.drives.iter().enumerate() {
            let mount = drive.mount.clone();
            let active = chosen.as_ref() == Some(&mount);
            let name = if drive.name.trim().is_empty() {
                "Drive"
            } else {
                &drive.name
            };
            let label = format!(
                "{} · {name} · {} free",
                mount.display(),
                wording::human_bytes(drive.available_bytes)
            );
            entries = entries.child(
                row()
                    .id(("reader-drive", i))
                    .button_role(label.clone())
                    .aria_selected(active)
                    .debug_selector(move || format!("reader-drive-{i}"))
                    .p(px(10.))
                    .gap(px(10.))
                    .rounded(px(13.))
                    .cursor_pointer()
                    .hover(|e| e.bg(rgb(THIRD)))
                    .child(icon("hard-drive", INK, 15.).flex_none())
                    .child(div().flex_1().min_w_0().child(label))
                    .when(active, |e| e.child(icon("check", INK, 14.).flex_none()))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.set_mount(mount.clone());
                        s.close_drive_menu();
                        cx.notify()
                    })),
            );
        }
        if self.ui.target.drives.is_empty() {
            entries = entries.child(
                div()
                    .py(px(9.))
                    .px(px(12.))
                    .text_color(rgb(MUTED))
                    .text_size(px(12.76))
                    .line_height(px(15.))
                    .child("No drive found yet"),
            );
        }
        menu = menu.child(entries).child(
            row()
                .id("browse-reader-folder")
                .button_role("Browse for a folder…")
                .line_height(px(17.))
                .debug_selector(|| "browse-reader-folder".into())
                .cursor_pointer()
                .px(px(12.))
                .py(px(9.))
                .gap(px(10.))
                .rounded(px(13.))
                .hover(|e| e.bg(rgb(THIRD)))
                .child(icon("folder-open", INK, 15.).flex_none())
                .child("Browse for a folder…")
                .on_click(cx.listener(|s, _, _, cx| {
                    s.close_drive_menu();
                    s.browse_reader(cx);
                    cx.notify()
                })),
        );
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.), px(6.)))
                .snap_to_window_with_margin(px(12.))
                .child(
                    div()
                        .tab_group()
                        .focus_trap(("drive-choices", index), &scope)
                        .role(Role::Menu)
                        .aria_label("Choose your reader")
                        .child(menu_in(
                            menu.relative(),
                            "drive-menu",
                            0.,
                            self.settings.animations,
                        )),
                ),
        )
        .with_priority(2)
        .into_any_element()
    }

    fn usb_destination(&self, setup: &library::ReaderSetup, width: f32, cx: &Context<Self>) -> Div {
        let path = setup
            .reader_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "No drive found yet".into());
        let body = col()
            .flex_none()
            .gap_0()
            .child(
                folder_path(path).child(
                    button(cx, "Choose…", false, |s, _| s.ui.target.choosing ^= true)
                        .debug_selector(|| "choose-reader-drive".into())
                        .aria_expanded(self.ui.target.choosing)
                        .h(px(34.))
                        .text_size(px(13.05))
                        .font_weight(FontWeight::MEDIUM),
                ),
            )
            .when(self.ui.target.choosing, |el| {
                el.child(div().relative().h_0().child(self.drive_menu(width, cx)))
            });
        let drives = &self.ui.target.drives;
        let status = usb_status(setup.reader_dir.as_deref(), drives, self.ui.target.present);
        let note = div()
            .mt(px(18.))
            .text_size(px(11.89))
            .line_height(px(17.24))
            .text_color(rgb(MUTED));
        match status {
            UsbStatus::Found(i) => {
                let d = &drives[i];
                let name = if d.name.trim().is_empty() {
                    "your reader"
                } else {
                    &d.name
                };
                let free = wording::human_bytes(d.available_bytes);
                let line = format!("✓ Found {name} ({free} free). It is selected for this export.");
                body.child(note.text_color(rgb(0x7fd18b)).child(line))
            }
            UsbStatus::Gone => body.child(note.text_color(rgb(0xf08585)).child(GONE)),
            UsbStatus::Looking => body.child(note.child(USB_WAIT)),
            UsbStatus::Elsewhere => body,
        }
    }

    fn wifi_destination(&self, cx: &Context<Self>) -> Div {
        let url = self.wifi.read(cx).value().trim().to_owned();
        let disabled = self.busy || url.is_empty();
        let testing = self.busy && self.status == "Looking…";
        col()
            .gap_0()
            .flex_none()
            .child(caption("Reader address").mt_0().mb(px(4.)))
            .child(
                row()
                    .gap(px(10.))
                    .child(field("wifi-address", &self.wifi).flex_1().min_w_0())
                    .child(
                        button(
                            cx,
                            if testing { "Looking…" } else { "Test" },
                            false,
                            move |s, cx| {
                                if !disabled {
                                    s.save_reader_target(cx);
                                    s.send(Command::CheckWifi(url.clone()), "Looking…");
                                }
                            },
                        )
                        .debug_selector(move || {
                            if disabled {
                                "wifi-test-disabled".into()
                            } else {
                                "wifi-test".into()
                            }
                        })
                        .text_size(px(13.05))
                        .font_weight(FontWeight::MEDIUM)
                        .disabled_on(disabled, DARK),
                    ),
            )
            .child(
                div()
                    .relative()
                    .mt(px(18.))
                    .text_color(rgb(0xe3b341))
                    .text_size(px(11.89))
                    .line_height(px(17.24))
                    .child(div().absolute().left_0().top(px(1.)).child(icon(
                        "triangle-alert",
                        0xe3b341,
                        14.,
                    )))
                    // Reserve space for the inline glyph on the first line only.
                    .child(format!("\u{2003}\u{2002}{WIFI_NOTE}")),
            )
    }

    pub(super) fn destination_picker(&self, width: f32, cx: &Context<Self>) -> Div {
        let setup = self.settings.reader_setup();
        let chosen = self.ui.destination;
        let default = if setup.usb { Usb } else { WiFi };
        let mut body = col().gap_0().flex_none().child(caption("Send to")).child(
            stack()
                .child(option(
                    cx,
                    "Folder on this computer",
                    "Folder on this computer",
                    "folder-open",
                    chosen.is_none(),
                    |s, cx| {
                        s.save_reader_target(cx);
                        s.ui.destination = None;
                    },
                ))
                .when(setup.usb || setup.wifi, |el| {
                    el.child(option(
                        cx,
                        "On my reader",
                        "On my reader",
                        "hard-drive",
                        chosen.is_some(),
                        move |s, _| {
                            if s.ui.destination.is_none() {
                                s.ui.destination = Some(default)
                            }
                        },
                    ))
                }),
        );
        let Some(via) = chosen else {
            return body.child(
                folder_path(self.output_path().display().to_string())
                    .mt(px(10.))
                    .child(
                        button(cx, "Choose folder…", false, |s, cx| {
                            s.pick_storage(true, cx)
                        })
                        .debug_selector(|| "choose-export-folder".into())
                        .h(px(34.))
                        .text_size(px(13.05))
                        .font_weight(FontWeight::MEDIUM),
                    ),
            );
        };
        let mut transfer = col().gap(px(10.)).flex_none().mt(px(10.));
        transfer = if setup.usb && setup.wifi {
            transfer.child(
                segments()
                    .child(
                        segment(cx, "send-via-usb", via == Usb, |s, cx| {
                            s.save_reader_target(cx);
                            s.ui.destination = Some(Usb)
                        })
                        .child("USB")
                        .child(field_help("USB", USB_HELP).ml(px(6.))),
                    )
                    .child(
                        segment(cx, "send-via-wifi", via == WiFi, |s, cx| {
                            s.save_reader_target(cx);
                            s.ui.destination = Some(WiFi)
                        })
                        .child("Wi-Fi")
                        .child(field_help("Wi-Fi", WIFI_HELP).ml(px(6.))),
                    ),
            )
        } else {
            let (label, help) = if via == Usb {
                ("USB", USB_HELP)
            } else {
                ("Wi-Fi", WIFI_HELP)
            };
            transfer.child(
                row()
                    .gap(px(6.))
                    .child(caption(label).mt_0().mb_0())
                    .child(field_help(label, help)),
            )
        };
        transfer = transfer.child(if via == Usb {
            self.usb_destination(&setup, width, cx)
        } else {
            self.wifi_destination(cx)
        });
        if let Some(input) = self.ui.target.folder.as_ref() {
            transfer = transfer.child(
                col()
                    .gap(px(4.))
                    .child(caption("Folder on the reader").mt_0().mb_0())
                    .child(field("reader-folder", input)),
            );
        }
        body = body.child(transfer);
        body
    }
}

fn field(id: &'static str, input: &Entity<InputState>) -> Div {
    div()
        .debug_selector(move || id.into())
        .h(px(38.))
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(DARK))
        .rounded(px(8.))
        .px_1()
        .child(Input::new(input).appearance(false).text_color(rgb(INK)))
}

fn folder_path(path: String) -> Div {
    row()
        .gap(px(10.))
        .pl(px(12.))
        .pr(px(8.))
        .py(px(8.))
        .h(px(52.))
        .rounded(px(10.))
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(LINE))
        .flex_none()
        .child(
            div()
                .id("target-path")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.76))
                .child(path.clone())
                .tooltip(move |w, cx| {
                    gpui_component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                }),
        )
}
