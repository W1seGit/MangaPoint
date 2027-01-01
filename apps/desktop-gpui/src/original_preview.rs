//! Continuous original-quality export preview. Keep only visible files and
//! one neighbor on either side. The narrow rail shares visible image assets
//! and requests small thumbnails for other rows on a background executor.
use super::*;

pub(super) struct Strip {
    listing: Arc<preview::Originals>,
    pub(super) full: BTreeMap<usize, Arc<RenderImage>>,
    failed: BTreeSet<usize>,
    failed_thumbs: BTreeSet<usize>,
}

impl Strip {
    pub(super) fn failed(&self, i: usize) -> bool {
        self.failed.contains(&i) || (!self.full.contains_key(&i) && self.failed_thumbs.contains(&i))
    }

    fn page(&self, y: f32, width: f32) -> usize {
        self.listing
            .edges
            .partition_point(|&e| e * width <= y)
            .saturating_sub(1)
            .min(self.listing.edges.len().saturating_sub(2))
    }

    pub(super) fn pages(&self, ed: &Editor, available: f32) -> Div {
        let width = ed.page_width;
        let edges = &self.listing.edges;
        let left = ((available - width) * 0.5).max(0.);
        let mut pages = div()
            .relative()
            .w(px(available.max(width)))
            .h(px(width * edges[edges.len() - 1]))
            .flex_none();
        for i in ed.visible.clone() {
            // Round shared edges, not heights, to avoid a one-pixel seam.
            let top = (width * edges[i]).round();
            let bottom = (width * edges[i + 1]).round();
            let mut row = div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(bottom - top))
                .debug_selector(move || format!("original-page-{}", i + 1));
            let error = move || {
                div()
                    .p(px(24.))
                    .text_center()
                    .text_color(rgb(MUTED))
                    .text_size(px(12.3))
                    .line_height(px(18.))
                    .child(format!("Page {} could not be shown.", i + 1))
            };
            if let Some(image) = self.full.get(&i) {
                row = row.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Fill)
                        .with_fallback(move || error().into_any_element()),
                );
            } else if self.failed.contains(&i) {
                row = row.child(error());
            }
            pages = pages.child(row);
        }
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("original-strip")
                    .debug_selector(|| "editor-pages".into())
                    .size_full()
                    .track_scroll(&ed.rows)
                    .overflow_scroll()
                    .when(cfg!(target_os = "linux"), |e| e.line_height(px(46.3)))
                    .child(pages),
            )
            .child(div().absolute().inset_0().child(styled_scrollbar(
                Scrollbar::new(&ed.rows).id("original-scroll"),
            )))
    }
}

impl Point {
    pub(in crate::workspace) fn start_originals(&mut self, listing: preview::Originals) {
        self.ui.count = listing.edges.len() - 1;
        self.ui.page = self
            .ui
            .editor
            .retry_page
            .take()
            .unwrap_or_default()
            .min(self.ui.count.saturating_sub(1));
        self.ui.editor.follow = true;
        self.ui.editor.rows.set_offset(point(px(0.), px(0.)));
        self.ui.editor.rail.set_offset(point(px(0.), px(0.)));
        self.ui.editor.original = Some(Strip {
            listing: Arc::new(listing),
            full: Default::default(),
            failed: Default::default(),
            failed_thumbs: Default::default(),
        });
    }

    pub(super) fn layout_originals(&mut self, available: f32, area: f32) {
        let ed = &mut self.ui.editor;
        let Some(strip) = &mut ed.original else {
            return;
        };
        let width = match ed.zoom {
            Zoom::Fit => available.min(800.),
            Zoom::Width => available,
            Zoom::Custom(p) => 8. * p as f32,
        };
        let edges = &strip.listing.edges;
        let n = edges.len() - 1;
        let max = (width * edges[n] - area).max(0.);
        let offset = ed.rows.offset();
        let mut y = (-f32::from(offset.y)).clamp(0., max);
        if std::mem::take(&mut ed.follow) {
            y = (edges[self.ui.page] * width).min(max);
            ed.rows.set_offset(point(offset.x, px(-y)));
        } else if ed.last_top != y || ed.page_width != width || ed.area != area {
            self.ui.page = strip.page(y + area * 0.3, width);
        }
        ed.area = area;
        ed.page_width = width;
        ed.last_top = y;
        ed.visible =
            strip.page(y, width).saturating_sub(1)..(strip.page(y + area, width) + 2).min(n);
        strip.full.retain(|i, image| {
            if ed.visible.contains(i) {
                return true;
            }
            ed.retired.push(image.clone());
            false
        });
        self.preview = strip.full.get(&self.ui.page).cloned();
    }

    pub(super) fn original_job(&mut self, cx: &mut Context<Self>) {
        let ed = &mut self.ui.editor;
        let Some(strip) = &ed.original else { return };
        if ed.work.is_some() {
            return;
        }
        let page = self.ui.page;
        let full = ed
            .visible
            .clone()
            .filter(|i| !strip.full.contains_key(i) && !strip.failed.contains(i))
            .min_by_key(|i| i.abs_diff(page));
        let Some(i) = full.or_else(|| {
            ed.rail_items.clone().find(|i| {
                !ed.thumbs.contains_key(i)
                    && !strip.failed_thumbs.contains(i)
                    && !strip.full.contains_key(i)
                    && !strip.failed.contains(i)
            })
        }) else {
            return;
        };
        let listing = strip.listing.clone();
        let renderer = cx.svg_renderer();
        ed.work = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if full.is_some() {
                        let page = listing.page(i)?;
                        let format =
                            ImageFormat::from_mime_type(page.mime).unwrap_or(ImageFormat::Png);
                        Image::from_bytes(format, page.bytes).to_image_data(renderer)
                    } else {
                        listing.thumbnail(i)
                    }
                })
                .await;
            let _ = view.update(cx, |s, cx| {
                let ed = &mut s.ui.editor;
                ed.work = None;
                let Some(strip) = &mut ed.original else {
                    return;
                };
                match result {
                    Ok(picture) if full.is_some() => {
                        strip.full.insert(i, picture);
                    }
                    Ok(picture) => {
                        ed.thumbs.insert(i, picture);
                    }
                    Err(_) if full.is_some() => {
                        strip.failed.insert(i);
                    }
                    // A thumbnail decoder error must not prevent GPUI from
                    // attempting the original file when it comes into view.
                    Err(_) => {
                        strip.failed_thumbs.insert(i);
                    }
                }
                cx.notify()
            });
        }));
    }
}

#[cfg(test)]
impl Point {
    pub(crate) fn preview_cache_counts(&self) -> (usize, usize) {
        let ed = &self.ui.editor;
        (ed.original.as_ref().unwrap().full.len(), ed.thumbs.len())
    }
}
