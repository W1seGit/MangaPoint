//! What is kept on disk of an export that has not finished.

use crate::ui::work::*;
use library::JsonFile;
pub use mangapoint_desktop_core::export::{SavedExport, SavedExportItem, SavedGrouping};

pub(super) fn save_export_plan(saved: &SavedExport) {
    let _ = JsonFile::new(paths().export_job_file()).save(saved);
}

pub(in crate::ui::work) fn forget_export_plan() {
    let _ = std::fs::remove_file(paths().export_job_file());
}

/// Write down what is left to do: the series being exported (or paused) and
/// those waiting for it. The plan on disk always says where to go on from.
pub(super) fn persist_export_plan(state: AppState, base: &SavedExport, current: &SavedExportItem) {
    let mut items = vec![current.clone()];
    items.extend(state.export_waiting.peek().iter().map(|w| SavedExportItem {
        series_id: w.series_id.clone(),
        keys: w.keys.clone(),
    }));
    save_export_plan(&SavedExport {
        items,
        next: 0,
        ..base.clone()
    });
}
