//! The .mpstate file is portable between a desktop profile and the website.
//! Keep books from other libraries when saving again.
use library::{AppPaths, JsonFile, LibraryDb};
use std::path::Path;
use web_engine::state::{self, Applied, State};

fn other(paths: &AppPaths) -> JsonFile<State> {
    JsonFile::new(paths.root().join("reading-state-other.json"))
}

pub fn export_to(
    paths: &AppPaths,
    db: &LibraryDb,
    path: &Path,
    now_secs: u64,
) -> Result<String, String> {
    let now = state::iso_of_ms(now_secs.saturating_mul(1000));
    let file = state::export_from_library(db, &other(paths).load(), &now);
    std::fs::write(path, state::to_json_pretty(&file))
        .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    Ok(format!(
        "Reading state saved: {} books in {}.",
        file.books.len(),
        path.display()
    ))
}

/// Merge the matching reading positions. The caller persists the updated
/// library through its normal save path.
pub fn import_from(paths: &AppPaths, db: &mut LibraryDb, path: &Path) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let file = state::parse(&bytes)?;
    let store = other(paths);
    let (applied, rest) = state::apply_to_library(db, &file, &store.load());
    store
        .save(&rest)
        .map_err(|e| format!("Could not keep the other books of the file: {e}"))?;
    Ok(describe(applied))
}

fn describe(a: Applied) -> String {
    let mut parts = vec![format!("{} updated", a.updated)];
    if a.kept > 0 {
        parts.push(format!("{} already further along here", a.kept));
    }
    if a.other > 0 {
        parts.push(format!(
            "{} not in this library (kept for the next file you save)",
            a.other
        ));
    }
    format!("Reading state loaded: {}.", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn website_progress_survives_reopening_and_a_failed_import() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("guest.json");
        let paths = AppPaths::new(dir.path());
        let mut db = LibraryDb::default();
        let mut input = State::default();
        input.books.push(state::BookState {
            fingerprint: "35".repeat(32),
            file_name: "Guest.cbz".to_owned(),
            title: "Guest".to_owned(),
            chapters: 12,
            last_read_at: 180000,
            chapters_read: vec![0, 1],
            ..Default::default()
        });
        std::fs::write(&source, state::to_json_pretty(&input)).unwrap();
        assert_eq!(
            import_from(&paths, &mut db, &source).unwrap(),
            "Reading state loaded: 0 updated, 1 not in this library (kept for the next file you save)."
        );
        std::fs::write(&source, b"{}").unwrap();
        assert!(import_from(&paths, &mut db, &source).is_err());
        let result = dir.path().join("carried.mpstate");
        export_to(&paths, &LibraryDb::default(), &result, 900).unwrap();
        let saved = state::parse(&std::fs::read(result).unwrap()).unwrap();
        assert_eq!(saved.books, input.books);
    }

    #[test]
    fn read_and_write_errors_identify_the_chosen_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("absent").join("state.mpstate");
        let paths = AppPaths::new(dir.path());
        let mut db = LibraryDb::default();
        let read = import_from(&paths, &mut db, &file).unwrap_err();
        let write = export_to(&paths, &db, &file, 0).unwrap_err();
        assert!(read.starts_with(&format!("Could not read {}:", file.display())));
        assert!(write.starts_with(&format!("Could not write {}:", file.display())));
    }
}
