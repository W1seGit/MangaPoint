//! Keep the visual slots separate from the actionable selection. Departing
//! posters occupy their old slots until their fade completes. The remaining
//! cards then translate by the difference between their two grid positions.
use super::*;

const OUT: f32 = 0.30;
const IN: f32 = 0.34;
const SLIDE: f32 = 0.38;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
    pub scale: f32,
    pub leaving: bool,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            alpha: 1.,
            scale: 1.,
            leaving: false,
        }
    }
}

struct Slot {
    old: Option<usize>,
    middle: usize,
    leaving: bool,
}

pub(super) struct Reflow {
    started: Instant,
    pub(super) order: Arc<Vec<usize>>,
    next: Arc<Vec<usize>>,
    slots: HashMap<usize, Slot>,
    duration: f32,
    delay: f32,
    elapsed: f32,
}

impl Reflow {
    pub(super) fn between(old: &[usize], next: &Arc<Vec<usize>>) -> Option<Self> {
        if old == next.as_slice() {
            return None;
        }
        let mut slots = HashMap::with_capacity(next.len().max(old.len()));
        for &id in next.iter() {
            slots.insert(
                id,
                Slot {
                    old: None,
                    middle: 0,
                    leaving: false,
                },
            );
        }
        let mut order = Vec::with_capacity(next.len().max(old.len()));
        let mut arriving = next.iter().copied();
        let mut delay = 0.;
        for (pos, &id) in old.iter().enumerate() {
            if let Some(slot) = slots.get_mut(&id) {
                slot.old = Some(pos);
                // Each surviving old book provides one slot for the new order.
                order.push(arriving.next().unwrap());
            } else {
                delay = OUT;
                slots.insert(
                    id,
                    Slot {
                        old: Some(pos),
                        middle: pos,
                        leaving: true,
                    },
                );
                order.push(id);
            }
        }
        order.extend(arriving);
        let mut duration = delay;
        for (pos, &id) in order.iter().enumerate() {
            let slot = slots.get_mut(&id).unwrap();
            slot.middle = pos;
            match slot.old {
                None => duration = duration.max(IN),
                Some(start) if start != pos => duration = duration.max(SLIDE),
                _ => {}
            }
        }
        let order = if delay == 0. {
            next.clone()
        } else {
            if next
                .iter()
                .enumerate()
                .any(|(pos, id)| slots[id].middle != pos)
            {
                duration = duration.max(delay + SLIDE);
            }
            Arc::new(order)
        };
        Some(Self {
            started: Instant::now(),
            order,
            next: next.clone(),
            slots,
            duration,
            delay,
            elapsed: 0.,
        })
    }

    fn sample(&mut self, time: f32) -> bool {
        self.elapsed = time;
        if time >= self.delay && !Arc::ptr_eq(&self.next, &self.order) {
            self.order = self.next.clone();
        }
        time < self.duration
    }
    fn pose(&self, id: usize, pos: usize, cols: usize) -> Pose {
        let slot = &self.slots[&id];
        let mut pose = Pose::default();
        if slot.leaving {
            let t = ease(self.elapsed / OUT, [0.25, 0.1, 0.25, 1.]);
            pose.alpha = 1. - t;
            pose.scale = 1. - 0.12 * t;
            pose.leaving = true;
            return pose;
        }
        let curve = [0.2, 0.8, 0.2, 1.];
        if slot.old.is_none() {
            pose.alpha = ease(self.elapsed / IN, curve);
            pose.scale = 0.9 + 0.1 * pose.alpha;
        }
        let mut translate = |from: usize, to: usize, time: f32| {
            if from != to && time < SLIDE {
                let remaining = 1. - ease(time / SLIDE, curve);
                pose.x += ((from % cols) as f32 - (to % cols) as f32) * remaining;
                pose.y += ((from / cols) as f32 - (to / cols) as f32) * remaining;
            }
        };
        if let Some(old) = slot.old {
            translate(old, slot.middle, self.elapsed);
        }
        translate(slot.middle, pos, self.elapsed - self.delay);
        pose
    }
}

impl Shelf {
    pub fn displayed(&self) -> Option<&Arc<Vec<usize>>> {
        self.reflow
            .as_ref()
            .map(|grid| &grid.order)
            .or(self.indices.as_ref())
    }
    pub fn advance(&mut self, window: &mut Window) {
        if let Some(grid) = &mut self.reflow {
            if grid.sample(grid.started.elapsed().as_secs_f32()) {
                window.request_animation_frame();
            } else {
                self.reflow = None;
            }
        }
    }
    pub fn pose(&self, id: usize, pos: usize, cols: usize) -> Pose {
        self.reflow
            .as_ref()
            .map_or_else(Pose::default, |g| g.pose(id, pos, cols))
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Pose, Reflow};
    fn order(ids: &[usize]) -> Arc<Vec<usize>> {
        Arc::new(ids.to_vec())
    }
    #[test]
    fn remove_in_place_then_slide_across_rows() {
        let mut g = Reflow::between(&[8, 4, 2, 5], &order(&[4, 2, 5])).unwrap();
        assert_eq!(g.order.as_slice(), &[8, 4, 2, 5]);
        assert!(g.sample(0.15));
        let fade = g.pose(8, 0, 2);
        assert!(fade.leaving && fade.alpha > 0. && fade.alpha < 1.);
        assert!((0.88..1.).contains(&fade.scale));
        assert_eq!(g.pose(2, 2, 2), Pose::default());
        assert!(g.sample(0.3));
        assert_eq!(g.order.as_slice(), &[4, 2, 5]);
        let slide = g.pose(2, 1, 2);
        assert_eq!((slide.x, slide.y), (-1., 1.));
        assert!(g.sample(0.41));
        let slide = g.pose(2, 1, 2);
        assert!(slide.x < 0. && slide.x > -1. && slide.x == -slide.y);
        assert!(!g.sample(0.69));
        assert_eq!(g.pose(2, 1, 2), Pose::default());
    }
    #[test]
    fn title_sorting_and_arrivals_share_a_clock() {
        let mut g = Reflow::between(&[3, 1], &order(&[1, 2, 3])).unwrap();
        assert_eq!(g.order.as_slice(), &[1, 2, 3]);
        assert_eq!(g.pose(3, 2, 3).x, -2.);
        let arrived = g.pose(2, 1, 3);
        assert_eq!(arrived.alpha, 0.);
        assert_eq!(arrived.scale, 0.9);
        assert!(g.sample(0.22));
        assert!((0.0..1.).contains(&g.pose(2, 1, 3).alpha));
        assert!(g.sample(0.34));
        assert_eq!(g.pose(2, 1, 3), Pose::default());
        assert!(!g.sample(0.38));
        assert!(Reflow::between(&[1, 2, 3], &order(&[1, 2, 3])).is_none());
    }
    #[test]
    fn removing_every_book_has_no_empty_slide_phase() {
        let mut g = Reflow::between(&[2, 3], &order(&[])).unwrap();
        assert!(g.sample(0.29));
        assert!(!g.sample(0.30));
        assert!(g.order.is_empty());
    }
}
