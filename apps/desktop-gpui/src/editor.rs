//! Visible reader pages and the thumbnail rail share one immutable conversion
//! plan. The render queue has a single in-flight page. After it finishes the
//! next job is chosen from the current viewport, never an old scroll position.
use super::*;
use std::{collections::BTreeMap, ops::Range};

use preview::{Art, rules::Zoom};

enum Tile {
    Full(preview::Frame),
    Thumbnail(pipeline::PreviewImage),
    Artwork(Art, pipeline::PreviewImage),
}

struct PageImages {
    key: String,
    crop: library::CropRect,
    reader: Arc<Image>,
    region: Option<converter::plan::SourceRegion>,
}
#[derive(Default)]
pub(super) struct Editor {
    sheet: Option<Arc<preview::Sheet>>,
    chapter: String,
    pages: BTreeMap<usize, PageImages>,
    artwork: BTreeMap<Art, (Arc<Image>, f32)>,
    thumbs: BTreeMap<usize, Arc<Image>>,
    retired: Vec<Arc<Image>>,
    work: Option<Task<()>>,
    rows: ScrollHandle,
    rail: ScrollHandle,
    grid: ScrollHandle,
    visible: Range<usize>,
    small: Range<usize>,
    row_height: f32,
    page_width: f32,
    columns: usize,
    overview: bool,
    zoom: Zoom,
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
    pub(super) fn ready(&self) -> bool {
        self.sheet.is_some()
    }
    pub(super) fn clear(&mut self) {
        self.sheet = None;
        self.work = None;
        self.overview = false;
        self.visible = 0..0;
        self.small = 0..0;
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
    pub(super) fn remove_page(&mut self, index: usize) {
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
        if let Some(thumb) = frame.thumb
            && let Some(old) = self.thumbs.insert(index, image_from_preview(thumb))
        {
            self.retired.push(old);
        }
        let images = PageImages {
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
        if let Some(sheet) = &self.sheet {
            self.artwork.retain(|art, (image, _)| {
                let keep = match *art {
                    Art::Piece(i) => i == page,
                    Art::Original(i) => {
                        let group = &sheet.rows[i].group;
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
            if self.small.contains(i) || self.visible.contains(i) || *i == page {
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
    pub(super) fn start_editor(&mut self, mut frame: preview::Frame, key: String) {
        let ed = &mut self.ui.editor;
        ed.sheet = frame.sheet.take();
        ed.chapter = key;
        ed.accept(frame);
        ed.follow = true;
        self.current_images();
    }
    fn current_images(&mut self) {
        let ed = &self.ui.editor;
        let Some(p) = ed.pages.get(&self.ui.page) else {
            self.preview = None;
            self.ui.crop_key = None;
            self.crop = Default::default();
            return;
        };
        self.preview = Some(p.reader.clone());
        self.crop = p.crop;
        let chapter = &ed.chapter;
        if self
            .ui
            .crop_key
            .as_ref()
            .is_none_or(|(c, k)| c != chapter || k != &p.key)
        {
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
        let missing = |i: &usize| {
            !ed.pages.contains_key(i) || (compare && !ed.artwork.contains_key(&artwork(*i)))
        };
        let full = std::iter::once(active)
            .chain(ed.visible.clone())
            .filter(missing)
            .min_by_key(|i| i.abs_diff(active));
        let Some(index) = full.or_else(|| ed.small.clone().find(|i| !ed.thumbs.contains_key(i)))
        else {
            return;
        };
        let art = (full.is_some() && ed.pages.contains_key(&index)).then(|| artwork(index));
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
                        s.ui.editor.thumbs.insert(index, image_from_preview(thumb));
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
        if device_profiles::is_original(&self.settings.device) {
            return;
        }
        let narrow = w < 1080.;
        let (_, canvas, _) = self.ui.split.layout.widths(w);
        let pane = (canvas - 84. - 44. - if self.ui.compare { 22. } else { 0. })
            / if self.ui.compare { 2. } else { 1. };
        let area = (h - 83. - 56. - 42. - if narrow { 50. } else { 0. }).max(120.);
        let n = self.ui.count;
        let ed = &mut self.ui.editor;
        if ed.jump.is_none() {
            let field = cx.new(|cx| InputState::new(window, cx));
            cx.subscribe_in(&field, window, |s, f, event: &InputEvent, window, cx| {
                if s.page == Export
                    && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        if let Ok(n) = f.read(cx).value().trim().parse::<usize>() {
                            s.jump_preview(n.saturating_sub(1).min(s.ui.count.saturating_sub(1)));
                        }
                        window.focus(&s.reader_focus, cx);
                    }
                    s.ui.editor.displayed = None;
                    cx.notify();
                }
            })
            .detach();
            ed.jump = Some(field);
        }
        let Some((width, height)) = self.ui.dimensions else {
            return;
        };
        if narrow && self.ui.tab != 0 {
            return;
        }
        let ratio = width as f32 / height.max(1) as f32;
        let page_width = match ed.zoom {
            Zoom::Fit => pane.min((area - 100.).max(120.) * ratio),
            Zoom::Width => pane,
            Zoom::Custom(p) => width as f32 * p as f32 / 100.,
        }
        .max(32.);
        let stride = page_width / ratio + 80.;
        if ed.row_height != stride {
            ed.follow = true;
        }
        ed.row_height = stride;
        ed.page_width = page_width;
        let offset = ed.rows.offset();
        let mut y = -f32::from(offset.y);
        if ed.follow {
            y = (self.ui.page as f32 * stride).min((n as f32 * stride - area).max(0.));
            ed.rows.set_offset(point(px(0.), px(-y)));
            ed.follow = false;
        } else if ed.last_top != y && self.drag.is_none() && !self.ui.controls.manual {
            let current = if y > 0. && y + area + 2. >= n as f32 * stride {
                n.saturating_sub(1)
            } else {
                ((y + 34.) / stride) as usize
            };
            if current != self.ui.page && current < n {
                self.ui.page = current;
                self.current_images();
            }
        }
        let ed = &mut self.ui.editor;
        ed.last_top = y;
        ed.visible = visible(y, area, stride, n);
        if ed.displayed != Some(self.ui.page) {
            ed.displayed = Some(self.ui.page);
            if let Some(jump) = &ed.jump {
                jump.update(cx, |field, cx| {
                    field.set_value((self.ui.page + 1).to_string(), window, cx)
                });
            }
            let t = self.ui.page as f32 * 132.;
            let top = -f32::from(ed.rail.offset().y);
            if t < top || t + 132. > top + area {
                ed.rail
                    .set_offset(point(px(0.), px(-(t - area / 2. + 66.).max(0.))));
            }
        }
        ed.columns = (((w * 0.94).min(1100.) - 32.) / 124.).floor().max(1.) as usize;
        ed.small = if ed.overview {
            let range = visible(
                -f32::from(ed.grid.offset().y),
                h * 0.88,
                192.,
                n.div_ceil(ed.columns),
            );
            range.start * ed.columns..(range.end * ed.columns).min(n)
        } else {
            visible(-f32::from(ed.rail.offset().y), area, 132., n)
        };
        ed.keep_visible(self.ui.page);
        self.page_job(cx);
    }
}
impl Point {
    fn thumb(&self, i: usize, large: bool, cx: &Context<Self>) -> Stateful<Div> {
        let (w, h) = if large { (88., 146.) } else { (56., 91.) };
        let active = self.ui.page == i;
        col()
            .id(("preview-thumb", i))
            .debug_selector(move || format!("thumb-{}", i + 1))
            .gap_1()
            .h(px(if large { 184. } else { 128. }))
            .items_center()
            .justify_center()
            .cursor_pointer()
            .rounded(px(8.))
            .border_1()
            .border_color(if active {
                rgb(INK).into()
            } else {
                transparent_black()
            })
            .when(active, |el| el.bg(rgb(SUB)).text_color(rgb(LIGHT)))
            .hover(|el| el.bg(rgb(SUB)))
            .child(
                div()
                    .w(px(w))
                    .h(px(h))
                    .bg(rgb(THIRD))
                    .rounded(px(3.))
                    .overflow_hidden()
                    .when_some(self.ui.editor.thumbs.get(&i), |a, thumb| {
                        a.bg(white()).child(
                            img(thumb.clone())
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        )
                    }),
            )
            .child((i + 1).to_string())
            .on_click(cx.listener(move |s, _, _, cx| {
                s.jump_preview(i);
                cx.notify();
            }))
    }
    pub fn editor_overview(&self, cx: &Context<Self>) -> Option<Div> {
        let ed = &self.ui.editor;
        if !ed.overview {
            return None;
        }
        let count = self.ui.count;
        let columns = ed.columns.max(1);
        let mut grid = div()
            .relative()
            .w_full()
            .h(px(192. * count.div_ceil(columns) as f32));
        for i in ed.small.clone() {
            grid = grid.child(
                div()
                    .absolute()
                    .w(relative(1. / columns as f32))
                    .px_1()
                    .left(relative((i % columns) as f32 / columns as f32))
                    .top(px((i / columns) as f32 * 192.))
                    .child(self.thumb(i, true, cx)),
            );
        }
        let close = button(cx, "Close", false, |s, _| {
            s.close_overview();
        })
        .debug_selector(|| "overview-close".into());
        let panel = col()
            .id("overview")
            .occlude()
            .w(relative(0.94))
            .max_w(px(1100.))
            .max_h(relative(0.88))
            .rounded(px(18.))
            .p_4()
            .bg(rgb(BG))
            .child(
                row()
                    .justify_between()
                    .child(label("Overview"))
                    .child(close),
            )
            .child(
                div()
                    .id("overview-grid")
                    .track_scroll(&ed.grid)
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(grid),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("close-overview")
                        .occlude()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x000000bf))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.close_overview();
                            cx.notify();
                        })),
                )
                .child(panel),
        )
    }
    fn source_cell(&self, i: usize, content: f32, cx: &Context<Self>) -> Option<Div> {
        let ed = &self.ui.editor;
        let layout = ed.sheet.as_ref()?.rows.get(i)?;
        let group = &layout.group;
        if group.start.max(ed.visible.start) != i {
            return None;
        }
        let active = self.ui.page;
        let editing = self.ui.controls.manual && group.contains(&active);
        let key = layout.art(if editing { active } else { i }, editing);
        let (source, ratio) = ed.artwork.get(&key)?;
        let width = ed.page_width.min((ed.row_height - 80.) * ratio);
        let height = width / ratio;
        let top = group.start as f32 * ed.row_height + 40.;
        let y = if group.len() == 1 {
            top + (ed.row_height - 80. - height) / 2.
        } else {
            (ed.last_top + 10.).clamp(top, (group.end - 1) as f32 * ed.row_height + 40.)
        };
        let mut art = if editing {
            self.crop_editor(source.clone(), *ratio, width, cx)
                .debug_selector(|| "preview-crop".into())
        } else {
            div()
                .relative()
                .w(px(width))
                .h(px(height))
                .child(img(source.clone()).size_full())
        };
        if !editing {
            for (&page, images) in ed.pages.range(group.clone()) {
                if let Some(region) = images.region.filter(|r| !r.is_whole()) {
                    let [x, y, w, h] = region.page;
                    art = art.child(
                        div()
                            .absolute()
                            .debug_selector(move || format!("source-mark-{}", page + 1))
                            .left(relative(x))
                            .top(relative(y))
                            .w(relative(w))
                            .h(relative(h))
                            .border_1()
                            .border_color(rgba(0x00000066))
                            .when(page == active, |el| {
                                el.border_2().border_color(rgb(INK)).bg(rgba(0xac908024))
                            }),
                    );
                }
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
        let height = ed.row_height - 80.;
        let current = i == self.ui.page;
        let page = ed.pages.get(&i);
        let layout = ed.sheet.as_ref().and_then(|sheet| sheet.rows.get(i));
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
            .border_color(rgb(if current { INK } else { SUB }))
            .bg(rgb(DARK));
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
                    .bg(rgba(0xe3b34147)),
            );
        }
        let mut item = col()
            .absolute()
            .right(px(22.))
            .w(px(pane_width))
            .top(px(i as f32 * ed.row_height))
            .h(px(ed.row_height))
            .items_center()
            .gap_2()
            .pt(px(12.))
            .text_size(px(12.))
            .child(
                div()
                    .h(px(20.))
                    .line_height(px(20.))
                    .w_full()
                    .text_center()
                    .truncate()
                    .when(current, |el| el.text_color(rgb(LIGHT)))
                    .child(match layout.and_then(|row| row.note.as_ref()) {
                        Some(note) => format!("Page {} · {note}", i + 1),
                        None => format!("Page {}", i + 1),
                    }),
            )
            .child(output.flex_none());
        if let Some(seam) = seam {
            let rows = seam.rows;
            item = item.child(if rows > 0 {
                format!("{rows} rows repeat on the next page")
            } else {
                "Clean cut, the next page starts right below".into()
            });
        }
        item
    }
    pub(super) fn editor_pane(&self, middle: f32, narrow: bool, cx: &Context<Self>) -> Div {
        let ed = &self.ui.editor;
        let count = self.ui.count;
        let field = div()
            .w(px(66.))
            .debug_selector(|| "page-jump".into())
            .when_some(ed.jump.as_ref(), |el, f| el.child(Input::new(f)));
        let mut toolbar = row()
            .h(px(56.))
            .flex_none()
            .w_full()
            .px_3()
            .bg(rgb(DARK))
            .gap_2()
            .child("Page")
            .child(field)
            .child(format!("/ {count}"))
            .child(
                button(cx, "‹", false, |s, _| s.move_preview(false))
                    .debug_selector(|| "preview-previous".into())
                    .px_2(),
            )
            .child(
                button(cx, "›", false, |s, _| s.move_preview(true))
                    .debug_selector(|| "preview-next".into())
                    .px_2(),
            )
            .child(div().flex_1());
        if self.ui.compare && self.ui.controls.manual && narrow && self.ui.crop_key.is_some() {
            toolbar = toolbar.child(button(cx, "Apply crop", true, |s, _| {
                s.apply_crop(Some(s.crop))
            }));
        }
        let zoom = match ed.zoom {
            Zoom::Fit => "Fit page".to_string(),
            Zoom::Width => "Fit width".to_string(),
            Zoom::Custom(p) => format!("{p}%"),
        };
        let increment = |more: bool| {
            move |s: &mut Point, _: &mut Context<Point>| {
                let e = &mut s.ui.editor;
                let base = s.ui.dimensions.unwrap_or((480, 800)).0.max(1) as f32;
                let p = (100. * e.page_width / base).round() as i32 + if more { 25 } else { -25 };
                e.zoom = Zoom::Custom(
                    p.clamp(Zoom::MIN_PERCENT as i32, Zoom::MAX_PERCENT as i32) as u16
                );
            }
        };
        toolbar = toolbar
            .child(button(cx, "−", false, increment(false)).px_2())
            .child(
                button(cx, zoom, false, |s, _| {
                    let e = &mut s.ui.editor;
                    e.zoom = if e.zoom == Zoom::Fit {
                        Zoom::Width
                    } else {
                        Zoom::Fit
                    };
                })
                .px_3()
                .debug_selector(|| "preview-fit".into()),
            )
            .child(
                button(cx, "+", false, increment(true))
                    .px_2()
                    .debug_selector(|| "preview-zoom".into()),
            );
        let mut rail = div().relative().w_full().h(px(count as f32 * 132.));
        if !ed.overview {
            for i in ed.small.clone() {
                rail = rail.child(
                    div()
                        .absolute()
                        .top(px(i as f32 * 132.))
                        .w_full()
                        .px(px(6.))
                        .child(self.thumb(i, false, cx)),
                );
            }
        }
        let sidebar = col()
            .gap_0()
            .flex_none()
            .w(px(84.))
            .border_r_1()
            .border_color(rgb(SUB))
            .text_size(px(12.))
            .child(
                div()
                    .id("rail")
                    .track_scroll(&ed.rail)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(rail),
            )
            .child(
                button(cx, "Overview", false, |s, _| s.ui.editor.overview = true)
                    .debug_selector(|| "preview-overview".into())
                    .h(px(30.))
                    .px_1()
                    .rounded_md()
                    .text_size(px(12.))
                    .m_1(),
            );
        let dims = self.ui.dimensions.unwrap_or_default();
        let compare = button(cx, "Compare", self.ui.compare, |s, _| {
            s.ui.compare ^= true;
            s.ui.editor.follow = true;
            s.ui.editor.work = None;
        })
        .debug_selector(|| "preview-compare".into())
        .text_size(px(12.))
        .h(px(25.))
        .rounded_t_none()
        .rounded_b_lg();
        let header = row()
            .h(px(42.))
            .flex_none()
            .text_size(px(12.))
            .w_full()
            .gap_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_center()
                    .truncate()
                    .when(self.ui.compare, |el| el.child("Source artwork")),
            )
            .child(div().h_full().child(compare))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_center()
                    .truncate()
                    .child(format!("Reader result · {} × {}", dims.0, dims.1)),
            );
        let content = (middle - 84.).max(
            44. + if self.ui.compare {
                ed.page_width * 2. + 22.
            } else {
                ed.page_width
            },
        );
        let mut pages = div()
            .relative()
            .w(px(content))
            .h(px(ed.row_height * count as f32));
        for i in ed.visible.clone() {
            pages = pages.child(self.preview_row(i, content, cx));
            if self.ui.compare {
                pages = pages.children(self.source_cell(i, content, cx));
            }
        }
        let mut main = col().flex_1().min_w_0().gap_0().child(header);
        if let Some(error) = &self.ui.preview_error {
            main = main
                .child(error.clone())
                .child(button(cx, "Retry preview", false, |s, _| s.reset_preview()));
        } else if count == 0 {
            main = main.child(div().text_center().child(if self.export_keys.is_empty() {
                "Select chapters to preview"
            } else {
                "Rendering preview…"
            }));
        } else {
            main = main.child(
                div()
                    .id("reader-preview")
                    .debug_selector(|| "editor-pages".into())
                    .track_scroll(&ed.rows)
                    .overflow_scroll()
                    .flex_1()
                    .min_h_0()
                    .child(pages),
            );
        }
        col().gap_0().min_w_0().flex_1().child(toolbar).child(
            row()
                .min_h_0()
                .flex_1()
                .gap_0()
                .items_stretch()
                .child(sidebar)
                .child(main),
        )
    }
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
