//! Visible reader pages and the thumbnail rail share one immutable conversion
//! plan. The render queue has a single in-flight page. After it finishes the
//! next job is chosen from the current viewport, never an old scroll position.
use super::*;
use std::{collections::BTreeMap, ops::Range};

use gpui_component::scroll::Scrollbar;
use illustrations::icon;
use preview::{Art, rules::Zoom};
use send_panel::{LINE, MUTED};

#[path = "editor_chrome.rs"]
mod chrome;
#[path = "original_preview.rs"]
mod original;

// Dimensions in logical pixels. The toolbar and rail are outside the
// scrollable canvas. Inside, the comparison headings stay pinned.
const RAIL: f32 = 84.;
const PAD: f32 = 22.;
const TOOLBAR: f32 = 56.;
const THUMB: f32 = 132.;
const GRID_ROW: f32 = 198.;
const ROW_TOP: f32 = 40.;
const ROW_BOTTOM: f32 = 14.;
const SEAM: f32 = 21.;
const TAIL: f32 = 60.;
const LOWER_GAP: f32 = 7.;

enum Tile {
    Full(preview::Frame),
    Thumbnail(pipeline::PreviewImage),
    Artwork(Art, pipeline::PreviewImage),
}

struct PageImages {
    fresh: bool,
    key: String,
    crop: library::CropRect,
    reader: Arc<Image>,
    region: Option<converter::plan::SourceRegion>,
}
#[derive(Default)]
pub(super) struct Editor {
    pub(super) sheet: Option<Arc<preview::Sheet>>,
    layout: Arc<[preview::Row]>,
    pictures: std::sync::Weak<converter::Prepared>,
    stale_thumbs: BTreeSet<usize>,
    original: Option<original::Strip>,
    retry_page: Option<usize>,
    chapter: String,
    pages: BTreeMap<usize, PageImages>,
    artwork: BTreeMap<Art, (Arc<Image>, f32)>,
    thumbs: BTreeMap<usize, Arc<Image>>,
    pub(super) retired: Vec<Arc<Image>>,
    work: Option<Task<()>>,
    rows: ScrollHandle,
    rail: ScrollHandle,
    grid: ScrollHandle,
    visible: Range<usize>,
    small: Range<usize>,
    rail_items: Range<usize>,
    area: f32,
    header: f32,
    page_height: f32,
    strip: bool,
    row_height: f32,
    page_width: f32,
    columns: usize,
    grid_width: f32,
    overview: bool,
    pub(super) zoom: Zoom,
    jump: Option<Entity<InputState>>,
    displayed: Option<usize>,
    follow: bool,
    last_top: f32,
}
fn visible(start: f32, height: f32, stride: f32, n: usize) -> Range<usize> {
    let first = (start / stride).floor() as usize;
    let end = ((start + height) / stride).ceil() as usize;
    first.saturating_sub(1).min(n)..end.saturating_add(1).min(n)
}
impl Editor {
    fn canvas_height(&self, n: usize) -> f32 {
        self.header + self.row_height * n as f32 + TAIL - if self.strip { SEAM } else { 0. }
    }

    pub(super) fn ready(&self) -> bool {
        !self.layout.is_empty() || self.original.is_some()
    }
    pub(super) fn replanning(&self) -> bool {
        self.sheet.is_none() && !self.layout.is_empty()
    }
    pub(super) fn replan(&mut self) -> bool {
        if self.layout.is_empty() {
            return false;
        }
        self.work = None;
        self.sheet = None;
        for page in self.pages.values_mut() {
            page.fresh = false;
        }
        true
    }
    fn loading(&self, index: usize) -> bool {
        self.pages.get(&index).is_none_or(|p| !p.fresh)
    }
    pub(super) fn clear(&mut self) {
        self.sheet = None;
        self.layout = Arc::default();
        self.pictures = Default::default();
        self.stale_thumbs.clear();
        self.retry_page = None;
        if let Some(strip) = self.original.take() {
            self.retired.extend(strip.full.into_values());
        }
        self.work = None;
        self.overview = false;
        self.visible = 0..0;
        self.small = 0..0;
        self.rail_items = 0..0;
        self.displayed = None;
        self.retired
            .extend(std::mem::take(&mut self.thumbs).into_values());
        self.retired.extend(
            std::mem::take(&mut self.artwork)
                .into_values()
                .map(|(image, _)| image),
        );
        for page in std::mem::take(&mut self.pages).into_values() {
            self.retire(page);
        }
    }
    fn retire(&mut self, p: PageImages) {
        self.retired.push(p.reader);
    }
    pub(super) fn request_crop(&mut self, index: usize) {
        self.work = None;
        if let Some(page) = self.pages.get_mut(&index) {
            page.fresh = false;
        }
    }
    fn remove_page(&mut self, index: usize) {
        self.work = None;
        if let Some(page) = self.pages.remove(&index) {
            self.retire(page);
        }
        if let Some(thumb) = self.thumbs.remove(&index) {
            self.retired.push(thumb);
        }
    }
    fn accept(&mut self, frame: preview::Frame) {
        let index = frame.index;
        self.stale_thumbs.remove(&index);
        if let Some(thumb) = frame.thumb
            && let Some(old) = self.thumbs.insert(index, image_from_preview(thumb))
        {
            self.retired.push(old);
        }
        let images = PageImages {
            fresh: true,
            key: frame.key,
            crop: frame.crop,
            reader: image_from_preview(frame.output),
            region: frame.region,
        };
        if let Some(old) = self.pages.insert(index, images) {
            self.retire(old);
        }
    }
    fn keep_visible(&mut self, page: usize) {
        if !self.layout.is_empty() {
            self.artwork.retain(|art, (image, _)| {
                let keep = match *art {
                    Art::Piece(i) => i == page,
                    Art::Original(i) => {
                        let group = &self.layout[i].group;
                        group.contains(&page)
                            || (group.start < self.visible.end && group.end > self.visible.start)
                    }
                };
                if !keep {
                    self.retired.push(image.clone());
                }
                keep
            });
        }
        let outside: Vec<_> = self
            .pages
            .keys()
            .copied()
            .filter(|i| !self.visible.contains(i) && *i != page)
            .collect();
        for i in outside {
            if let Some(p) = self.pages.remove(&i) {
                self.retire(p);
            }
        }
        self.thumbs.retain(|i, t| {
            if self.small.contains(i)
                || self.rail_items.contains(i)
                || self.visible.contains(i)
                || *i == page
            {
                return true;
            }
            self.retired.push(t.clone());
            false
        });
    }
}
impl Point {
    pub fn free_editor_images(&mut self, cx: &mut App) {
        for im in self.ui.editor.retired.drain(..) {
            ImageSource::from(im).remove_asset(cx);
        }
    }
    pub(super) fn start_editor(&mut self, sheet: Arc<preview::Sheet>, key: String) {
        let ed = &mut self.ui.editor;
        // Navigation remains live during preparation. Anchor to the source
        // at delivery time, not the page selected when the job began.
        let old = self.ui.page;
        let image = ed.layout.get(old).and_then(preview::Row::image);
        let selected = sheet.position(old, image);
        let pictures = sheet.pictures();
        let same_pictures = ed.pictures.ptr_eq(&pictures);
        let matching = |i: &usize| {
            ed.layout
                .get(*i)
                .zip(sheet.rows.get(*i))
                .is_some_and(|(a, b)| a.source == b.source)
        };
        ed.pages.retain(|i, page| {
            if matching(i) {
                return true;
            }
            ed.retired.push(page.reader.clone());
            false
        });
        ed.thumbs.retain(|i, thumb| {
            if matching(i) {
                return true;
            }
            ed.retired.push(thumb.clone());
            false
        });
        ed.stale_thumbs = ed.thumbs.keys().copied().collect();
        ed.artwork.retain(|art, (drawing, _)| {
            let (Art::Original(i) | Art::Piece(i)) = art;
            if same_pictures && matching(i) {
                return true;
            }
            ed.retired.push(drawing.clone());
            false
        });
        ed.follow |= ed.layout.is_empty() || old != selected;
        ed.pictures = pictures;
        ed.layout = sheet.rows.clone();
        ed.strip = sheet.is_strip();
        self.ui.dimensions = Some(sheet.dimensions());
        self.ui.count = ed.layout.len();
        self.ui.page = selected;
        ed.sheet = Some(sheet);
        ed.chapter = key;
        self.current_images();
    }
    fn current_images(&mut self) {
        let ed = &self.ui.editor;
        if let Some(strip) = &ed.original {
            self.preview = strip.full.get(&self.ui.page).cloned();
            return;
        }
        let Some(p) = ed.pages.get(&self.ui.page) else {
            self.preview = None;
            self.ui.crop_key = None;
            self.crop = Default::default();
            return;
        };
        self.preview = Some(p.reader.clone());
        let chapter = &ed.chapter;
        if self
            .ui
            .crop_key
            .as_ref()
            .is_none_or(|(c, k)| c != chapter || k != &p.key)
        {
            // Raster work can finish after another keystroke. Initialize
            // the draft on a source change, never from an older render of it.
            self.crop = if p.fresh {
                p.crop
            } else {
                self.edits
                    .crops
                    .effective(chapter, &p.key)
                    .unwrap_or_default()
            };
            self.ui.crop_scope = self
                .edits
                .crops
                .scope_for(chapter, &p.key)
                .unwrap_or_default();
            self.ui.crop_key = Some((chapter.clone(), p.key.clone()));
        }
    }
    pub(super) fn jump_preview(&mut self, index: usize) {
        if index >= self.ui.count {
            return;
        }
        self.ui.editor.overview = false;
        self.ui.editor.follow = true;
        if self.ui.page == index {
            return;
        }
        // A draft belongs to the selected source section. Discard any
        // unsaved raster as well as the numeric draft on page change.
        if let Some((chapter, key)) = &self.ui.crop_key
            && self.crop != self.edits.crops.effective(chapter, key).unwrap_or_default()
        {
            self.ui.editor.remove_page(self.ui.page);
        }
        if !self.ui.inspector.margins_dirty {
            self.ui.inspector.pending = None;
        }
        self.ui.page = index;
        if !self.ui.editor.ready() {
            self.reset_preview();
            return;
        }
        self.drag = None;
        self.ui.preview_error = None;
        self.current_images();
    }
    pub fn close_overview(&mut self) -> bool {
        std::mem::take(&mut self.ui.editor.overview)
    }
    fn page_job(&mut self, cx: &mut Context<Self>) {
        let ed = &mut self.ui.editor;
        if ed.work.is_some() || self.drag.is_some() || self.ui.preview_error.is_some() {
            return;
        }
        let Some(sheet) = ed.sheet.clone() else {
            return;
        };
        let compare = self.ui.compare;
        let active = self.ui.page;
        // One picture can supply several reader pages. Pick the picture once
        // per group, even if the viewport starts halfway through a spread.
        let artwork = |i: usize| {
            let row = &sheet.rows[i];
            let edit = self.ui.controls.manual && row.group.contains(&active);
            row.art(if edit { active } else { i }, edit)
        };
        let missing =
            |i: &usize| ed.loading(*i) || (compare && !ed.artwork.contains_key(&artwork(*i)));
        let full = std::iter::once(active)
            .chain(ed.visible.clone())
            .filter(missing)
            .min_by_key(|i| i.abs_diff(active));
        let Some(index) = full.or_else(|| {
            ed.small
                .clone()
                .find(|i| !ed.thumbs.contains_key(i) || ed.stale_thumbs.contains(i))
        }) else {
            return;
        };
        let art = (full.is_some() && !ed.loading(index)).then(|| artwork(index));
        let draft = (index == active && self.ui.crop_key.is_some()).then_some(self.crop);
        let generation = self.ui.generation;
        ed.work = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(key) = art {
                        sheet.artwork(key).map(|image| Tile::Artwork(key, image))
                    } else if full.is_some() {
                        sheet.draw(index, draft).map(Tile::Full)
                    } else {
                        sheet.thumbnail(index).map(Tile::Thumbnail)
                    }
                })
                .await;
            let _ = view.update(cx, |s, cx| {
                if generation != s.ui.generation || s.page != Export {
                    return;
                }
                s.ui.editor.work = None;
                match result {
                    Ok(Tile::Full(frame)) => {
                        s.ui.editor.accept(frame);
                        if index == s.ui.page && s.drag.is_none() {
                            s.current_images();
                        }
                    }
                    Ok(Tile::Artwork(key, image)) => {
                        let ratio = image.width as f32 / image.height.max(1) as f32;
                        s.ui.editor
                            .artwork
                            .insert(key, (image_from_preview(image), ratio));
                    }
                    Ok(Tile::Thumbnail(thumb)) => {
                        let ed = &mut s.ui.editor;
                        ed.stale_thumbs.remove(&index);
                        if let Some(old) = ed.thumbs.insert(index, image_from_preview(thumb)) {
                            ed.retired.push(old);
                        }
                    }
                    Err(e) => s.ui.preview_error = Some(e.to_string()),
                }
                cx.notify()
            });
        }));
    }

    pub fn sync_page_editor(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let narrow = w < 1080.;
        let (_, canvas, _) = self.ui.split.layout.widths(w);
        let content = canvas - 2. - RAIL;
        let pane = if self.ui.compare {
            (content - 3. * PAD) * 0.5
        } else {
            content - 2. * PAD
        };
        let area = (h - DOCK - TOOLBAR - LOWER_GAP - 2. - if narrow { 50. } else { 0. }).max(120.);
        let n = self.ui.count;
        let ed = &mut self.ui.editor;
        if ed.jump.is_none() {
            let field = cx.new(|cx| InputState::new(window, cx));
            cx.subscribe_in(&field, window, |s, f, event: &InputEvent, window, cx| {
                if s.page == Export
                    && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                {
                    let entered = f.read(cx).value();
                    if let Ok(n) = entered.trim().parse::<usize>()
                        && (1..=s.ui.count).contains(&n)
                        && n != s.ui.page + 1
                    {
                        s.jump_preview(n - 1);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        window.focus(&s.page_focus, cx);
                    }
                    s.ui.editor.displayed = None;
                    cx.notify();
                }
            })
            .detach();
            ed.jump = Some(field);
        }
        if narrow && self.ui.tab != 0 {
            return;
        }
        ed.grid_width = (w - 64.).min(1100.);
        ed.columns = ((ed.grid_width - 38. + 12.) / 124.).floor().max(1.) as usize;
        if n == 0 {
            if ed.original.is_none()
                && self.ui.preview_error.is_none()
                && device_profiles::is_original(&self.settings.device)
                && self.settings.animations == library::Animations::Clean
            {
                window.request_animation_frame();
            }
            return;
        }
        if self.ui.editor.original.is_some() {
            self.layout_originals(content, area);
        } else if let Some((width, height)) = self.ui.dimensions {
            let ed = &mut self.ui.editor;
            let ratio = width as f32 / height.max(1) as f32;
            let header = if self.ui.compare { 36. } else { 62. };
            let (page_width, page_height) = match ed.zoom {
                Zoom::Fit => {
                    let height = (area - TAIL - 95.).max(120.).min(pane / ratio);
                    (height * ratio, height)
                }
                Zoom::Width => (pane, pane / ratio),
                Zoom::Custom(p) => (
                    ((width * u32::from(p)) / 100) as f32,
                    ((height * u32::from(p)) / 100) as f32,
                ),
            };
            // In a strip every row except the last carries a short seam note.
            // Index the rows arithmetically even for a chapter with thousands of pages.
            let stride = page_height + ROW_TOP + ROW_BOTTOM + if ed.strip { SEAM } else { 0. };
            let changed = ed.row_height != stride || ed.header != header || ed.area != area;
            ed.row_height = stride;
            ed.page_height = page_height;
            ed.page_width = page_width.min(pane);
            ed.header = header;
            ed.area = area;
            let max = (ed.canvas_height(n) - area).max(0.);
            let mut y = (-f32::from(ed.rows.offset().y)).clamp(0., max);
            if ed.follow {
                y = if self.ui.page == 0 {
                    0.
                } else {
                    (header + self.ui.page as f32 * stride - 44.).clamp(0., max)
                };
                ed.rows.set_offset(point(px(0.), px(-y)));
                ed.follow = false;
            } else if (ed.last_top != y || changed)
                && self.drag.is_none()
                && !self.ui.controls.manual
            {
                // The reference selects the first row crossing a point 30%
                // below the top of the viewport. This also works with short pages.
                let current = ((y + area * 0.3 - header).max(0.) / stride) as usize;
                if current != self.ui.page && current < n {
                    self.ui.page = current;
                    self.current_images();
                }
            }
            let ed = &mut self.ui.editor;
            ed.last_top = y;
            ed.visible = visible((y - header).max(0.), area, stride, n);
        } else {
            return;
        }
        let ed = &mut self.ui.editor;
        if ed.displayed != Some(self.ui.page) {
            ed.displayed = Some(self.ui.page);
            if let Some(jump) = &ed.jump {
                jump.update(cx, |field, cx| {
                    field.set_value((self.ui.page + 1).to_string(), window, cx)
                });
            }
            let t = 8. + self.ui.page as f32 * THUMB;
            let top = -f32::from(ed.rail.offset().y);
            let bottom_reserve = if ed.original.is_some() { 0. } else { 46. };
            let nearest = if t < top {
                t
            } else {
                (t + 128. + bottom_reserve - area).max(top)
            };
            if nearest != top {
                ed.rail.set_offset(point(px(0.), px(-nearest)));
            }
        }
        ed.rail_items = visible(-f32::from(ed.rail.offset().y), area, THUMB, n);
        ed.small = if ed.overview {
            let range = visible(
                -f32::from(ed.grid.offset().y),
                h * 0.88,
                GRID_ROW,
                n.div_ceil(ed.columns),
            );
            range.start * ed.columns..(range.end * ed.columns).min(n)
        } else {
            ed.rail_items.clone()
        };
        ed.keep_visible(self.ui.page);
        if ed.original.is_some() {
            self.original_job(cx);
        } else {
            if self.settings.animations == library::Animations::Clean
                && self.ui.preview_error.is_none()
                && self.drag.is_none()
                && ed.visible.clone().any(|i| ed.loading(i))
            {
                window.request_animation_frame();
            }
            self.page_job(cx);
        }
    }
}
impl Point {
    fn source_cell(&self, i: usize, content: f32, cx: &Context<Self>) -> Option<Div> {
        let ed = &self.ui.editor;
        let layout = ed.layout.get(i)?;
        let group = &layout.group;
        if group.start.max(ed.visible.start) != i {
            return None;
        }
        let active = self.ui.page;
        let editing = self.ui.controls.manual && group.contains(&active);
        let key = layout.art(if editing { active } else { i }, editing);
        let (source, ratio) = ed.artwork.get(&key)?;
        let width = ((content - 3. * PAD) * 0.5).min(ed.page_height * ratio);
        let height = width / ratio;
        let top = ed.header + group.start as f32 * ed.row_height + ROW_TOP;
        let y = if group.len() == 1 {
            top + (ed.page_height - height) / 2.
        } else {
            (ed.last_top + 52.).clamp(
                top,
                (ed.header + group.end as f32 * ed.row_height - height).max(top),
            )
        };
        let mut art = if editing {
            self.crop_editor(source.clone(), *ratio, width, cx)
                .debug_selector(|| "preview-crop".into())
        } else {
            div()
                .relative()
                .w(px(width))
                .h(px(height))
                .overflow_hidden()
                .bg(white())
                .border_1()
                .border_color(rgb(if group.contains(&active) { INK } else { LINE }))
                .child(img(source.clone()).size_full().object_fit(ObjectFit::Fill))
        };
        if !(editing && layout.partial) {
            // Paint all visible page labels before the active region. Shade
            // the outside of the selection without allocating a large shadow.
            let mut current = None;
            for (&page, images) in ed.pages.range(group.clone()) {
                if let Some(region) = images.region.filter(|r| !r.is_whole()) {
                    if page == active {
                        current = Some(region.page);
                    } else {
                        art = art.child(region_mark(page, region.page, false));
                    }
                }
            }
            if let Some(bounds) = current {
                art = shade_outside(art, bounds, 0x8c).child(region_mark(active, bounds, true));
            }
            if !editing
                && group.contains(&active)
                && let Some(page) = ed.pages.get(&active)
                && let Some([fx, fy, fw, fh]) = page
                    .region
                    .map(|r| r.piece)
                    .or_else(|| (!layout.partial).then_some([0., 0., 1., 1.]))
            {
                // The crop is measured in the source piece, not in the
                // zoomed output rectangle. Retain both masks on spreads.
                let [l, t, r, b] = self.crop.normalized().as_array();
                let bounds = [
                    fx + l * fw,
                    fy + t * fh,
                    (1. - l - r) * fw,
                    (1. - t - b) * fh,
                ];
                art = shade_outside(art, bounds, 0x9e).child(
                    region_box(bounds)
                        .debug_selector(move || format!("source-guide-{}", active + 1))
                        .border_1()
                        .border_color(rgb(INK)),
                );
            }
        }
        let first = group.start;
        Some(
            div()
                .absolute()
                .debug_selector(move || format!("source-art-{}", first + 1))
                .left(px((content - 22.) / 4. + 11. - width / 2.))
                .top(px(y))
                .w(px(width))
                .h(px(height))
                .child(art),
        )
    }

    fn preview_row(&self, i: usize, content: f32, cx: &Context<Self>) -> Div {
        let ed = &self.ui.editor;
        let width = ed.page_width;
        let height = ed.page_height;
        let current = i == self.ui.page;
        let page = ed.pages.get(&i);
        let layout = ed.layout.get(i);
        let pane_width = if self.ui.compare {
            (content - 44. - 22.) / 2.
        } else {
            content - 44.
        };
        let mut output = div()
            .id(("result-page", i))
            .debug_selector(move || format!("result-page-{}", i + 1))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.jump_preview(i);
                s.ui.editor.follow = false;
                cx.notify();
            }))
            .relative()
            .w(px(width))
            .h(px(height))
            .border_1()
            .border_color(rgb(if current { INK } else { LINE }))
            .bg(white())
            .overflow_hidden();
        if let Some(page) = page {
            output = output.child(
                img(page.reader.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        let seam = layout.and_then(|row| row.seam.as_ref());
        if let Some(seam) = seam.filter(|s| s.rows > 0) {
            output = output.child(
                div()
                    .absolute()
                    .w_full()
                    .top(relative(seam.band_top / 100.))
                    .h(relative(seam.band_height / 100.))
                    .bg(rgba(0xe3b34147))
                    .border_t_1()
                    .border_dashed()
                    .border_color(rgb(0xe3b341))
                    .child(
                        div()
                            .absolute()
                            .right(px(6.))
                            .bottom(px(3.))
                            .rounded_full()
                            .bg(rgba(0x000000c7))
                            .text_color(rgb(0xe3b341))
                            .text_size(px(10.15))
                            .px(px(7.))
                            .py(px(1.))
                            .child("Repeated on the next page"),
                    ),
            );
        }
        if ed.loading(i) && self.ui.preview_error.is_none() {
            let veil = row()
                .debug_selector(move || format!("render-veil-{}", i + 1))
                .absolute()
                .inset_0()
                .justify_center()
                .bg(rgba(0x00000094))
                .child(illustrations::loader(self.sprite_time(), 96.));
            if page.is_none() {
                output = output.bg(rgb(DARK));
            }
            output = if self.settings.animations == library::Animations::Clean {
                output.child(
                    veil.with_animation(
                        "render-veil",
                        Animation::new(std::time::Duration::from_millis(180))
                            .with_easing(|t| ease(t, [0., 0., 0.58, 1.])),
                        |el, t| el.opacity(t),
                    ),
                )
            } else {
                output.child(veil)
            };
        }
        let mut item = col()
            .absolute()
            .right(px(22.))
            .w(px(pane_width))
            .top(px(ed.header + i as f32 * ed.row_height))
            .h(px(ed.row_height))
            .items_center()
            .gap_2()
            .pt(px(12.))
            .text_size(px(11.31))
            .text_color(rgb(MUTED))
            .child(
                div()
                    .h(px(20.))
                    .line_height(px(20.))
                    .w_full()
                    .text_center()
                    .truncate()
                    .when(current, |el| el.text_color(rgb(INK)))
                    .child(match layout.and_then(|row| row.note.as_ref()) {
                        Some(note) => format!("Page {} · {note}", i + 1),
                        None => format!("Page {}", i + 1),
                    }),
            )
            .child(output.flex_none());
        if let Some(seam) = seam {
            let rows = seam.rows;
            let (asset, caption, color) = if rows > 0 {
                (
                    "layers",
                    format!("Next page repeats these last {rows} rows"),
                    0xe3b341,
                )
            } else {
                (
                    "check",
                    "Clean cut: the next page starts right below".into(),
                    MUTED,
                )
            };
            item = item.child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .text_size(px(11.02))
                    .line_height(px(13.))
                    .text_color(rgb(color))
                    .child(icon(asset, color, 13.))
                    .child(caption),
            );
        }
        item
    }
    pub(super) fn editor_pane(&self, middle: f32, narrow: bool, cx: &Context<Self>) -> Div {
        let ed = &self.ui.editor;
        let count = self.ui.count;
        let content = middle - 2. - RAIL;
        let original = device_profiles::is_original(&self.settings.device);
        let mut main = col().relative().flex_1().min_w_0().gap_0();
        if let Some(strip) = &ed.original {
            main = main.bg(black()).child(strip.pages(ed, content));
        } else if count == 0 {
            if self.ui.preview_error.is_none() {
                if original {
                    main = main.bg(black()).child(
                        col()
                            .w_full()
                            .items_center()
                            .py(px(24.))
                            .gap_1()
                            .text_color(rgb(MUTED))
                            .child(illustrations::loader(self.sprite_time(), 120.))
                            .child("Opening the pages…"),
                    );
                } else {
                    main = main.child(
                        row()
                            .mx(px(PAD))
                            .mt(px(if self.ui.compare { 36. } else { 62. }))
                            .justify_center()
                            .min_h(px(120.))
                            .border_1()
                            .border_color(rgb(THIRD))
                            .bg(rgb(DARK))
                            .text_color(rgb(MUTED))
                            .text_size(px(12.325))
                            .child("Preparing the chapter…"),
                    );
                }
            }
        } else {
            let mut pages = div()
                .relative()
                .w(px(content))
                .h(px(ed.canvas_height(count)));
            for i in ed.visible.clone() {
                pages = pages.child(self.preview_row(i, content, cx));
                if self.ui.compare {
                    pages = pages.children(self.source_cell(i, content, cx));
                }
            }
            main = main
                .child(
                    div()
                        .id("reader-preview")
                        .debug_selector(|| "editor-pages".into())
                        .track_scroll(&ed.rows)
                        .overflow_y_scroll()
                        .flex_1()
                        .min_h_0()
                        .when(cfg!(target_os = "linux"), |e| e.line_height(px(46.3)))
                        .child(pages.line_height(relative(1.5))),
                )
                .child(div().absolute().inset_0().child(styled_scrollbar(
                    Scrollbar::vertical(&ed.rows).id("pages-scroll"),
                )));
        }
        if !original {
            main = main
                .child(self.comparison_header())
                .child(self.compare_toggle(cx));
        }
        col()
            .gap_0()
            .min_w_0()
            .flex_1()
            .mb(px(LOWER_GAP))
            .border_1()
            .border_color(rgb(THIRD))
            .rounded(px(12.))
            .overflow_hidden()
            .child(self.editor_toolbar(narrow, cx))
            .when_some(self.ui.preview_error.as_ref(), |el, error| {
                // Keep the warning above the entire editor body. In the
                // scrolling pane the fixed comparison controls cover it.
                el.child(
                    div()
                        .id("editor-warning")
                        .debug_selector(|| "editor-warning".into())
                        .role(Role::Button)
                        .aria_label(format!("{error} Retry preview"))
                        .tooltip(tip("Retry preview"))
                        .tab_index(0)
                        .focus_visible(button::focus_outline)
                        .flex_none()
                        .w_full()
                        .my(px(10.))
                        .rounded(px(13.))
                        .px(px(14.))
                        .py(px(10.))
                        .border_1()
                        .border_color(rgba(0xf0787866))
                        .bg(rgba(0xf078781a))
                        .text_color(rgb(0xf07878))
                        .text_size(px(12.47))
                        .line_height(px(15.))
                        .cursor_pointer()
                        .child(error.clone())
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.reset_preview();
                            cx.notify()
                        })),
                )
            })
            .child(
                row()
                    .min_h_0()
                    .flex_1()
                    .gap_0()
                    .items_stretch()
                    .child(self.thumbnail_rail(cx))
                    .child(main),
            )
    }
}

fn region_box([x, y, w, h]: [f32; 4]) -> Div {
    div()
        .absolute()
        .left(relative(x))
        .top(relative(y))
        .w(relative(w))
        .h(relative(h))
}

fn shade_outside(art: Div, [x, y, w, h]: [f32; 4], opacity: u32) -> Div {
    art.children(
        [
            [0., 0., 1., y],
            [0., y + h, 1., 1. - y - h],
            [0., y, x, h],
            [x + w, y, 1. - x - w, h],
        ]
        .into_iter()
        .filter(|&[_, _, w, h]| w > 0. && h > 0.)
        .map(move |rect| region_box(rect).bg(rgba(opacity))),
    )
}

fn region_mark(page: usize, bounds: [f32; 4], active: bool) -> Div {
    region_box(bounds)
        .debug_selector(move || format!("source-mark-{}", page + 1))
        .when(active, |e| e.border_2().border_color(rgb(INK)))
        .when(!active, |e| {
            e.border_1().border_dashed().border_color(rgba(0xffffffb3))
        })
        .child(
            div()
                .absolute()
                .left(px(4.))
                .top(px(4.))
                .min_w(px(20.))
                .px(px(6.))
                .py(px(1.))
                .text_size(px(10.44))
                .line_height(px(15.66))
                .text_center()
                .rounded_full()
                .bg(if active { rgb(INK) } else { rgba(0x000000bf) })
                .text_color(rgb(if active { DARK } else { INK }))
                .child((page + 1).to_string()),
        )
}

#[cfg(test)]
mod tests {
    use super::visible;
    #[test]
    fn page_windows_are_bounded_on_long_chapters() {
        assert_eq!(visible(0., 720., 600., 4000), 0..3);
        assert_eq!(visible(600000., 720., 600., 4000), 999..1003);
        assert_eq!(visible(2399400., 720., 600., 4000), 3998..4000);
        assert_eq!(visible(100., 720., 132., 0), 0..0);
    }
}
