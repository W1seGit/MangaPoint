//! Reader decisions shared by the two desktop frontends.
use library::{DownloadedChapter, DownloadedSeries, LibraryFiles, PageQuality};
use pipeline::{ChapterRef, ChapterRequest};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

// ---- Pages saved small --------------------------------------------------------

/// Is a chapter's picture the kind the app's own space saving makes: a JPEG of
/// one channel (gray)? Read from the first bytes of the first page.
pub fn looks_saved_small(first_page_head: &[u8]) -> bool {
    pipeline::pdf::jpeg_info(first_page_head).is_some_and(|i| i.components == 1)
}

/// Were this chapter's pages saved small for e-readers? Known from the quality
/// the download recorded; for older chapters (not recorded) from how the first
/// page looks (`first_page_gray`). Imported files and the sample pages were not
/// downloaded by the app and are never offered a download again.
pub fn saved_small(chapter: &DownloadedChapter, first_page_gray: bool) -> bool {
    if !from_source(chapter) {
        return false;
    }
    match chapter.quality {
        Some(PageQuality::Save) | Some(PageQuality::Ultra) => true,
        Some(PageQuality::Full) => false,
        None => first_page_gray,
    }
}

/// The chapters to offer a better download of, by key. `gray` says, for a
/// chapter whose quality is not recorded, whether its first page looks saved
/// small; it is asked only for those.
pub fn chapters_to_improve(
    chapters: &[DownloadedChapter],
    gray: &dyn Fn(&DownloadedChapter) -> bool,
) -> Vec<String> {
    chapters
        .iter()
        .filter(|c| c.pages > 0 && from_source(c))
        .filter(|c| {
            let g = c.quality.is_none() && gray(c);
            saved_small(c, g)
        })
        .map(|c| c.key.clone())
        .collect()
}

/// The words of the banner.
pub const SMALL_PAGES_BANNER: &str = "These pages were saved small for e-readers. Download them again in original quality for the best reading.";

/// The first `limit` bytes of a file.
fn head(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

/// The chapters that were saved small and could be downloaded again at the
/// original quality (see `chapters_to_improve`).
pub fn improvable(
    files: &LibraryFiles,
    series_id: &str,
    chapters: &[DownloadedChapter],
) -> Vec<String> {
    chapters_to_improve(chapters, &|chapter| {
        files
            .page_files(series_id, &chapter.key)
            .first()
            .and_then(|path| head(path, 64 * 1024))
            .is_some_and(|bytes| looks_saved_small(&bytes))
    })
}

fn from_source(chapter: &DownloadedChapter) -> bool {
    !matches!(chapter.source_id.as_str(), "" | "import" | "sample")
}

/// Go back to the specific source that originally supplied each chapter.
/// Keep the saved chapter keys, even if its number or name has changed.
pub fn original_requests(
    series: &DownloadedSeries,
    keys: &[String],
) -> (Vec<ChapterRequest>, Vec<String>) {
    let chapters: HashMap<_, _> = series
        .chapters
        .iter()
        .filter(|c| from_source(c))
        .map(|c| (c.key.as_str(), c))
        .collect();
    keys.iter()
        .filter_map(|key| chapters.get(key.as_str()))
        .map(|c| {
            (
                ChapterRequest {
                    number: c.number,
                    name: c.name.clone(),
                    key: Some(c.key.clone()),
                    options: vec![ChapterRef {
                        source_id: c.source_id.clone(),
                        chapter_id: c.chapter_id,
                    }],
                },
                c.key.clone(),
            )
        })
        .unzip()
}
