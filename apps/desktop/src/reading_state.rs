//! Adapter between Dioxus library signals and the shared desktop .mpstate I/O.
use crate::state::{now_secs, paths, AppState};
use dioxus::prelude::*;
use mangapoint_desktop_core::reading_state;
use std::path::Path;

pub fn export_to(app: AppState, path: &Path) -> Result<String, String> {
    reading_state::export_to(paths(), &app.library.peek(), path, now_secs())
}

pub fn import_from(app: AppState, path: &Path) -> Result<String, String> {
    let mut library = app.library;
    let result = reading_state::import_from(paths(), &mut library.write(), path)?;
    app.save_library();
    Ok(result)
}
