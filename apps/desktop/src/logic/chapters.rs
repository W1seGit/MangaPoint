//! The chapter table of a series: sorting and filtering the merged chapters of its sources. The
//! column choice and picking chapters by text are shared with the website (`mangapoint_ui`).

use mangapoint_ui::logic::format::format_number;
pub use mangapoint_ui::logic::chapters::{next_sort, select_by_text, SortKey};
#[path = "chapter_order.rs"]
mod chapter_order;
pub use chapter_order::{latest_upload, visible_chapters};

/// Where a chapter stands in the Downloads tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChapterStatus {
    Saved,
    Downloading,
    Waiting,
    Failed,
}
