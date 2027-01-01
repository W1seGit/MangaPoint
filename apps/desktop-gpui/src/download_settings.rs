//! Settings rows for downloads and the local catalog runtime.
use super::*;
use catalog::browser;

impl Point {
    pub(crate) fn browser_confirmation(&self, cx: &Context<Self>) -> Div {
        let enabled = self.settings.browser_support;
        let (title, message, cancel, confirm, tone) = if enabled {
            (
                "Remove browser support?",
                browser::REMOVE_WARNING,
                "Keep it",
                "Remove it",
                Tone::Danger,
            )
        } else {
            (
                "Turn on browser support?",
                browser::ENABLE_PROMPT,
                "Not now",
                "Turn on",
                Tone::Primary,
            )
        };
        let actions = modal_actions()
            .child(modal_button(
                cx,
                "browser-cancel",
                cancel,
                Tone::Normal,
                |s, _| s.manager.close(),
            ))
            .child(modal_button(
                cx,
                "browser-confirm",
                confirm,
                tone,
                move |s, _| {
                    if s.busy || matches!(s.boot, BootState::Starting { .. }) {
                        return;
                    }
                    s.preferences.browser_size = None;
                    s.preferences.measuring = None;
                    s.settings.browser_support = !enabled;
                    s.save_settings();
                    s.enable_source_browser();
                    s.refresh_search_sources();
                },
            ));
        self.confirmation(cx, title, message, actions)
    }

    fn step_limit(&mut self, i: usize, delta: f32) {
        let d = &mut self.settings.download;
        let (field, max) = if i == 0 {
            (&mut d.custom_chapters, DownloadLimits::MAX_CHAPTERS)
        } else {
            (&mut d.custom_pages, DownloadLimits::MAX_PAGES)
        };
        *field = field.saturating_add_signed(delta as i8).clamp(1, max);
        self.preferences.refresh_limits[i] = true;
        self.save_settings();
    }

    fn limit_field(&self, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let name = if i == 0 {
            "limit-chapters"
        } else {
            "limit-pages"
        };
        row()
            .id(name)
            .debug_selector(move || format!("limit-{i}"))
            .w_full()
            .h(px(35.))
            .gap(px(5.))
            .px(px(14.))
            .rounded(px(13.))
            .bg(rgb(SUB))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.limits[i])
                        .appearance(false)
                        .px_0()
                        .text_size(px(14.5))
                        .text_color(rgb(INK))
                        .h(px(30.))
                        .relative()
                        .top(px(-1.)),
                ),
            )
            .child(stepper(cx, name, move |s, delta, _| s.step_limit(i, delta)).h(px(22.)))
            .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                let d = match e.keystroke.key.as_str() {
                    "up" => 1.,
                    "down" => -1.,
                    _ => return,
                };
                s.step_limit(i, d);
                cx.stop_propagation();
                cx.notify()
            }))
    }

    fn browser_setting(&self, cx: &Context<Self>) -> Div {
        let enabled = self.settings.browser_support;
        if !browser::supported() {
            return settings_row(
                "Browser support",
                Some("Not available on macOS."),
                None,
                div(),
            );
        }
        let starting = matches!(self.boot, BootState::Starting { .. });
        let (label, tip) = if enabled {
            let size = self.preferences.browser_size.map_or_else(
                || "On.".to_owned(),
                |bytes| format!("On, using {} of disk space.", wording::human_bytes(bytes)),
            );
            ("Remove…", size)
        } else {
            ("Turn on…","A few sources need a real web browser. Turning this on downloads about 270 MB, once.".to_owned())
        };
        let control = modal_button(
            cx,
            "browser-support",
            label,
            if enabled { Tone::Danger } else { Tone::Normal },
            |s, _| {
                if !matches!(s.boot, BootState::Starting { .. }) {
                    s.ask_browser()
                }
            },
        )
        .disabled_on(starting, BG);
        settings_row("Browser support", Some(&tip), None, control)
    }

    fn speed_settings(&self, cx: &Context<Self>) -> Div {
        use DownloadSpeed::*;
        let d = &self.settings.download;
        let speeds = choices().children(
            [
                (Gentle, "speed-Gentle", "Gentle"),
                (Normal, "speed-Normal", "Normal"),
                (Fast, "speed-Fast", "Fast"),
                (Ultra, "speed-Ultra", "Ultra"),
                (Custom, "speed-Advanced", "Advanced"),
            ]
            .into_iter()
            .map(|(value, id, label)| {
                option(cx, id, label, d.speed == value, move |s| {
                    s.settings.download.speed = value
                })
            }),
        );
        let limits = d.limits();
        let note = match d.speed {
            Gentle => "Slow and careful.",
            Normal => "A good balance.",
            Fast => "Quick; some sources may refuse requests.",
            Ultra => "The fastest, and the recommended one.",
            Custom => "Your own numbers.",
        };
        let chapters = wording::plural(limits.chapters, "chapter");
        let pages = limits.pages;
        let speed_help = format!(
            "{note} Right now: {chapters} at a time, {pages} pages in flight. If a source starts refusing requests, MangaPoint slows down by itself and speeds up again later."
        );
        let controls = col()
            .gap_0()
            .child(group("Speed", true))
            .child(settings_row(
                "Download speed",
                Some(&speed_help),
                None,
                speeds,
            ));
        if d.speed != Custom {
            return controls;
        }
        let chapters = format!("1 to {}", DownloadLimits::MAX_CHAPTERS);
        let pages = format!(
            "1 to {}. Past about 50 made no difference in tests.",
            DownloadLimits::MAX_PAGES
        );
        let warning = row()
            .debug_selector(|| "speed-warning".into())
            .mt(px(10.))
            .h(px(38.))
            .gap(px(10.))
            .px(px(14.))
            .bg(rgb(0x30291b))
            .border_1()
            .border_color(rgb(0x85631a))
            .rounded(px(13.))
            .text_size(px(12.47))
            .line_height(px(16.))
            .child(icon("triangle-alert", INK, 16.))
            .child("High numbers can get your address blocked by a source.");
        controls
            .child(settings_row(
                "Chapters at a time",
                Some(&chapters),
                None,
                self.limit_field(0, cx),
            ))
            .child(settings_row(
                "Pages in flight",
                Some(&pages),
                None,
                self.limit_field(1, cx),
            ))
            .child(warning)
    }

    pub(super) fn download_settings(&self, cx: &Context<Self>) -> Div {
        let d = &self.settings.download;
        let quality = choices().children(
            [
                (PageQuality::Ultra, "quality-Ultra save", "Ultra save"),
                (PageQuality::Save, "quality-Save", "Save"),
                (PageQuality::Full, "quality-Full", "Full"),
            ]
            .into_iter()
            .map(|(q, id, label)| {
                option(cx, id, label, self.settings.page_quality == q, move |s| {
                    s.settings.page_quality = q
                })
            }),
        );
        let quality_help = match self.settings.page_quality {
            PageQuality::Ultra => {
                "As small as still reads well on an e-ink screen, about a tenth of the full size. Best for small readers. Applies to new downloads."
            }
            PageQuality::Save => {
                "Tall pages are shrunk to twice your reader's screen, which loses nothing you can see. Applies to new downloads."
            }
            PageQuality::Full => "Pages are kept exactly as downloaded. Uses the most space.",
        };
        let spread = toggle(cx, "spread-sources", d.spread_sources, |s, v| {
            s.settings.download.spread_sources = v
        });
        let race = toggle(cx, "race-sources", d.race_sources, |s, v| {
            s.settings.download.race_sources = v
        });
        let finish = toggle(cx, "notifications", self.settings.notifications, |s, v| {
            s.settings.notifications = v
        });
        let color = toggle(
            cx,
            "keep-color",
            self.settings.keeps_color_in_downloads(),
            |s, v| s.settings.download.keep_color = v,
        );
        let spread_help = "Different chapters come from different sources at once, which adds their speeds together. Can mix translations within one series; leave it off for a consistent read.";
        let race_help = "Asks every source for each chapter and keeps the first to finish. Fastest, but sends the most requests. Can mix translations within one series.";
        let notify_help = "A notification from your system when a download or an export is done, or could not be finished.";
        let color_help = "Saves shrunk pages in color instead of gray, so a color reader can show them in color. Pages are bigger, and only new downloads change: a page already saved gray cannot get its color back. Always on while a color reader is selected. Has no effect with Full, which keeps pages as downloaded.";
        let chapters = self.db.series.iter().map(|s| s.chapters.len()).sum();
        let total = format!(
            "{} series, {}, {}",
            self.db.series.len(),
            wording::plural(chapters, "chapter"),
            wording::human_bytes(self.db.total_bytes())
        );
        let open = settings_action(
            cx,
            "settings-library",
            "book-open",
            "Open Library",
            |s, _| s.go(Library),
        );
        self.speed_settings(cx)
            .child(group("Mixing sources", false))
            .child(settings_row(
                "Share chapters between sources",
                Some(spread_help),
                None,
                spread.aria_label("Share chapters between sources"),
            ))
            .child(settings_row(
                "Race every source",
                Some(race_help),
                None,
                race.aria_label("Race every source"),
            ))
            .child(group("Notifications", false))
            .child(settings_row(
                "Tell me when something finishes",
                Some(notify_help),
                None,
                finish.aria_label("Tell me when something finishes"),
            ))
            .child(group("Saved pages", false))
            .child(settings_row(
                "Page quality",
                Some(quality_help),
                None,
                quality,
            ))
            .child(settings_row(
                "Keep colors (uses more space)",
                Some(color_help),
                None,
                color.aria_label("Keep colors (uses more space)"),
            ))
            .child(group("Browser", false))
            .child(self.browser_setting(cx))
            .child(group("Library", false))
            .child(settings_row("Your library", None, Some(total), open))
    }
}
