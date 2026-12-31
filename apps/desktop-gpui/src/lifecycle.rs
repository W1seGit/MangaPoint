//! Window close handling lives on the UI thread. The worker owns all writes
//! and joins after the final window has released its work.
use super::*;
use scene::*;

pub struct ClosePrompt {
    warning: &'static str,
    opened: Instant,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
}

impl Point {
    pub fn handle_window_close(window: &Window, cx: &Context<Self>) {
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |s, cx| {
                let download = s.queue.running().is_some() || s.downloading;
                let export = s.delivery.running();
                let importing = s.review.writing();
                if let Some(warning) = busy_rules::quit_warning(download, export, importing) {
                    let dialog = s.close_prompt.get_or_insert_with(|| ClosePrompt {
                        warning,
                        opened: Instant::now(),
                        focus: cx.focus_handle(),
                        previous: window.focused(cx),
                    });
                    dialog.warning = warning;
                    window.focus(&dialog.focus, cx);
                    cx.notify();
                    return false;
                }
                s.prepare_close();
                true
            })
            .unwrap_or(true)
        })
    }

    pub fn prepare_close(&mut self) {
        self.flush_reader();
        if let Some(flag) = &self.delivery.flag {
            flag.cancel();
            flag.resume();
        }
        self.flag.cancel();
        self.flag.resume();
    }

    fn keep_working(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.close_prompt.take()
            && let Some(previous) = dialog.previous
        {
            window.focus(&previous, cx);
        }
        cx.notify();
    }

    pub fn close_dialog(&self, window: &mut Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.close_prompt.as_ref()?;
        let progress = if self.settings.animations == library::Animations::Clean {
            let t = dialog.opened.elapsed().as_secs_f32() / 0.26;
            if t < 1. {
                window.request_animation_frame();
            }
            ease(t, [0.2, 0.9, 0.3, 1.])
        } else {
            1.
        };
        let actions = row()
            .justify_end()
            .gap(px(10.))
            .mt(px(18.))
            .child(
                div()
                    .id("keep-working")
                    .debug_selector(|| "keep-working".into())
                    .cursor_pointer()
                    .px_4()
                    .h(px(38.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .hover(|b| b.bg(rgb(THIRD)))
                    .child("Keep working")
                    .on_click(cx.listener(|s, _, window, cx| s.keep_working(window, cx))),
            )
            .child(
                div()
                    .id("quit-anyway")
                    .debug_selector(|| "quit-anyway".into())
                    .cursor_pointer()
                    .px_4()
                    .h(px(38.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .text_color(rgb(0xf07878))
                    .bg(rgb(THIRD))
                    .hover(|b| b.bg(rgb(0x603831)))
                    .child("Quit anyway")
                    .on_click(cx.listener(|s, _, window, _| {
                        s.prepare_close();
                        window.remove_window();
                    })),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x100d0bc7))
                .opacity(progress)
                .font_family("Inter")
                .text_size(px(14.5))
                .text_color(rgb(INK))
                .track_focus(&dialog.focus)
                .capture_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        s.keep_working(window, cx);
                    }
                    cx.stop_propagation();
                }))
                .child(
                    col()
                        .relative()
                        .top(px(10. * (1. - progress)))
                        .w(px(460.))
                        .gap_0()
                        .p_6()
                        .rounded(px(25.))
                        .bg(rgb(SUB))
                        .child(
                            div()
                                .mb(px(10.))
                                .font_family(PIXEL)
                                .text_size(px(20.3))
                                .text_color(white())
                                .child("Quit while work is running?"),
                        )
                        .child(div().line_height(px(21.)).child(dialog.warning))
                        .child(actions),
                ),
        )
    }
}
