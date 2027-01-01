//! Shared press and hover motion for search results and library posters.
//! The state lives with each visible element, so recycled rows forget input
//! and the virtual lists don't need to track offscreen animations.
use super::*;
use scene::{Transition, ease, lerp};
use std::{cell::Cell, rc::Rc};

const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.];
const RISE: [f32; 4] = [0.2, 0.8, 0.2, 1.];
const LIFT: [f32; 4] = [0.34, 1.45, 0.64, 1.];

#[derive(Clone, Copy, Default)]
struct Pointer {
    over: bool,
    down: bool,
}

struct State {
    pointer: Rc<Cell<Pointer>>,
    lift: Transition<f32>,
    scale: Transition<f32>,
    shadow: Transition<f32>,
    zoom: Transition<f32>,
    shade: Transition<f32>,
    check: Transition<f32>,
    more: Transition<f32>,
}

pub struct Card {
    pointer: Rc<Cell<Pointer>>,
    entry: f32,
    lift: f32,
    shadow: f32,
    search: bool,
    pub scale: f32,
    pub zoom: f32,
    pub shade: f32,
    pub check: f32,
    pub more: f32,
}

impl Point {
    pub fn card(&self, i: usize, order: usize, window: &mut Window, cx: &App) -> Card {
        let search = self.page == Search;
        let time = if search && self.settings.animations == library::Animations::Clean {
            self.motion
                .results
                .map_or(self.time(), |at| at.elapsed().as_secs_f32())
        } else {
            self.time()
        };
        let entry = ease((time - 0.14 - 0.035 * order.min(15) as f32) / 0.36, RISE);
        let selecting = !search && self.shelf.selecting();
        let menu = !search && self.shelf.menu_open(&self.db.series[i].id);
        let now = cx.background_executor().now();
        let id = if search {
            "result-motion"
        } else {
            "poster-motion"
        };
        window.with_global_id((id, i).into(), |id, window| {
            window.with_element_state(id, |old: Option<State>, window| {
                let still = |value| Transition::still(value, now);
                let mut state = old.unwrap_or_else(|| State {
                    pointer: Rc::default(),
                    lift: still(0.),
                    scale: still(1.),
                    shadow: still(0.),
                    zoom: still(1.),
                    shade: still(f32::from(selecting)),
                    check: still(f32::from(selecting)),
                    more: still(f32::from(menu)),
                });
                let mut moving = false;
                let mut sample = |track: &mut Transition<f32>, target, seconds, curve| {
                    let value = track.sample(target, now, seconds, curve, lerp);
                    moving |= value != target;
                    value
                };
                let Pointer { over, down } = state.pointer.get();
                let duration = if search { 0.30 } else { 0.32 };
                let height = if search { 6. } else { 7. };
                let lift = if down {
                    height - 4.
                } else if over {
                    height
                } else {
                    0.
                };
                let show = f32::from(over || selecting);
                let card = Card {
                    entry,
                    search,
                    pointer: state.pointer.clone(),
                    lift: sample(&mut state.lift, lift, duration, LIFT),
                    scale: sample(
                        &mut state.scale,
                        if down { 0.99 } else { 1. },
                        duration,
                        LIFT,
                    ),
                    shadow: sample(&mut state.shadow, f32::from(over), 0.2, EASE),
                    zoom: sample(
                        &mut state.zoom,
                        if over && !search { 1.04 } else { 1. },
                        0.5,
                        RISE,
                    ),
                    shade: sample(&mut state.shade, show, 0.2, EASE),
                    check: sample(&mut state.check, show, 0.12, EASE),
                    more: sample(&mut state.more, f32::from(over || menu), 0.12, EASE),
                };
                if moving {
                    window.request_animation_frame();
                }
                (card, state)
            })
        })
    }
}

impl Card {
    pub fn hovered(&self) -> bool {
        self.pointer.get().over
    }
    pub fn apply(self, el: Stateful<Div>) -> Stateful<Div> {
        let over = self.pointer.clone();
        let down = self.pointer.clone();
        let up = self.pointer.clone();
        let pointer = self.pointer;
        el.relative()
            .top(px((1. - self.entry) * 12. - self.lift))
            .opacity(self.entry)
            .when(self.shadow > 0., |el| {
                el.shadow(vec![BoxShadow {
                    inset: false,
                    color: rgba(0x00000066).opacity(self.shadow).into(),
                    offset: point(px(0.), px(if self.search { 14. } else { 16. })),
                    spread_radius: px(0.),
                    blur_radius: px(if self.search { 16. } else { 18. }),
                }])
            })
            .on_hover(move |hovered, window, _| {
                over.set(Pointer {
                    over: *hovered,
                    down: *hovered && over.get().down,
                });
                window.refresh();
            })
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                down.set(Pointer {
                    over: true,
                    down: true,
                });
                window.refresh();
            })
            .on_mouse_up(MouseButton::Left, move |_, window, _| {
                if up.get().down {
                    up.set(Pointer {
                        down: false,
                        ..up.get()
                    });
                    window.refresh();
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, window, _| {
                if pointer.get().down {
                    pointer.set(Pointer::default());
                    window.refresh();
                }
            })
    }
}

/// Crop the artwork to a fixed rounded viewport as it zooms. GPUI can
/// change the source rectangle on its existing atlas tile at paint time.
#[derive(IntoElement)]
pub struct Cover {
    pub path: Option<PathBuf>,
    pub ms: u64,
    pub zoom: f32,
    pub radius: f32,
}
impl RenderOnce for Cover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let image = self.path.and_then(|path| {
            window
                .use_asset::<ImgResourceLoader>(&Resource::Path(path.into()), cx)?
                .ok()
        });
        let Some(data) = image.or_else(|| {
            let pose = illustrations::poster_frame(self.ms).0;
            window
                .use_asset::<illustrations::PosterSprite>(&pose, cx)
                .or_else(|| window.get_asset::<illustrations::PosterSprite>(&(false, false), cx))
        }) else {
            return div().size_full().into_any_element();
        };
        if data.frame_count() != 1 {
            // Let GPUI drive the frame timing of animated artwork.
            return img(data)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .rounded_t(px(self.radius))
                .into_any_element();
        }
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let mut image = ObjectFit::Cover.get_bounds(bounds, data.size(0));
                let grow = image.size.map(|length| length * (self.zoom - 1.));
                image.origin.x -= grow.width / 2.;
                image.origin.y -= grow.height / 2.;
                image.size = image.size + grow;
                let corners = Corners {
                    top_left: px(self.radius),
                    top_right: px(self.radius),
                    ..Default::default()
                };
                if let Err(error) = window.paint_image(bounds, image, corners, data, 0, false) {
                    tracing::warn!("Can't draw cover: {error}");
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}
