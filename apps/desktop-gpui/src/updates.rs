//! Version checks and the desktop release offer. HTTP, streaming and checksum
//! verification run on the catalog runtime without blocking its command loop.
use super::*;
use illustrations::icon;
use mangapoint_desktop_core::updates::{
    self as releases, Applied, Apply, Update, UpdateState, VERSION,
};
use scene::*;
use std::time::Duration;

pub enum Job {
    Check,
    Download(Update),
}

pub enum Message {
    Checked(Result<Option<Update>, String>),
    Progress(f32),
    Finished(Result<Applied, String>),
}

impl Job {
    pub async fn run(self, paths: library::AppPaths, events: Sender<Event>) {
        let report = |message| {
            let _ = events.try_send(Event::Update(message));
        };
        match self {
            Self::Check => report(Message::Checked(releases::check().await)),
            Self::Download(update) => {
                let mut last = 0.;
                let downloaded = releases::download(&paths, &update, |f| {
                    if f - last >= 0.01 || f >= 1. {
                        last = f;
                        report(Message::Progress(f));
                    }
                })
                .await;
                report(Message::Finished(
                    downloaded.and_then(|path| releases::apply(&update, &path)),
                ));
            }
        }
    }
}

#[derive(Default)]
pub struct State {
    pub port: Option<u16>,
    status: Option<UpdateState>,
    checking: bool,
    deferred: Option<Task<()>>,
    offer: Option<Offer>,
}

enum Phase {
    Idle,
    Downloading(f32),
    Replacing,
    Handed {
        path: PathBuf,
        command: Option<String>,
    },
    Failed(String),
}

struct Offer {
    update: Update,
    phase: Phase,
    skip: bool,
    opened: Instant,
}

impl Offer {
    fn working(&self) -> bool {
        matches!(self.phase, Phase::Downloading(_) | Phase::Replacing)
    }
}

impl Point {
    pub fn schedule_update_check(cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = view.update(cx, |s, _| {
                let options = &s.settings;
                if options.setup_step == library::SetupStep::Done
                    && releases::check_due(
                        options.update_check,
                        options.update_last_check,
                        service::now(),
                    )
                    && s.updates.status.is_none()
                    && !s.update_open()
                {
                    s.check_update(false);
                }
            });
        })
        .detach();
    }

    fn check_update(&mut self, manual: bool) {
        if manual {
            self.updates.deferred = None;
            self.updates.status = Some(UpdateState::Checking);
        }
        // A manual check can join a startup request, including one in flight.
        if !self.updates.checking {
            self.updates.checking = self
                .tx
                .try_send((Command::Update(Job::Check), CancelFlag::new()))
                .is_ok();
            if !self.updates.checking && manual {
                self.updates.status = Some(UpdateState::Failed(
                    "The background service has stopped.".into(),
                ));
            }
        }
    }

    fn offer_update(&mut self, update: Update) {
        self.updates.offer = Some(Offer {
            update,
            phase: Phase::Idle,
            skip: false,
            opened: Instant::now(),
        });
    }

    fn may_offer_update(&self) -> bool {
        self.settings.setup_step == library::SetupStep::Done
            && !self.downloading
            && self.queue.running().is_none()
            && !self.delivery.running()
            && !self.review.writing()
            && self.close_prompt.is_none()
            && !self.update_open()
    }

    fn automatic_offer(&mut self, update: Update, cx: &mut Context<Self>) {
        if !self.settings.update_check
            || !releases::offer_unasked(&update.version, &self.settings.update_skipped)
        {
            return;
        }
        if self.may_offer_update() {
            self.offer_update(update);
            return;
        }
        self.updates.deferred = Some(cx.spawn(async move |view, cx| {
            for _ in 1..40 {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if view
                    .update(cx, |s, cx| {
                        if !s.settings.update_check
                            || !releases::offer_unasked(&update.version, &s.settings.update_skipped)
                        {
                            return true;
                        }
                        if !s.may_offer_update() {
                            return false;
                        }
                        s.offer_update(update.clone());
                        cx.notify();
                        true
                    })
                    .unwrap_or(true)
                {
                    break;
                }
            }
        }));
    }

    pub fn update_message(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Checked(result) => {
                self.updates.checking = false;
                if matches!(self.updates.status, Some(UpdateState::Checking)) {
                    self.updates.status = Some(match result {
                        Ok(Some(found)) => {
                            let version = found.version.clone();
                            self.offer_update(found);
                            UpdateState::Available { version }
                        }
                        Ok(None) => UpdateState::UpToDate,
                        Err(why) => UpdateState::Failed(why),
                    });
                } else if let Ok(found) = result {
                    self.settings.update_last_check = service::now();
                    self.save_settings();
                    if let Some(found) = found {
                        self.automatic_offer(found, cx);
                    }
                }
            }
            Message::Progress(fraction) => {
                if let Some(Offer {
                    phase: Phase::Downloading(f),
                    ..
                }) = &mut self.updates.offer
                {
                    *f = fraction;
                }
            }
            Message::Finished(result) => {
                let Some(offer) = &mut self.updates.offer else {
                    return;
                };
                if !matches!(offer.phase, Phase::Downloading(_)) {
                    return;
                }
                match result {
                    Ok(Applied::Replacing) => {
                        offer.phase = Phase::Replacing;
                        self.prepare_close();
                        // Normal GPUI shutdown drains pending writes and stops
                        // the supervised catalog before returning to the installer.
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(300))
                                .await;
                            cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }
                    Ok(Applied::Handed { path, command }) => {
                        offer.phase = Phase::Handed { path, command }
                    }
                    Err(why) => offer.phase = Phase::Failed(why),
                }
            }
        }
    }

    fn start_update(&mut self, cx: &mut Context<Self>) {
        let Some(offer) = &mut self.updates.offer else {
            return;
        };
        if offer.working() {
            return;
        }
        if offer.update.apply == Apply::Page {
            cx.open_url(&offer.update.page);
            return;
        }
        offer.skip = false;
        offer.phase = if self
            .tx
            .try_send((
                Command::Update(Job::Download(offer.update.clone())),
                CancelFlag::new(),
            ))
            .is_ok()
        {
            Phase::Downloading(0.)
        } else {
            Phase::Failed("The background service has stopped.".into())
        };
    }

    pub fn update_open(&self) -> bool {
        self.updates.offer.is_some()
    }
    pub fn dismiss_update(&mut self) {
        if self.updates.offer.as_ref().is_some_and(Offer::working) {
            return;
        }
        if let Some(offer) = self.updates.offer.take()
            && offer.skip
        {
            self.settings.update_skipped = offer.update.version;
            self.save_settings();
        }
    }
}

fn action(
    cx: &Context<Point>,
    id: &'static str,
    glyph: &'static str,
    title: &'static str,
    primary: bool,
    run: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    button_base(cx, id, primary, run)
        .debug_selector(move || id.into())
        .gap(px(8.))
        .h(px(38.))
        .px(px(18.))
        .text_size(px(13.775))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .child(icon(glyph, if primary { DARK } else { INK }, 15.))
        .child(title)
}

impl Point {
    pub fn about_view(&self, cx: &Context<Self>) -> Div {
        use preferences::settings_row;
        let status = self.updates.status.as_ref().unwrap_or(&UpdateState::Idle);
        let note = match status {
            UpdateState::Idle => format!("MangaPoint {VERSION}"),
            UpdateState::Checking => format!("MangaPoint {VERSION}. Looking for a newer version…"),
            UpdateState::UpToDate => format!("MangaPoint {VERSION}. This is the newest version."),
            UpdateState::Available { version } => {
                format!("MangaPoint {VERSION}. Version {version} is out.")
            }
            UpdateState::Failed(why) => format!("MangaPoint {VERSION}. {why}"),
        };
        let check = action(
            cx,
            "check-updates",
            "refresh-cw",
            "Check for updates",
            false,
            |s, _| s.check_update(true),
        )
        .when(matches!(status, UpdateState::Checking), |b| {
            b.opacity(0.45).cursor_default()
        });
        let auto = preferences::switch(
            cx,
            "automatic-updates",
            self.settings.update_check,
            |s, on| {
                s.settings.update_check = on;
                if !on {
                    s.updates.deferred = None;
                }
                s.save_settings();
            },
        );
        let engine = format!("Suwayomi {}", catalog::release::VERSION_TAG);
        let engine = self.updates.port.map_or_else(
            || engine.clone(),
            |port| format!("{engine}, running on this computer only (port {port})."),
        );
        let data = action(
            cx,
            "settings-data",
            "folder-open",
            "Open folder",
            false,
            |_, cx| {
                cx.open_with_system(service::paths().root());
            },
        );
        let tip = "Once a day, MangaPoint asks GitHub whether a newer version is out, and offers it. Nothing else is sent. You can always check by hand above.";
        let path = service::paths().root().display().to_string();
        col()
            .gap_0()
            .child(settings_row("Version", None, Some(note), check))
            .child(settings_row(
                "Check when MangaPoint starts",
                Some(tip),
                None,
                auto,
            ))
            .child(settings_row("Catalog engine", None, Some(engine), div()))
            .child(settings_row("Your data", None, Some(path), data))
    }
}

const MUTED: u32 = 0x817f7f;

impl Point {
    fn update_actions(&self, offer: &Offer, cx: &Context<Self>) -> Div {
        let actions = modal_actions().debug_selector(|| "update-actions".into());
        let close = |s: &mut Point, _: &mut Context<Point>| s.dismiss_update();
        match &offer.phase {
            Phase::Handed { .. } => actions.child(modal_button(
                cx,
                "update-done",
                "Done",
                Tone::Primary,
                close,
            )),
            Phase::Failed(_) => actions
                .child(modal_button(
                    cx,
                    "update-close",
                    "Close",
                    Tone::Normal,
                    close,
                ))
                .when(offer.update.apply != Apply::Page, |el| {
                    el.child(modal_button(
                        cx,
                        "update-open",
                        "Open the download page",
                        Tone::Normal,
                        |s, cx| {
                            if let Some(offer) = &s.updates.offer {
                                cx.open_url(&offer.update.page)
                            }
                        },
                    ))
                })
                .child(modal_button(
                    cx,
                    "update-retry",
                    "Try again",
                    Tone::Primary,
                    Self::start_update,
                )),
            _ => {
                let (title, glyph) = match offer.update.apply {
                    Apply::Page => ("Open the download page", "download"),
                    Apply::Replace => ("Update and restart", "refresh-cw"),
                    _ => ("Download update", "download"),
                };
                actions
                    .child(modal_button(
                        cx,
                        "update-later",
                        "Later",
                        Tone::Normal,
                        close,
                    ))
                    .child(action(
                        cx,
                        "update-start",
                        glyph,
                        title,
                        true,
                        Self::start_update,
                    ))
                    .when(offer.working(), |e| e.opacity(0.45))
            }
        }
    }

    fn update_status(&self, offer: &Offer, cx: &Context<Self>) -> Div {
        let group = col().gap(px(10.)).line_height(px(18.)).text_size(px(12.47));
        let muted = || div().text_color(rgb(MUTED));
        match &offer.phase {
            Phase::Idle => row()
                .gap(px(8.))
                .child(preferences::switch(
                    cx,
                    "update-skip",
                    offer.skip,
                    |s, skip| {
                        if let Some(offer) = s.updates.offer.as_mut() {
                            offer.skip = skip;
                        }
                    },
                ))
                .child("Skip this version"),
            Phase::Downloading(fraction) => {
                let percent = (fraction * 100.) as u32;
                group
                    .child(
                        muted().child(format!("Downloading and checking the update… {percent}%")),
                    )
                    .child(tasks::meter(*fraction))
            }
            Phase::Replacing => {
                let message = "Installing. MangaPoint will close and open again by itself.";
                group.child(muted().child(message)).child(tasks::meter(1.))
            }
            Phase::Failed(why) => group
                .debug_selector(|| "update-failed".into())
                .text_color(rgb(0xf08585))
                .child(why.clone()),
            Phase::Handed { path, command } => {
                let mut done = group
                    .debug_selector(|| "update-saved".into())
                    .child("The update is downloaded and checked.");
                if let Some(cmd) = command {
                    let code = div()
                        .bg(rgb(SUB))
                        .border_1()
                        .border_color(rgb(THIRD))
                        .rounded(px(8.))
                        .py(px(8.))
                        .px(px(10.))
                        .child(cmd.clone());
                    done = done.child(muted().child("Install it with:")).child(code);
                } else {
                    let instructions = "Finish installing it from the window that opened, then start MangaPoint again.";
                    done = done.child(muted().child(instructions));
                }
                done.child(muted().child(path.display().to_string()))
            }
        }
    }

    pub fn update_dialog(&self, window: &mut Window, cx: &Context<Self>) -> Option<Div> {
        let offer = self.updates.offer.as_ref()?;
        let ms = if self.settings.animations == library::Animations::Clean {
            window.request_animation_frame();
            offer.opened.elapsed().as_millis() as u64
        } else {
            0
        };
        let mut body = col()
            .gap_0()
            .on_mouse_down_out(cx.listener(|s, _: &MouseDownEvent, _, cx| {
                if s.close_prompt.is_none() && s.delivery.changed.is_none() {
                    s.dismiss_update();
                    cx.notify();
                }
            }))
            .child(
                row()
                    .mt(px(-4.))
                    .mb(px(16.))
                    .justify_center()
                    .debug_selector(|| "update-offer".into())
                    .child(illustrations::parcel(ms)),
            )
            .child(
                dialogs::modal_title(format!("MangaPoint {} is out", offer.update.version))
                    .text_center(),
            )
            .child(
                div()
                    .text_center()
                    .line_height(px(15.))
                    .text_size(px(12.47))
                    .text_color(rgb(MUTED))
                    .mb(px(10.))
                    .child(format!("You have {VERSION}.")),
            );
        if !offer.update.summary.is_empty() {
            body = body.child(
                col()
                    .gap(px(5.))
                    .mt(px(4.))
                    .mb(px(12.))
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .children(offer.update.summary.iter().map(|note| {
                        row()
                            .items_start()
                            .pl(px(3.))
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_none()
                                    .mt(px(6.))
                                    .size(px(5.))
                                    .rounded_full()
                                    .bg(rgb(MUTED)),
                            )
                            .child(div().flex_1().min_w_0().child(note.clone()))
                    })),
            );
        }
        body = body
            .child(self.update_status(offer, cx))
            .child(self.update_actions(offer, cx));
        Some(self.modal(500., body))
    }
}
