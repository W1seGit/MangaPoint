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
fn owner(page: Page) -> Page {
    match page {
        Book => Library,
        Chapters => Search,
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
pub(super) struct Motion {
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
        if owner(from) != owner(to) {
            self.selected = Some((owner(from), Instant::now()));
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
        let m = &mut self.motion;
        let age = m
            .mounted
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let full = self.settings.animations == library::Animations::Clean;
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
        let lift = self
            .motion
            .cards
            .get(&index)
            .map_or(0., |v| v.sample(0.32, [0.34, 1.45, 0.64, 1.]));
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
    pub fn dock(&self, w: f32, cx: &Context<Self>) -> Div {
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
                if w >= 1130.
                    && self.downloading
                    && let Some((title, _)) = self.queue.first()
                {
                    dock = dock.child(
                        col()
                            .gap_0()
                            .w(px(220.))
                            .id("running")
                            .cursor_pointer()
                            .child(div().truncate().child(title.clone()))
                            .child(div().truncate().text_xs().child(self.status.clone()))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.pick(Tasks);
                                cx.notify()
                            })),
                    );
                }
            } else {
                dock = dock.rounded_tr(px(40.)).border_r_1();
            }
            for (i, (page, name)) in ITEMS
                .into_iter()
                .enumerate()
                .filter(|(i, _)| (*i >= 3) == side)
            {
                let on = owner(self.page) == page;
                let hover = if on { 0. } else { self.hover_scale(i) };
                let press = !on && self.pressed(i);
                let pop = if on { ease(elapsed / 0.4, POP) } else { 1. };
                let scale = if press { 0.94 } else { 1. + 0.12 * hover };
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
                    .debug_selector(|| format!("dock-{name}"))
                    .relative()
                    .size(px(50.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgba(INK << 8 | (255. * bg) as u32))
                    .when(!on, |e| e.cursor_pointer());
                let y = if press { 0. } else { -3. * hover };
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
                                    .px(px(4. * scale))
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
                if page == Tasks && !self.queue.is_empty() {
                    let (ink, paper) = if on { (INK, DARK) } else { (DARK, INK) };
                    item = item.child(
                        div()
                            .absolute()
                            .top(px(-9.))
                            .right(px(-11.))
                            .bg(rgb(paper))
                            .text_color(rgb(ink))
                            .border_2()
                            .border_color(rgb(ink))
                            .rounded_full()
                            .min_w(px(21.))
                            .px_1()
                            .line_height(px(17.))
                            .text_size(px(11.))
                            .text_center()
                            .child(self.queue.len().to_string()),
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
        assert_eq!(owner(Book), Library);
        assert_eq!(owner(Chapters), Search);
        assert_eq!(owner(Sources), Settings);
        let mut m = Motion::default();
        m.change(Library, Book);
        assert!(m.selected.is_none());
        m.change(Book, Export);
        assert_eq!(m.selected.unwrap().0, Library);
    }
}
