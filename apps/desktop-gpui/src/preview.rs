//! A single prepared chapter per export workspace. All locking, file checks,
//! decoding, planning and rasterization happen on background workers.
use anyhow::{Context, Result, ensure};
use converter::ProcessOptions;
use gpui::RenderImage;
use library::{CropOverrides, CropRect};
use pipeline::preview::{preview_gray, shrink_source, thumbnail_gray};
use pipeline::{
    PreviewImage,
    preview_cache::{fingerprint_of, shape_options, stamp_files},
};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[rustfmt::skip]
#[allow(dead_code)]
#[path="../../../crates/ui/src/logic/preview.rs"]
pub mod rules;
use converter::plan::{Part, Source, SourceRegion};
use rules::{PageSlot, SlotPart};

/// Whole images are shared across adjacent pages, while a crop is always
/// measured against the selected piece, including rotated and zoomed pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd)]
pub enum Art {
    Original(usize),
    Piece(usize),
}
pub struct Row {
    pub source: Source,
    pub group: std::ops::Range<usize>,
    pub note: Option<String>,
    pub seam: Option<rules::Seam>,
    pub partial: bool,
}
impl Row {
    pub fn image(&self) -> Option<usize> {
        match self.source {
            Source::Image { index, .. } => Some(index),
            Source::Strip { .. } => None,
        }
    }

    pub fn art(&self, index: usize, editing: bool) -> Art {
        if editing && self.partial {
            Art::Piece(index)
        } else {
            Art::Original(self.group.start)
        }
    }
}

fn layout(plan: &converter::plan::ChapterPlan, screen_height: u32) -> Vec<Row> {
    let slots: Vec<_> = plan
        .pages
        .iter()
        .map(|page| match page.source {
            Source::Strip { top, height } => PageSlot {
                part: SlotPart::Strip,
                image: None,
                top,
                height,
            },
            Source::Image { index, part } => PageSlot {
                image: Some(index),
                part: match part {
                    Part::Whole | Part::Rotated => SlotPart::Whole,
                    Part::Half(0) => SlotPart::Left,
                    Part::Half(_) => SlotPart::Right,
                    Part::Tile { .. } => SlotPart::Piece,
                },
                ..Default::default()
            },
        })
        .collect();
    let mut seams = rules::seams(&slots, screen_height);
    let mut rows = Vec::with_capacity(slots.len());
    for (start, end) in rules::groups(&slots) {
        for i in start..end {
            rows.push(Row {
                source: plan.pages[i].source,
                group: start..end,
                note: rules::part_note(&slots[i], i - start, end - start),
                seam: seams[i].take(),
                partial: matches!(plan.pages[i].source, Source::Image { part, .. } if part != Part::Whole),
            });
        }
    }
    rows
}

struct PreparedChapter {
    fingerprint: String,
    shape: ProcessOptions,
    pages: Arc<converter::Prepared>,
}

#[derive(Clone, Default)]
pub struct Cache {
    prepared: Arc<Mutex<Option<PreparedChapter>>>,
    revision: Arc<AtomicU64>,
}
/// Immutable plan shared by the visible rows and their navigator. Rendering a
/// neighbor never stamps the chapter again or takes the preparation lock.
pub struct Sheet {
    prepared: Arc<converter::Prepared>,
    plan: converter::plan::ChapterPlan,
    pub rows: Arc<[Row]>,
    opts: ProcessOptions,
    color: bool,
    chapter: String,
    crops: CropOverrides,
}

/// Supply display-ready pixels to GPUI. Replacing a visible page with an
/// encoded image would force another decode before it could be painted.
fn gray(image: converter::GrayImage) -> Arc<RenderImage> {
    let mut bgra = Vec::with_capacity(image.pixels.len() * 4);
    for shade in image.pixels {
        bgra.extend_from_slice(&[shade, shade, shade, 255]);
    }
    let pixels = image::RgbaImage::from_raw(image.width, image.height, bgra)
        .expect("converter image has one shade per pixel");
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

fn rgba(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

/// The color preview intentionally includes JPEG quantization. Preserve
/// the same preview quality as the rest of the pipeline.
fn color(image: PreviewImage) -> Result<Arc<RenderImage>> {
    let decoded = image::load_from_memory_with_format(&image.bytes, image::ImageFormat::Jpeg)?;
    Ok(rgba(decoded.into_rgba8()))
}

pub struct Frame {
    pub thumb: Arc<RenderImage>,
    pub index: usize,
    pub key: String,
    pub crop: CropRect,
    pub region: Option<SourceRegion>,
    pub output: Arc<RenderImage>,
}
pub struct Request {
    pub generation: u64,
    pub opts: ProcessOptions,
    pub chapter: String,
    pub crops: CropOverrides,
    pub sample: bool,
}
static SAMPLE: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
pub fn sample_bytes() -> Option<u64> {
    SAMPLE
        .get()
        .map(|pages| pages.iter().map(|p| p.len() as u64).sum())
}

/// Original-quality pages bypass conversion. Only their file names and
/// aspect ratios are needed to lay out an entire chapter.
pub struct Originals {
    files: Vec<PathBuf>,
    pub edges: Vec<f32>,
}

impl Originals {
    pub fn page(&self, i: usize) -> Result<PreviewImage> {
        let bytes = if self.files.is_empty() {
            SAMPLE
                .get()
                .and_then(|v| v.get(i))
                .context("No sample page")?
                .clone()
        } else {
            std::fs::read(self.files.get(i).context("No saved page")?)?
        };
        Ok(pipeline::preview::saved_image(bytes)?)
    }

    /// Rail-only pages get small textures. A visible page is decoded just
    /// once by GPUI and shared with its thumbnail.
    pub fn thumbnail(&self, i: usize) -> Result<Arc<RenderImage>> {
        let image = self.page(i)?;
        let tiny = image::load_from_memory(&image.bytes)?.thumbnail(112, 182);
        Ok(rgba(tiny.into_rgba8()))
    }
}

impl Cache {
    pub fn originals(
        &self,
        files: Vec<PathBuf>,
        sample: bool,
        generation: u64,
    ) -> Result<Originals> {
        let cancelled = || generation != self.revision.load(Ordering::Relaxed);
        let edges = if sample {
            let mut edges = vec![0.];
            for bytes in SAMPLE.get_or_init(pipeline::sample::sample_pages) {
                let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes))
                    .with_guessed_format()?
                    .into_dimensions()?;
                edges.push(*edges.last().unwrap() + h as f32 / w.max(1) as f32);
            }
            edges
        } else {
            crate::service::measure_pages(&files, cancelled)
        };
        ensure!(!cancelled(), "Preview cancelled");
        Ok(Originals { files, edges })
    }

    pub fn invalidate(&self) -> u64 {
        self.revision
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
    }
    pub fn prepare(&self, files: &[PathBuf], request: Request) -> Result<Arc<Sheet>> {
        let Request {
            generation,
            opts,
            chapter,
            crops,
            sample,
        } = request;
        let cancelled = || generation != self.revision.load(Ordering::Relaxed);
        let fingerprint = if sample {
            "sample".into()
        } else {
            ensure!(
                !files.is_empty(),
                "This chapter has no saved pages. Download it again."
            );
            fingerprint_of(&stamp_files(files).map_err(anyhow::Error::msg)?)
        };
        let shape = shape_options(&opts);
        // Serialize preparations, including those overtaken by a more recent edit.
        let mut cache = self.prepared.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(!cancelled(), "Preview cancelled");
        let prepared = if let Some(saved) = cache.as_ref()
            && saved.fingerprint == fingerprint
            && saved.shape == shape
        {
            saved.pages.clone()
        } else {
            *cache = None;
            let pages = if sample {
                // The original drawings use only grays. Keep them in memory and
                // out of the live library, even while experimenting with crops.
                let decoded = SAMPLE
                    .get_or_init(pipeline::sample::sample_pages)
                    .iter()
                    .map(|p| pipeline::decode_page(p))
                    .collect::<Result<Vec<_>, _>>()?;
                pipeline::preview::prepare_chapter_owned(decoded, &opts).prepared
            } else if opts.color {
                pipeline::prepare_chapter_color(files, &opts, 2)?.prepared
            } else {
                let mut decoded = Vec::with_capacity(files.len());
                for file in files {
                    ensure!(!cancelled(), "Preview cancelled");
                    decoded.push(pipeline::decode_page(&std::fs::read(file)?)?);
                }
                Arc::new(
                    converter::plan::prepare_owned(decoded, &opts, &cancelled)
                        .map_err(|_| anyhow::anyhow!("Preview cancelled"))?,
                )
            };
            *cache = Some(PreparedChapter {
                fingerprint,
                shape,
                pages: pages.clone(),
            });
            pages
        };
        ensure!(!cancelled(), "Preview cancelled");
        let plan = converter::plan::plan(&prepared, &opts);
        let color = opts.color && !sample;
        ensure!(!plan.pages.is_empty(), "No preview available");
        Ok(Arc::new(Sheet {
            prepared,
            rows: layout(&plan, opts.height).into(),
            plan,
            opts,
            color,
            chapter,
            crops,
        }))
    }
}

impl Sheet {
    pub fn dimensions(&self) -> (u32, u32) {
        (self.opts.width, self.opts.height)
    }

    pub fn pictures(&self) -> std::sync::Weak<converter::Prepared> {
        Arc::downgrade(&self.prepared)
    }

    /// Keep the same half or tile if possible. If a different number
    /// of pages precedes the current picture, follow its first row.
    pub fn position(&self, page: usize, anchor: Option<usize>) -> usize {
        let page = page.min(self.rows.len().saturating_sub(1));
        if let Some(image) = anchor
            && self.rows[page].image() != Some(image)
            && let Some(position) = self.rows.iter().position(|row| row.image() == Some(image))
        {
            return position;
        }
        page
    }

    pub fn is_strip(&self) -> bool {
        self.plan
            .pages
            .first()
            .is_some_and(|page| matches!(page.source, Source::Strip { .. }))
    }

    pub fn shading_samples(&self, index: usize) -> Vec<Arc<RenderImage>> {
        if self.color {
            return Vec::new();
        }
        self.plan.pages.get(index).map_or_else(Vec::new, |page| {
            pipeline::preview::shading_levels(&self.prepared, page, &self.opts)
                .iter()
                .map(|levels| gray(preview_gray(levels)))
                .collect()
        })
    }

    pub fn thumbnail(&self, index: usize) -> Result<Arc<RenderImage>> {
        let planned = self.plan.pages.get(index).context("No page to preview")?;
        let key = pipeline::crop_page_key(planned);
        let crop = self
            .crops
            .effective(&self.chapter, &key)
            .unwrap_or_default()
            .as_array();
        Ok(if self.color {
            let pixels =
                converter::plan::render_page_color(&self.prepared, planned, &self.opts, crop);
            color(pipeline::preview::color_to_thumbnail(&pixels))?
        } else {
            let pixels =
                converter::plan::render_page_cropped(&self.prepared, planned, &self.opts, crop);
            gray(thumbnail_gray(&preview_gray(&pixels)))
        })
    }
    pub fn artwork(&self, art: Art) -> Result<Arc<RenderImage>> {
        let (index, piece) = match art {
            Art::Original(i) => (i, false),
            Art::Piece(i) => (i, true),
        };
        let page = self.plan.pages.get(index).context("No source to preview")?;
        let prepared = &self.prepared;
        if self.color {
            let raw = if piece {
                converter::plan::page_source_color(prepared, page)
            } else {
                converter::plan::whole_source_color(prepared, page)
            };
            color(pipeline::preview::shrunk_color(raw))
        } else {
            let raw = if piece {
                converter::plan::page_source(prepared, page, &self.opts)
            } else {
                converter::plan::whole_source(prepared, page, &self.opts)
            };
            Ok(gray(shrink_source(raw)))
        }
    }
    pub fn draw(&self, page: usize, draft: Option<CropRect>) -> Result<Frame> {
        let count = self.plan.pages.len();
        let index = page.min(count.saturating_sub(1));
        let planned = self.plan.pages.get(index).context("No preview available")?;
        let key = pipeline::crop_page_key(planned);
        let crop = draft
            .or_else(|| self.crops.effective(&self.chapter, &key))
            .unwrap_or_default();
        let (output, thumb) = if self.color {
            let draw = pipeline::draw_color_page(
                &self.prepared,
                planned,
                &self.opts,
                crop.as_array(),
                true,
                false,
                false,
            );
            (
                color(draw.converted.context("Missing color preview")?)?,
                color(draw.thumbnail)?,
            )
        } else {
            let pixels = converter::plan::render_page_cropped(
                &self.prepared,
                planned,
                &self.opts,
                crop.as_array(),
            );
            let image = preview_gray(&pixels);
            let thumb = thumbnail_gray(&image);
            (gray(image), gray(thumb))
        };
        Ok(Frame {
            thumb,
            index,
            key,
            crop,
            region: converter::plan::source_region(&self.prepared, planned, &self.opts),
            output,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn assert_pixels(bitmap: &gpui::RenderImage, reference: &PreviewImage) {
        let size = bitmap.size(0);
        assert_eq!(
            (size.width.0 as u32, size.height.0 as u32),
            (reference.width, reference.height)
        );
        let mut rgba = image::load_from_memory(&reference.bytes)
            .unwrap()
            .into_rgba8();
        for rgb in rgba.as_chunks_mut::<4>().0 {
            rgb.swap(0, 2);
        }
        assert!(
            bitmap.as_bytes(0).unwrap() == rgba.as_raw(),
            "native texture differs from encoded {}",
            reference.mime
        );
    }

    #[test]
    fn editor_textures_match_the_encoded_desktop_preview() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("spread.jpg");
        std::fs::write(
            &path,
            include_bytes!("../../../docs/screenshots/library.jpg"),
        )?;
        let files = [path];
        let cache = Cache::default();
        for color in [false, true] {
            let mut opts = pipeline::process_options(&library::Settings::default());
            opts.layout = converter::Layout::Manga;
            opts.spread = converter::SpreadMode::Split;
            opts.color = color;
            let sheet = cache.prepare(
                &files,
                Request {
                    generation: 0,
                    opts: opts.clone(),
                    sample: false,
                    chapter: "c1".into(),
                    crops: Default::default(),
                },
            )?;
            let page = &sheet.plan.pages[0];
            let prepared = &sheet.prepared;
            let frame = sheet.draw(0, None)?;
            let (output, thumb, source, piece) = if color {
                let draw =
                    pipeline::draw_color_page(prepared, page, &opts, [0.; 4], true, true, true);
                (
                    draw.converted.unwrap(),
                    draw.thumbnail,
                    draw.original.unwrap().0,
                    draw.piece.unwrap(),
                )
            } else {
                let pixels = converter::plan::render_page_cropped(prepared, page, &opts, [0.; 4]);
                (
                    pipeline::preview::levels_to_previews(std::slice::from_ref(&pixels))
                        .pop()
                        .unwrap(),
                    pipeline::preview::levels_to_thumbnail(&pixels),
                    pipeline::preview::render_source_whole(prepared, page, &opts).0,
                    pipeline::render_source_preview(prepared, page, &opts),
                )
            };
            assert_pixels(&frame.output, &output);
            assert_pixels(&frame.thumb, &thumb);
            assert_pixels(sheet.thumbnail(0)?.as_ref(), &thumb);
            assert_pixels(sheet.artwork(Art::Original(0))?.as_ref(), &source);
            assert_pixels(sheet.artwork(Art::Piece(0))?.as_ref(), &piece);
            if !color {
                let refs = pipeline::preview::shading_samples(prepared, page, &opts);
                let shading = sheet.shading_samples(0);
                assert_eq!(shading.len(), refs.len());
                for (bitmap, expected) in shading.iter().zip(refs) {
                    assert_pixels(bitmap, &expected);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn navigation_reuses_prepared_pages_and_detects_replacements() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("spread.jpg");
        std::fs::write(
            &path,
            include_bytes!("../../../docs/screenshots/library.jpg"),
        )?;
        let files = [path.clone()];
        let cache = Cache::default();
        let mut opts = pipeline::process_options(&library::Settings::default());
        opts.layout = converter::Layout::Manga;
        opts.spread = converter::SpreadMode::Split;
        let request = |opts: ProcessOptions| Request {
            generation: 0,
            opts,
            chapter: "c1".into(),
            crops: Default::default(),
            sample: false,
        };
        let original = cache.originals(files.to_vec(), false, 0)?;
        assert_eq!(original.edges.len(), 2);
        assert_eq!(original.page(0)?.bytes, std::fs::read(&files[0])?);
        assert!(original.thumbnail(0)?.size(0).width.0 <= 112);
        assert!(cache.prepared.lock().unwrap().is_none());
        let sheet = cache.prepare(&files, request(opts.clone()))?;
        let first = sheet.draw(0, None)?;
        assert_eq!(sheet.rows.len(), 2);
        assert!(sheet.thumbnail(0)?.as_bytes(0) == first.thumb.as_bytes(0));
        let shading = sheet.shading_samples(0);
        assert_eq!(shading.len(), 4);
        assert!(
            shading
                .iter()
                .all(|img| img.size(0).width.0 == 96 && img.size(0).height.0 == 160)
        );
        assert!(sheet.shading_samples(sheet.rows.len()).is_empty());
        let neighbor = sheet.draw(1, None)?;
        assert!(neighbor.thumb.as_bytes(0) == sheet.thumbnail(1)?.as_bytes(0));
        assert_ne!(neighbor.key, first.key);
        assert_eq!(sheet.rows[0].group, 0..2);
        assert_eq!(sheet.rows[1].art(1, false), Art::Original(0));
        assert_eq!(sheet.rows[1].art(1, true), Art::Piece(1));
        assert_ne!(sheet.rows[0].note, sheet.rows[1].note);
        assert_ne!(first.region.unwrap().page, neighbor.region.unwrap().page);
        assert!(
            sheet.artwork(Art::Original(0))?.size(0).width
                > sheet.artwork(Art::Piece(1))?.size(0).width
        );
        assert_eq!(first.output.frame_count(), 1);
        let cached = || {
            cache
                .prepared
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .pages
                .clone()
        };
        let pages = cached();
        opts.contrast = 73;
        let mut second = request(opts.clone());
        let crop = CropRect {
            left: 0.15,
            ..Default::default()
        };
        second
            .crops
            .set(library::CropScope::Chapter, "c1", "", Some(crop));
        let second = cache.prepare(&files, second)?.draw(1, None)?;
        assert_eq!(second.crop, crop);
        assert!(Arc::ptr_eq(&pages, &cached()));
        assert_ne!(first.key, second.key);
        std::fs::write(path, include_bytes!("../../../docs/screenshots/series.jpg"))?;
        cache.prepare(&files, request(opts.clone()))?;
        assert!(!Arc::ptr_eq(&pages, &cached()));
        opts.color = true;
        let sheet = cache.prepare(&files, request(opts.clone()))?;
        assert!(sheet.draw(0, None)?.output.as_bytes(0).is_some());
        assert!(sheet.shading_samples(0).is_empty());
        for art in [Art::Original(0), Art::Piece(0)] {
            assert!(sheet.artwork(art)?.as_bytes(0).is_some());
        }
        cache.invalidate();
        assert!(cache.prepare(&files, request(opts)).is_err());
        Ok(())
    }
}
