//! A single prepared chapter per export workspace. All locking, file checks,
//! decoding, planning and rasterization happen on background workers.
use anyhow::{Context, Result, ensure};
use converter::ProcessOptions;
use library::{CropOverrides, CropRect};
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
    opts: ProcessOptions,
    color: bool,
    chapter: String,
    crops: CropOverrides,
}

pub struct Frame {
    pub sheet: Option<Arc<Sheet>>,
    pub thumb: Option<PreviewImage>,
    pub index: usize,
    pub count: usize,
    pub key: String,
    pub crop: CropRect,
    pub source: Option<PreviewImage>,
    pub output: PreviewImage,
}
pub struct Request {
    pub generation: u64,
    pub opts: ProcessOptions,
    pub chapter: String,
    pub page: usize,
    pub crops: CropOverrides,
    pub draft: Option<CropRect>,
    pub compare: bool,
    pub sample: bool,
    pub original: bool,
}
static SAMPLE: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
pub fn sample_bytes() -> Option<u64> {
    SAMPLE
        .get()
        .map(|pages| pages.iter().map(|p| p.len() as u64).sum())
}

impl Cache {
    pub fn invalidate(&self) -> u64 {
        self.revision
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
    }
    pub fn render(&self, files: &[PathBuf], request: Request) -> Result<Frame> {
        let Request {
            generation,
            opts,
            chapter,
            page,
            crops,
            draft,
            compare,
            sample,
            original,
        } = request;
        let cancelled = || generation != self.revision.load(Ordering::Relaxed);
        if original {
            ensure!(!cancelled(), "Preview cancelled");
            let count = if sample { 4 } else { files.len() };
            ensure!(count > 0, "No saved pages in this chapter.");
            let index = page.min(count - 1);
            let bytes = if sample {
                SAMPLE.get_or_init(pipeline::sample::sample_pages)[index].clone()
            } else {
                std::fs::read(&files[index])?
            };
            return Ok(Frame {
                sheet: None,
                thumb: None,
                index,
                count,
                key: String::new(),
                crop: Default::default(),
                source: None,
                output: pipeline::preview::saved_image(bytes)?,
            });
        }
        let fingerprint = if sample {
            "sample".into()
        } else {
            ensure!(!files.is_empty(), "No saved pages in this chapter.");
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
        let sheet = Arc::new(Sheet {
            prepared,
            plan,
            opts,
            color,
            chapter,
            crops,
        });
        drop(cache);
        sheet.draw(page, compare, draft)
    }
}

impl Sheet {
    pub fn thumbnail(&self, index: usize) -> Result<PreviewImage> {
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
            pipeline::preview::color_to_thumbnail(&pixels)
        } else {
            let pixels =
                converter::plan::render_page_cropped(&self.prepared, planned, &self.opts, crop);
            pipeline::preview::levels_to_thumbnail(&pixels)
        })
    }
    pub fn overlap(&self, i: usize) -> Option<u32> {
        if !self.plan.strip {
            return None;
        }
        let current = self.plan.pages.get(i)?;
        let next = self.plan.pages.get(i + 1)?;
        Some((current.unit_top + current.unit_height).saturating_sub(next.unit_top))
    }
    pub fn draw(
        self: &Arc<Self>,
        page: usize,
        compare: bool,
        draft: Option<CropRect>,
    ) -> Result<Frame> {
        let count = self.plan.pages.len();
        let index = page.min(count.saturating_sub(1));
        let planned = self.plan.pages.get(index).context("No preview available")?;
        let key = pipeline::crop_page_key(planned);
        let crop = draft
            .or_else(|| self.crops.effective(&self.chapter, &key))
            .unwrap_or_default();
        let (output, source, thumb) = if self.color {
            let draw = pipeline::draw_color_page(
                &self.prepared,
                planned,
                &self.opts,
                crop.as_array(),
                true,
                false,
                compare,
            );
            (
                draw.converted.context("Missing color preview")?,
                draw.piece,
                draw.thumbnail,
            )
        } else {
            let pixels = converter::plan::render_page_cropped(
                &self.prepared,
                planned,
                &self.opts,
                crop.as_array(),
            );
            let output = pipeline::preview::levels_to_previews(std::slice::from_ref(&pixels))
                .pop()
                .context("Missing reader preview")?;
            let source = compare
                .then(|| pipeline::render_source_preview(&self.prepared, planned, &self.opts));
            (
                output,
                source,
                pipeline::preview::levels_to_thumbnail(&pixels),
            )
        };
        Ok(Frame {
            sheet: Some(self.clone()),
            thumb: Some(thumb),
            index,
            count,
            key,
            crop,
            source,
            output,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let request = |index: usize, opts: ProcessOptions| Request {
            generation: 0,
            opts,
            chapter: "c1".into(),
            page: index,
            crops: Default::default(),
            draft: None,
            compare: true,
            sample: false,
            original: false,
        };
        let mut original = request(0, opts.clone());
        original.original = true;
        let unchanged = cache.render(&files, original)?;
        assert_eq!(unchanged.count, 1);
        assert_eq!(unchanged.output.bytes, std::fs::read(&files[0])?);
        assert!(cache.prepared.lock().unwrap().is_none());
        let first = cache.render(&files, request(0, opts.clone()))?;
        assert_eq!(first.count, 2);
        let sheet = first.sheet.as_ref().unwrap();
        assert_eq!(sheet.thumbnail(0)?, first.thumb.clone().unwrap());
        let neighbor = sheet.draw(1, true, None)?;
        assert_eq!(neighbor.thumb.unwrap(), sheet.thumbnail(1)?);
        assert_ne!(neighbor.key, first.key);
        assert!(first.output.bytes.starts_with(b"\x89PNG"));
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
        let mut second = request(1, opts.clone());
        let crop = CropRect {
            left: 0.15,
            ..Default::default()
        };
        second
            .crops
            .set(library::CropScope::Chapter, "c1", "", Some(crop));
        let second = cache.render(&files, second)?;
        assert_eq!(second.crop, crop);
        assert!(Arc::ptr_eq(&pages, &cached()));
        assert_ne!(first.key, second.key);
        std::fs::write(path, include_bytes!("../../../docs/screenshots/series.jpg"))?;
        cache.render(&files, request(0, opts.clone()))?;
        assert!(!Arc::ptr_eq(&pages, &cached()));
        opts.color = true;
        let color = cache.render(&files, request(0, opts.clone()))?;
        assert_eq!(color.output.mime, "image/jpeg");
        assert_eq!(color.source.unwrap().mime, "image/jpeg");
        cache.invalidate();
        assert!(cache.render(&files, request(0, opts)).is_err());
        Ok(())
    }
}
