//! A few made-up pages, so the Export screen has something to show (and to try
//! presets on) before any series has been chosen. They are kept as a series of
//! their own, which the library never lists and which cannot be exported.

use crate::state::{library_files, now_secs, AppState};
use dioxus::prelude::*;
use pipeline::sample::sample_pages;
use library::{series_id, DownloadedChapter, SAMPLE_TITLE};

/// Make the sample series, and its pages on disk, if they are not there yet.
/// Returns its id.
pub fn ensure_sample(state: AppState) -> String {
    let id = series_id(SAMPLE_TITLE);
    let files = library_files();
    let pages = sample_pages();
    let mut bytes = 0u64;
    for (i, png) in pages.iter().enumerate() {
        let path = files.page_path(&id, "c1", i);
        bytes += png.len() as u64;
        let there = std::fs::metadata(&path).is_ok_and(|m| m.len() > 0);
        if !there {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, png);
        }
    }
    if state.library.peek().find(&id).is_none() {
        let (defaults, preset) = {
            let s = state.ui.settings.peek();
            (s.conversion.clone(), s.default_preset_id.clone())
        };
        let chapter = DownloadedChapter {
            key: "c1".into(),
            number: Some(1.0),
            name: "Sample pages".into(),
            source_id: "sample".into(),
            chapter_id: 0,
            pages: pages.len(),
            bytes,
            downloaded_at: now_secs(),
            quality: None,
        };
        let mut library = state.library;
        {
            let mut db = library.write();
            db.record_chapter(SAMPLE_TITLE, &defaults, chapter, now_secs());
            db.adopt_default_preset(&id, &defaults, &preset);
        }
        state.save_library();
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_has_upright_pages_and_a_double_page() {
        let pages = sample_pages();
        assert_eq!(pages.len(), 4);
        let sizes: Vec<(u32, u32)> = pages
            .iter()
            .map(|p| image::load_from_memory(p).unwrap())
            .map(|i| (i.width(), i.height()))
            .collect();
        assert_eq!(sizes[2], (1600, 1000), "the third page is a spread");
        assert!(sizes[0].1 > sizes[0].0);
    }

    #[test]
    fn a_page_has_ink_and_blank_paper_and_a_strip_to_crop() {
        let img = image::load_from_memory(&sample_pages()[0]).unwrap().into_luma8();
        assert_eq!(img.get_pixel(5, 600).0[0], 255, "paper");
        assert_eq!(img.get_pixel(400, 1195).0[0], 0, "the strip at the bottom");
        let dark = img.pixels().filter(|p| p.0[0] < 60).count();
        assert!(dark > 5000, "{dark}");
    }
}
