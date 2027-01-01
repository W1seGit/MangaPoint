//! Window close handling lives on the UI thread. The worker owns all writes
//! and joins after the final window has released its work.
use super::*;
use scene::*;

pub struct ClosePrompt {
    warning: &'static str,
}

impl Point {
    pub fn handle_window_close(window: &Window, cx: &Context<Self>) {
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |s, cx| {
                let download = s.queue.running().is_some() || s.downloading;
                let export = s.delivery.running();
                let importing = s.review.writing();
                if let Some(warning) = busy_rules::quit_warning(download, export, importing) {
                    s.close_prompt = Some(ClosePrompt { warning });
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

    pub fn close_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.close_prompt.as_ref()?;
        let actions = modal_actions()
            .child(modal_button(
                cx,
                "keep-working",
                "Keep working",
                Tone::Normal,
                |s, _| s.close_prompt = None,
            ))
            .child(
                modal_button(cx, "quit-anyway", "Quit anyway", Tone::Danger, |_, _| {})
                    .with_window(cx.listener(|s, _, window, _| {
                        s.prepare_close();
                        window.remove_window();
                    })),
            );
        Some(self.confirmation(cx, "Quit while work is running?", dialog.warning, actions))
    }
}
