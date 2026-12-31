//! Visible reader pages and the thumbnail rail share one immutable conversion
//! plan. The render queue has a single in-flight page. After it finishes the
//! next job is chosen from the current viewport, never an old scroll position.
use super::*;
use std::{collections::BTreeMap, ops::Range};

#[rustfmt::skip]
#[allow(dead_code)]
#[path="../../../crates/ui/src/logic/preview.rs"]
mod rules;
use rules::Zoom;

enum Tile {
    Full(preview::Frame),
    Thumbnail(pipeline::PreviewImage),
}

struct PageImages {
    key: String,
    crop: library::CropRect,
    reader: Arc<Image>,
    source: Option<(Arc<Image>, f32)>,
}
#[derive(Default)]
pub(super) struct Editor {
    sheet: Option<Arc<preview::Sheet>>,
    chapter: String,
    pages: BTreeMap<usize, PageImages>,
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
        for page in std::mem::take(&mut self.pages).into_values() {
            self.retire(page);
        }
    }
    fn retire(&mut self, p: PageImages) {
        self.retired.push(p.reader);
        if let Some((image, _)) = p.source {
            self.retired.push(image);
        }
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
        let source = frame.source.map(|s| {
            let ratio = s.width as f32 / s.height.max(1) as f32;
            (image_from_preview(s), ratio)
        });
        let images = PageImages {
            key: frame.key,
            crop: frame.crop,
            reader: image_from_preview(frame.output),
            source,
        };
        if let Some(old) = self.pages.insert(index, images) {
            self.retire(old);
        }
    }
    fn keep_visible(&mut self, page: usize) {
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
            self.source = None;
            self.ui.crop_key = None;
            self.crop = Default::default();
            return;
        };
        self.preview = Some(p.reader.clone());
        self.source = p.source.clone();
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
        let missing = |i: &usize| {
            ed.pages
                .get(i)
                .is_none_or(|p| compare && p.source.is_none())
        };
        let full = std::iter::once(active)
            .chain(ed.visible.clone())
            .filter(missing)
            .min_by_key(|i| i.abs_diff(active));
        let Some(index) = full.or_else(|| ed.small.clone().find(|i| !ed.thumbs.contains_key(i)))
        else {
            return;
        };
        let draft = (index == active && self.ui.crop_key.is_some()).then_some(self.crop);
        let generation = self.ui.generation;
        ed.work = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if full.is_some() {
                        sheet.draw(index, compare, draft).map(Tile::Full)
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
        let canvas = if narrow {
            w
        } else {
            w - 2. * (w * 0.215).clamp(280., 360.)
        };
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
        } else if ed.last_top != y && self.drag.is_none() {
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
    fn preview_row(&self, i: usize, content: f32, cx: &Context<Self>) -> Div {
        let ed = &self.ui.editor;
        let width = ed.page_width;
        let height = ed.row_height - 80.;
        let current = i == self.ui.page;
        let page = ed.pages.get(&i);
        let mut panes = row()
            .gap(px(22.))
            .justify_center()
            .w_full()
            .h(px(height))
            .flex_none();
        if self.ui.compare {
            let mut pane = div()
                .w(px(width))
                .h_full()
                .flex()
                .items_center()
                .justify_center();
            if let Some((source, ratio)) = page.and_then(|p| p.source.clone()) {
                let size = width.min(height * ratio);
                if current {
                    pane = pane.child(self.crop_editor(source, ratio, size, cx));
                } else {
                    pane = pane.child(img(source).w(px(size)).h(px(size / ratio)));
                }
            }
            panes = panes.child(pane);
        }
        let mut output = div()
            .relative()
            .w(px(width))
            .h_full()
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
        let seam = ed.sheet.as_ref().and_then(|sheet| sheet.overlap(i));
        if let Some(rows) = seam.filter(|rows| *rows > 0) {
            let ratio = rows as f32 / self.ui.dimensions.unwrap().1.max(1) as f32;
            output = output.child(
                div()
                    .absolute()
                    .w_full()
                    .bottom_0()
                    .h(relative(ratio.min(1.)))
                    .bg(rgba(0xe3b34147)),
            );
        }
        let mut item = col()
            .absolute()
            .left_0()
            .w(px(content))
            .top(px(i as f32 * ed.row_height))
            .h(px(ed.row_height))
            .items_center()
            .gap_2()
            .pt_2()
            .text_size(px(12.))
            .child(format!("Page {}", i + 1))
            .child(panes.child(output));
        if let Some(rows) = seam {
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
        if self.ui.compare && narrow && self.ui.crop_key.is_some() {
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
                    .when(self.ui.compare, |el| {
                        el.child("Source section · drag to crop")
                    }),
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
