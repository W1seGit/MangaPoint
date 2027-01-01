//! Native counterpart of crates/ui/css/shell.css. Keep hit areas fixed while
//! their contents move and keep one mask per figure for GPU scaling and tinting.
use super::*;
use scene::*;
use std::sync::OnceLock;

const POP: [f32; 4] = [0.34, 1.6, 0.64, 1.];
const FADE: [f32; 4] = [0.25, 0.1, 0.25, 1.];
const ITEMS: [(Page, &str); 5] = [
    (Search, "Search"),
    (Library, "Library"),
    (Export, "Export"),
    (Tasks, "Tasks"),
    (Settings, "Settings"),
];
pub fn owner(page: Page, origin: Page) -> Page {
    match page {
        Book | Chapters => origin,
        Sources => Settings,
        p => p,
    }
}
fn calm(page: Page) -> bool {
    matches!(page, Search | Library | Settings | Tasks | Sources)
}

#[derive(Default)]
struct Hover {
    from: f32,
    over: bool,
    changed: Option<Instant>,
}
impl Hover {
    fn value(&self) -> f32 {
        self.sample(0.18, FADE)
    }
    fn sample(&self, duration: f32, curve: [f32; 4]) -> f32 {
        let Some(at) = self.changed else { return 0. };
        self.from
            + (f32::from(self.over) - self.from)
                * ease(at.elapsed().as_secs_f32() / duration, curve)
    }
    fn set(&mut self, over: bool) {
        if self.over != over {
            self.from = self.value();
            self.over = over;
            self.changed = Some(Instant::now());
        }
    }
}
#[derive(Default)]
struct Fill {
    from: f32,
    target: f32,
    changed: Option<Instant>,
}
impl Fill {
    fn value(&self) -> f32 {
        self.changed.map_or(self.target, |at| {
            self.from + (self.target - self.from) * ease(at.elapsed().as_secs_f32() / 0.4, FADE)
        })
    }
    fn update(&mut self, target: f32) -> bool {
        if self.target != target {
            self.from = self.value();
            self.target = target;
            self.changed = Some(Instant::now());
        }
        self.changed
            .is_some_and(|t| t.elapsed().as_secs_f32() < 0.4)
    }
}
#[derive(Default)]
pub(super) struct Motion {
    badge: Option<Instant>,
    chip: Option<Instant>,
    actions: Option<(Page, Instant)>,
    fill: Fill,
    push: [Hover; 5],
    mounted: Option<Instant>,
    selected: Option<(Page, Instant)>,
    leaving: Option<(Page, Instant)>,
    hover: [Hover; 6],
    pressed: Option<usize>,
    pub results: Option<Instant>,
    cards: std::collections::HashMap<usize, Hover>,
}
impl Motion {
    pub fn change(&mut self, from: Page, to: Page) {
        self.leaving = None;
        self.cards.clear();
        if from != to {
            self.selected = Some((from, Instant::now()));
        }
        if to == Reader {
            self.hover = Default::default();
        }
        if from == Reader {
            self.mounted = None;
        }
        self.results = None;
        if to != Search {
            self.hover[5] = Hover::default();
        }
        self.pressed = None;
    }
    pub fn fly_out(&self) -> f32 {
        self.leaving
            .or_else(|| self.results.map(|t| (Search, t)))
            .map_or(0., |(_, at)| {
                ease(at.elapsed().as_secs_f32() / 0.8, [0.5, 0., 0.2, 1.])
            })
    }
    pub fn exit(&self) -> f32 {
        self.leaving
            .map_or(0., |(_, at)| ease(at.elapsed().as_secs_f32() / 0.32, FADE))
    }
}
// SVG overflow="visible" lets rounded stroke caps cross the original bounds.
// Rasterizers clip at the viewport, so give each figure a transparent gutter.
fn padded(svg: &str) -> String {
    let view = svg
        .split("viewBox=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let mut values = view.split_whitespace().map(|v| v.parse::<f32>().unwrap());
    let [x, y, w, h] = std::array::from_fn(|_| values.next().unwrap());
    let (x, y) = (x + w / 2. - 16., y + h / 2. - 16.);
    let paths = svg.split_once('>').unwrap().1;
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="{x} {y} 32 32" fill="none">{paths}"##)
      .replace("currentColor","#fff")
}
fn figure(i: usize) -> &'static str {
    macro_rules! asset {
        ($name:literal) => {
            include_str!(concat!("../../../crates/ui/assets/svg/", $name, ".svg"))
        };
    }
    let icons = [
        asset!("nav-search"),
        asset!("nav-library"),
        asset!("nav-export"),
        asset!("pulse"),
        asset!("gear"),
    ];
    static CACHE: [OnceLock<String>; 5] = [const { OnceLock::new() }; 5];
    CACHE[i].get_or_init(|| padded(icons[i]))
}
impl Point {
    pub fn pick(&mut self, target: Page) {
        if self.motion.leaving.is_some() || target == self.page {
            return;
        }
        if self.guard_editor(devices::Leave::Tab(target)) {
            return;
        }
        if self.settings.animations == library::Animations::Clean && calm(self.page) && calm(target)
        {
            self.motion.leaving = Some((target, Instant::now()));
        } else {
            self.open_tab(target)
        }
    }
    fn open_tab(&mut self, target: Page) {
        if target == Settings {
            self.ui.section = 0;
            self.ui.add_device = false;
        }
        if !self.finder.select_query
            && !matches!(self.page, Book | Chapters | Planner)
            && target == self.series.origin
            && let Some((page, _)) = self.series.workspace.as_ref()
        {
            self.go(*page);
            return;
        }
        self.go(target);
    }
    pub fn tick(&mut self, window: &mut Window) {
        let m = &mut self.motion;
        if let Some((target, at)) = m.leaving
            && at.elapsed().as_secs_f32() >= 0.34
        {
            self.open_tab(target);
        }
        if self.page == Reader {
            return;
        }
        let has_selection = match self.page {
            Book | Chapters => !self.picked.is_empty(),
            Library => self.shelf.selecting(),
            Planner => true,
            _ => false,
        };
        if !has_selection {
            self.motion.actions = None;
        } else if self
            .motion
            .actions
            .is_none_or(|(page, _)| page != self.page)
        {
            self.motion.actions = Some((self.page, Instant::now()));
        }
        let waiting = self.waiting_count();
        let m = &mut self.motion;
        let age = m
            .mounted
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let full = self.settings.animations == library::Animations::Clean;
        if waiting == 0 {
            m.badge = None;
        } else {
            m.badge.get_or_insert_with(Instant::now);
        }
        let progress = if self.delivery.current.is_some() {
            Some(&self.delivery.progress)
        } else {
            self.queue.running().map(|b| &b.progress)
        };
        let filling = if let Some(progress) =
            progress.filter(|_| self.page != Tasks && self.library_width >= 762.)
        {
            if m.chip.is_none() {
                m.chip = Some(Instant::now());
                m.fill = Fill {
                    target: progress.fraction(),
                    ..Default::default()
                };
            }
            m.fill.update(progress.fraction())
        } else {
            m.chip = None;
            false
        };
        let mut pressing = false;
        for (i, push) in m.push.iter_mut().enumerate() {
            push.set(m.pressed == Some(i));
            pressing |= push
                .changed
                .is_some_and(|t| t.elapsed().as_secs_f32() < 0.18);
        }
        m.cards.retain(|_, v| {
            v.over
                || v.changed
                    .is_some_and(|at| at.elapsed().as_secs_f32() < 0.51)
        });
        let moving = m.cards.values().any(|v| {
            v.changed
                .is_some_and(|at| at.elapsed().as_secs_f32() < 0.51)
        });
        if m.leaving.is_some()
            || (full
                && (moving
                    || m.actions
                        .is_some_and(|(_, at)| at.elapsed().as_secs_f32() < 0.3)
                    || pressing
                    || filling
                    || m.badge.is_some_and(|t| t.elapsed().as_secs_f32() < 0.3)
                    || m.chip.is_some_and(|t| t.elapsed().as_secs_f32() < 0.3)
                    || m.selected
                        .is_some_and(|(_, t)| t.elapsed().as_secs_f32() < 0.44)
                    || age < 0.66
                    || self.time()
                        < match self.page {
                            Search | Library | Export => 1.14,
                            Book | Chapters => 0.87,
                            Sources => 1.04,
                            Settings if self.ui.section == 1 => 1.04,
                            _ => 0.44,
                        }
                    || self
                        .motion
                        .results
                        .is_some_and(|at| at.elapsed().as_secs_f32() < 1.05)
                    || self
                        .motion
                        .hover
                        .iter()
                        .any(|v| v.changed.is_some_and(|at| at.elapsed().as_secs_f32() < 0.2))))
        {
            window.request_animation_frame();
        }
    }
    pub fn action_bar(&self, w: f32) -> Div {
        let p = if self.settings.animations == library::Animations::Clean {
            self.motion.actions.map_or(1., |(_, at)| {
                ease(at.elapsed().as_secs_f32() / 0.3, [0.34, 1.4, 0.64, 1.])
            })
        } else {
            1.
        };
        let offset = 40. * (p - 1.);
        let bar = row()
            .absolute()
            .occlude()
            .border_color(rgb(0x292929))
            .bg(rgb(DARK))
            .opacity(p.min(1.));
        if w <= 1100. {
            bar.bottom(px(88. + offset))
                .left(px(12.))
                .right(px(12.))
                .min_h(px(64.))
                .gap(px(8.))
                .pl(px(20.))
                .pr(px(10.))
                .py_2()
                .justify_between()
                .rounded(px(32.))
                .border_1()
        } else {
            bar.left_0()
                .bottom(px(offset))
                .max_w(px(w * 0.5 - 140.))
                .h(px(76.))
                .gap(px(14.))
                .pl(px(30.))
                .pr(px(34.))
                .border_r_1()
                .border_t_1()
                .rounded_tr(px(40.))
        }
    }
    pub fn card_hover(&self, i: usize) -> f32 {
        self.motion.cards.get(&i).map_or(0., |v| {
            if self.settings.animations == library::Animations::Clean {
                v.sample(0.12, FADE)
            } else {
                f32::from(v.over)
            }
        })
    }
    pub fn cover_zoom(&self, i: usize) -> f32 {
        if self.settings.animations != library::Animations::Clean {
            return 1.;
        }
        1. + 0.04
            * self
                .motion
                .cards
                .get(&i)
                .map_or(0., |v| v.sample(0.5, [0.2, 0.8, 0.2, 1.]))
    }
    pub fn card_motion(
        &self,
        index: usize,
        order: usize,
        el: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if self.settings.animations != library::Animations::Clean {
            return el.on_hover(cx.listener(move |s, over: &bool, _, cx| {
                s.motion.cards.entry(index).or_default().set(*over);
                cx.notify()
            }));
        }
        let search = self.page == Search;
        let t = if search {
            self.motion
                .results
                .map_or(self.time(), |at| at.elapsed().as_secs_f32())
        } else {
            self.time()
        };
        let p = ease(
            (t - 0.14 - 0.035 * order.min(15) as f32) / 0.36,
            [0.2, 0.8, 0.2, 1.],
        );
        let lift = if !search
            && self
                .db
                .series
                .get(index)
                .is_some_and(|b| self.shelf.menu_open(&b.id))
        {
            1.
        } else {
            self.motion
                .cards
                .get(&index)
                .map_or(0., |v| v.sample(0.32, [0.34, 1.45, 0.64, 1.]))
        };
        el.relative()
            .top(px((1. - p) * 12. - lift * if search { 6. } else { 7. }))
            .opacity(p)
            .when(lift > 0.1, |e| e.shadow_lg())
            .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                s.motion.cards.entry(index).or_default().set(*over);
                cx.notify()
            }))
    }
    pub fn hover_scale(&self, i: usize) -> f32 {
        if self.settings.animations == library::Animations::Clean {
            self.motion.hover[i].value()
        } else {
            f32::from(self.motion.hover[i].over)
        }
    }
    pub fn interactive(&self, el: Stateful<Div>, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        el.on_hover(cx.listener(move |s, over: &bool, _, cx| {
            s.motion.hover[i].set(*over);
            if !over && s.motion.pressed == Some(i) {
                s.motion.pressed = None;
            }
            cx.notify()
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, _, _, cx| {
                s.motion.pressed = Some(i);
                cx.notify()
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |s, _, _, cx| {
                s.motion.pressed = None;
                cx.notify()
            }),
        )
    }
    pub fn pressed(&self, i: usize) -> bool {
        self.motion.pressed == Some(i)
    }
    fn task_chip(&self, viewport: f32, cx: &Context<Self>) -> Option<Stateful<Div>> {
        // Reserve both groups of icons and the gap to the centre dock.
        let width = (viewport * 0.5 - 337.).min(220.);
        if self.page == Tasks || width < 80. {
            return None;
        }
        let (id, title, verb, progress, paused, done, total) =
            if let Some((id, title)) = &self.delivery.current {
                let p = &self.delivery.progress;
                (
                    id.clone(),
                    title,
                    if p.writing.is_some() {
                        "Writing"
                    } else {
                        "Exporting"
                    },
                    p,
                    !self.delivery.running(),
                    p.done(),
                    p.total(),
                )
            } else {
                let b = self.queue.running()?;
                (
                    b.series_id.clone(),
                    &b.title,
                    "Downloading",
                    &b.progress,
                    false,
                    b.chapters_done(),
                    b.chapter_count(),
                )
            };
        let verb = if paused { "Paused" } else { verb };
        let caption = if total == 0 || width < 145. {
            verb.to_owned()
        } else {
            format!("{verb} · {done} of {total}")
        };
        let animated = self.settings.animations == library::Animations::Clean;
        let entry = if animated {
            self.motion.chip.map_or(1., |t| {
                ease(t.elapsed().as_secs_f32() / 0.3, [0.34, 1.4, 0.64, 1.])
            })
        } else {
            1.
        };
        let fill = if animated {
            self.motion.fill.value()
        } else {
            progress.fraction()
        };
        let scale = 0.4 + 0.6 * entry;
        let content = col()
            .flex_1()
            .min_w_0()
            .gap(px(6. * scale))
            .child(
                col()
                    .gap_0()
                    .child(
                        div()
                            .text_size(px(13. * scale))
                            .line_height(px(16. * scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11. * scale))
                            .line_height(px(14. * scale))
                            .opacity(0.7)
                            .truncate()
                            .child(caption),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(3.))
                    .rounded_full()
                    .bg(rgba(0xffffff1f))
                    .child(
                        div()
                            .debug_selector(|| "task-fill".into())
                            .h_full()
                            .w(relative(fill))
                            .rounded_full()
                            .bg(rgb(INK))
                            .opacity(if paused { 0.5 } else { 1. }),
                    ),
            );
        Some(
            row()
                .id("running")
                .tab_index(0)
                .role(Role::Button)
                .focus_visible(button::focus_outline)
                .debug_selector(|| "task-chip".into())
                .cursor_pointer()
                .w(px(width))
                .h(px(50.))
                .justify_center()
                .opacity(entry.min(1.))
                .hover(|el| el.text_color(rgb(0xfff2ea)))
                .child(
                    row()
                        .w(px(width * scale))
                        .when(width >= 180., |r| {
                            let has_cover = self
                                .db
                                .find(&id)
                                .and_then(|b| b.info.as_ref())
                                .is_some_and(|i| i.has_cover);
                            r.child(
                                div()
                                    .w(px(30. * scale))
                                    .h(px(44. * scale))
                                    .rounded(px(6.))
                                    .bg(rgb(SUB))
                                    .overflow_hidden()
                                    .when(!has_cover, |v| {
                                        v.child(illustrations::placeholder().rounded(px(6.)))
                                    })
                                    .when(has_cover, |v| {
                                        v.child(
                                            img(service::files(&service::paths(), &self.settings)
                                                .cover_path(&id))
                                            .size_full()
                                            .object_fit(ObjectFit::Cover)
                                            .rounded(px(6.)),
                                        )
                                    }),
                            )
                        })
                        .child(content),
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.pick(Tasks);
                    cx.notify()
                })),
        )
    }
    pub fn dock(&self, w: f32, window: &Window, cx: &Context<Self>) -> Div {
        let full = self.settings.animations == library::Animations::Clean;
        let age = if full {
            self.motion
                .mounted
                .map_or(0., |at| at.elapsed().as_secs_f32())
        } else {
            2.
        };
        let (old, elapsed) = self.motion.selected.map_or((Search, age), |(p, at)| {
            (p, if full { at.elapsed().as_secs_f32() } else { 2. })
        });
        let mut root = div()
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .h(px(76.))
            .flex()
            .justify_center();
        for side in [false, true] {
            let entry = ease(
                (age - if side { 0.1 } else { 0. }) / 0.55,
                [0.2, 0.9, 0.25, 1.1],
            );
            let mut dock = row()
                .gap(px(18.))
                .bg(rgb(DARK))
                .border_color(rgb(0x292929))
                .border_t_1()
                .border_l_1()
                .rounded_tl(px(40.))
                .pl(px(if side { 34. } else { 30. }))
                .pr(px(30.))
                .pt(px(13.))
                .pb(px(12.))
                .h(px(76.))
                .opacity(entry.min(1.))
                .relative()
                .bottom(px((entry - 1.) * 80.));
            if side {
                dock = dock.absolute().right_0();
                dock = dock.children(self.task_chip(w, cx));
            } else {
                dock = dock.rounded_tr(px(40.)).border_r_1();
            }
            for (i, (page, name)) in ITEMS
                .into_iter()
                .enumerate()
                .filter(|(i, _)| (*i >= 3) == side)
            {
                let on = owner(self.page, self.series.origin) == page;
                let hover = if on { 0. } else { self.hover_scale(i) };
                let press = if on {
                    0.
                } else if full {
                    self.motion.push[i].value()
                } else {
                    f32::from(self.pressed(i))
                };
                let pop = if on { ease(elapsed / 0.4, POP) } else { 1. };
                let scale = 1. + 0.12 * hover * (1. - press) - 0.06 * press;
                let size = 32. * scale * (0.4 + 0.6 * pop);
                let fade = ease(elapsed / 0.3, FADE);
                let bg = if on {
                    if old == page { 1. } else { fade }
                } else if old == page {
                    1. - fade
                } else {
                    0.
                };
                let mut item = div()
                    .id(("dock", i))
                    .role(Role::Button)
                    .aria_label(name)
                    .aria_selected(on)
                    .track_focus(&self.dock_focus[i])
                    .when(
                        self.dock_focus[i].is_focused(window) && window.last_input_was_keyboard(),
                        |el| {
                            el.child(
                                div()
                                    .debug_selector(|| "dock-outline".into())
                                    .absolute()
                                    .inset(px(-6.))
                                    .border_2()
                                    .border_color(rgb(INK))
                                    .rounded_full(),
                            )
                        },
                    )
                    .debug_selector(|| format!("dock-{name}"))
                    .relative()
                    .size(px(50.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgba(INK << 8 | (255. * bg) as u32))
                    .when(!on, |e| e.cursor_pointer());
                let y = -3. * hover * (1. - press);
                let tint = rgb(INK)
                    .blend(rgba(LIGHT << 8 | (255. * hover) as u32))
                    .blend(rgba(DARK << 8 | (255. * bg) as u32));
                let pose = Transformation::scale(gpui::size(size / 32., size / 32.))
                    .with_translation(point(px(0.), px(y)))
                    .with_alpha(pop.min(1.));
                item = item.child(
                    svg()
                        .data(figure(i).as_bytes())
                        .absolute()
                        .left(px(9.))
                        .top(px(9.))
                        .size(px(32.))
                        .text_color(tint)
                        .with_transformation(pose),
                );
                if on && !side {
                    let tag = ease((elapsed - 0.08) / 0.35, POP);
                    let scale = 0.6 + 0.4 * tag;
                    let height = 18. * scale;
                    item = item.child(
                        div()
                            .absolute()
                            .left(px(-25.))
                            .w(px(100.))
                            .flex()
                            .justify_center()
                            .top(px(48. - height / 2. - 8. * (1. - tag)))
                            .opacity(tag.min(1.))
                            .child(
                                div()
                                    .flex_none()
                                    .debug_selector(|| "dock-label".into())
                                    .whitespace_nowrap()
                                    .rounded_full()
                                    // GPUI rounds the shaped line out to a whole pixel.
                                    // Split that extra pixel between the two insets.
                                    .px(px(3.5 * scale))
                                    .h(px(height))
                                    .line_height(px(height))
                                    .text_color(rgb(DARK))
                                    .bg(rgb(INK))
                                    .font_family(PIXEL)
                                    .text_size(px(15. * scale))
                                    .child(name),
                            ),
                    );
                }
                if page == Tasks && self.waiting_count() > 0 {
                    let (ink, paper) = if on { (INK, DARK) } else { (DARK, INK) };
                    let pop = if full {
                        self.motion
                            .badge
                            .map_or(1., |t| ease(t.elapsed().as_secs_f32() / 0.3, POP))
                    } else {
                        1.
                    };
                    let k = (0.4 + 0.6 * pop) * scale;
                    item = item.child(
                        div()
                            .debug_selector(|| "dock-badge".into())
                            .absolute()
                            .opacity(pop.min(1.))
                            .top(px(1.5 - 10.5 * k + y))
                            .right(px(3.5 - 14.5 * k))
                            .bg(rgb(paper))
                            .text_color(rgb(ink))
                            .border_2()
                            .border_color(rgb(ink))
                            .rounded_full()
                            .min_w(px(29. * k))
                            .px(px(4. * k))
                            .line_height(px(17. * k))
                            .text_size(px(11. * k))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center()
                            .child(self.waiting_count().to_string()),
                    );
                }
                dock = dock.child(self.interactive(item, i, cx).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.pick(page);
                        cx.notify()
                    },
                )));
            }
            root = root.child(dock);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{ITEMS, Instant, Motion, Page::*, figure, owner};
    #[test]
    fn every_dock_icon_has_room_for_round_stroke_caps() {
        for i in 0..ITEMS.len() {
            let svg = figure(i);
            assert!(svg.contains(" 32 32\""));
            assert!(svg.contains("<path"));
            assert!(!svg.contains("currentColor"));
        }
    }
    #[test]
    fn reset_search_restores_scenery_and_cancels_exit() {
        let mut m = Motion {
            results: Some(Instant::now() - std::time::Duration::from_secs(1)),
            ..Default::default()
        };
        assert_eq!(m.fly_out(), 1.);
        m.leaving = Some((Library, Instant::now()));
        m.change(Search, Search);
        assert_eq!(m.fly_out(), 0.);
        assert!(m.leaving.is_none());
    }
    #[test]
    fn child_screens_keep_their_dock_selection() {
        assert_eq!(owner(Book, Library), Library);
        assert_eq!(owner(Chapters, Library), Library);
        assert_eq!(owner(Chapters, Search), Search);
        assert_eq!(owner(Sources, Search), Settings);
        assert_eq!(owner(Planner, Library), Planner);
        let mut m = Motion::default();
        m.change(Library, owner(Book, Library));
        assert!(m.selected.is_none());
        m.change(owner(Book, Library), Export);
        assert_eq!(m.selected.unwrap().0, Library);
    }
}
