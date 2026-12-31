//! The reader's decisions: where a page turn goes, what a key does, where to
//! start, what to remember. Plain data in, plain data out, so all of it is
//! tested without a window. The parts the website shares (the zoom, the keys, moving between
//! chapters) are in `mangapoint_ui::logic::reader`.

#[cfg(test)]
use library::{DownloadedChapter, PageQuality};
pub use mangapoint_ui::logic::reader::*;

pub use library::reading::export_rtl;
#[cfg(test)]
use library::reading::default_direction;
#[cfg(test)]
use library::{DownloadedSeries, PageDirection, ReadProgress, SeriesInfo};

#[path = "reading_progress.rs"]
mod progress;
pub use progress::*;

pub use mangapoint_desktop_core::reading::SMALL_PAGES_BANNER;
#[cfg(test)]
use mangapoint_desktop_core::reading::{chapters_to_improve, looks_saved_small, saved_small};

#[cfg(test)]
mod tests {
    use super::*;
    use PageDirection::{LeftToRight as Ltr, RightToLeft as Rtl};

    fn info(genres: &[&str]) -> SeriesInfo {
        SeriesInfo { genres: genres.iter().map(|g| g.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn manga_reads_right_to_left_and_everything_else_left_to_right() {
        assert_eq!(default_direction(Some(&info(&["Action", "Manga"]))), Rtl);
        assert_eq!(default_direction(Some(&info(&["manga"]))), Rtl);
        assert_eq!(default_direction(Some(&info(&["Action"]))), Ltr);
        assert_eq!(default_direction(Some(&info(&["Manhwa", "Manga"]))), Ltr, "a manhwa is read left to right");
        assert_eq!(default_direction(None), Ltr);
    }

    fn chapter(key: &str, number: f64, pages: usize) -> DownloadedChapter {
        DownloadedChapter {
            key: key.into(),
            number: Some(number),
            name: format!("Chapter {number}"),
            source_id: "s".into(),
            pages,
            ..Default::default()
        }
    }

    fn series(chapters: Vec<DownloadedChapter>) -> DownloadedSeries {
        DownloadedSeries { id: "a-1".into(), title: "A".into(), chapters, ..Default::default() }
    }

    #[test]
    fn reading_starts_where_the_user_left_off() {
        let list = [("c1", 10), ("c2", 20), ("c3", 5)];
        // Never read: the beginning.
        assert_eq!(start_place(&list, None, None), Some(Start { chapter: 0, page: 0, scroll: 0.0 }));
        let mut p = ReadProgress::default();
        p.record("c2", 7, 0.35, 20, 100);
        assert_eq!(start_place(&list, Some(&p), None), Some(Start { chapter: 1, page: 7, scroll: 0.35 }));
        // A chapter picked by hand starts at its beginning, unless it is the one left.
        assert_eq!(start_place(&list, Some(&p), Some("c3")), Some(Start { chapter: 2, page: 0, scroll: 0.0 }));
        assert_eq!(start_place(&list, Some(&p), Some("c2")), Some(Start { chapter: 1, page: 7, scroll: 0.35 }));
        assert_eq!(start_place(&list, Some(&p), Some("c9")), None, "a chapter that is not there");
        // A chapter finished moves on to the next.
        p.record("c2", 19, 1.0, 20, 101);
        assert_eq!(start_place(&list, Some(&p), None), Some(Start { chapter: 2, page: 0, scroll: 0.0 }));
        // The last chapter finished stays where it is.
        p.record("c3", 4, 1.0, 5, 102);
        assert_eq!(start_place(&list, Some(&p), None), Some(Start { chapter: 2, page: 4, scroll: 1.0 }));
        assert_eq!(start_place(&[], Some(&p), None), None);
    }

    #[test]
    fn progress_for_chapters_that_are_gone_is_ignored() {
        let list = [("c1", 10), ("c2", 20)];
        let mut p = ReadProgress::default();
        p.record("c9", 4, 0.5, 30, 100);
        p.mark_read("c1", 10, 90);
        // The chapter it points at is gone: the first one not read.
        assert_eq!(start_place(&list, Some(&p), None), Some(Start { chapter: 1, page: 0, scroll: 0.0 }));
        // A page past the end of a chapter that got shorter is held to its last page.
        let mut q = ReadProgress::default();
        q.record("c1", 50, 0.2, 100, 1);
        assert_eq!(start_place(&list, Some(&q), None).unwrap().page, 9);
        // A scroll position that is not a number is the start.
        q.scroll = f32::NAN;
        assert_eq!(start_place(&list, Some(&q), None).unwrap().scroll, 0.0);
    }

    #[test]
    fn the_library_button_reads_or_continues_and_shows_how_far() {
        let s = series(vec![chapter("c1", 1.0, 10), chapter("c2", 2.0, 10), chapter("c3", 2.5, 10), chapter("c4", 4.0, 10)]);
        assert_eq!(read_button(&series(vec![]), None), None);
        let button = read_button(&s, None).unwrap();
        assert_eq!((button.label.as_str(), button.fraction, button.chapter.as_str()), ("Read", None, "c1"));
        let mut p = ReadProgress::default();
        p.mark_read("c1", 10, 5);
        p.record("c2", 4, 0.0, 10, 6);
        let button = read_button(&s, Some(&p)).unwrap();
        assert_eq!(button.label, "Continue · Ch. 2");
        assert_eq!(button.chapter, "c2");
        let f = button.fraction.unwrap();
        assert!(f > 0.25 && f < 0.5, "{f}");
        // Finishing a chapter points at the next, even a half-numbered one.
        p.record("c2", 9, 1.0, 10, 7);
        assert_eq!(read_button(&s, Some(&p)).unwrap().label, "Continue · Ch. 2.5");
        for c in ["c3", "c4"] {
            p.mark_read(c, 10, 8);
        }
        let all = read_button(&s, Some(&p)).unwrap();
        assert_eq!(all.fraction, Some(1.0));
        assert_eq!(read_fraction(&s, None), 0.0);
        assert_eq!(chapter_label(&DownloadedChapter { name: "Epilogue".into(), ..Default::default() }), "Epilogue");
    }

    #[test]
    fn the_banner_is_for_pages_known_or_seen_to_be_saved_small() {
        let mut c = chapter("c1", 1.0, 10);
        assert!(!saved_small(&c, false), "unknown and not gray: nothing is claimed");
        assert!(saved_small(&c, true), "unknown but gray");
        c.quality = Some(PageQuality::Save);
        assert!(saved_small(&c, false));
        c.quality = Some(PageQuality::Ultra);
        assert!(saved_small(&c, false));
        c.quality = Some(PageQuality::Full);
        assert!(!saved_small(&c, true), "recorded as original: a gray picture is just a gray picture");
        // Files the app did not download are never offered a download again.
        c.quality = Some(PageQuality::Save);
        c.source_id = "import".into();
        assert!(!saved_small(&c, true));
        c.source_id = String::new();
        assert!(!saved_small(&c, true));
    }

    #[test]
    fn only_the_chapters_that_would_gain_are_offered() {
        let mut saved = chapter("c1", 1.0, 5);
        saved.quality = Some(PageQuality::Save);
        let mut full = chapter("c2", 2.0, 5);
        full.quality = Some(PageQuality::Full);
        let unknown_gray = chapter("c3", 3.0, 5);
        let unknown_color = chapter("c4", 4.0, 5);
        let empty = chapter("c5", 5.0, 0);
        let all = vec![saved, full, unknown_gray, unknown_color, empty];
        let asked = std::cell::RefCell::new(Vec::new());
        let found = chapters_to_improve(&all, &|c| {
            asked.borrow_mut().push(c.key.clone());
            c.key == "c3"
        });
        assert_eq!(found, ["c1", "c3"]);
        assert_eq!(*asked.borrow(), ["c3", "c4"], "the first page is looked at only when the quality is not recorded");
    }

    #[test]
    fn a_gray_jpeg_is_told_from_a_color_one() {
        let jpeg = |channels: u8| {
            let mut v = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 8, 0, 5, 0, 7, channels];
            v.extend_from_slice(&[0; 20]);
            v
        };
        assert!(looks_saved_small(&jpeg(1)));
        assert!(!looks_saved_small(&jpeg(3)));
        assert!(!looks_saved_small(b"\x89PNG\r\n\x1a\n"));
        assert!(!looks_saved_small(&[]));
    }
}
