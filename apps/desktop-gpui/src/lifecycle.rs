//! Window close handling lives on the UI thread. The worker owns all writes
//! and joins after the final window has released its work.
use super::*;
use scene::*;

pub struct ClosePrompt {
    warning: &'static str,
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

    pub fn close_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.close_prompt.as_ref()?;
        let control = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .rounded_full()
                .bg(rgb(THIRD))
                .hover(|el| el.bg(rgb(0x52413a)))
                .px(px(18.))
                .h(px(38.))
                .text_size(px(13.775))
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let actions = modal_actions()
            .child(
                control("keep-working", "Keep working")
                    .on_click(cx.listener(|s, _, window, cx| s.keep_working(window, cx))),
            )
            .child(
                control("quit-anyway", "Quit anyway")
                    .text_color(rgb(0xf08585))
                    .on_click(cx.listener(|s, _, window, _| {
                        s.prepare_close();
                        window.remove_window();
                    })),
            );
        Some(
            self.confirmation("Quit while work is running?", dialog.warning, actions)
                .track_focus(&dialog.focus)
                .capture_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        s.keep_working(window, cx);
                    }
                    cx.stop_propagation();
                })),
        )
    }
}
