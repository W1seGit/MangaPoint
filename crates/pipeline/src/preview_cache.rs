//! Cache identity shared by both desktop preview renderers.

pub fn shape_options(opts: &converter::ProcessOptions) -> converter::ProcessOptions {
    let mut key = opts.clone();
    key.contrast = 50;
    key.auto_levels = false;
    key.dither = converter::Dither::Threshold;
    key.depth = converter::Depth::One;
    // How far a page is zoomed, and the arrows on it, change the plan but not
    // the prepared pictures, so dragging the zoom does not prepare them again.
    key.zoom = converter::process::PageZoom::Fit;
    key.zoom_mode = converter::process::ZoomMode::Tile;
    key.guide_arrows = false;
    key
}

/// What identifies one saved page without reading it: where it is, how big,
/// and when it was last written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub path: std::path::PathBuf,
    pub len: u64,
    pub modified_nanos: u128,
}

pub fn stamp_files(files: &[std::path::PathBuf]) -> Result<Vec<FileStamp>, String> {
    files
        .iter()
        .map(|path| {
            let meta = std::fs::metadata(path)
                .map_err(|e| format!("Could not read a saved page: {e}"))?;
            let modified_nanos = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            Ok(FileStamp {
                path: path.clone(),
                len: meta.len(),
                modified_nanos,
            })
        })
        .collect()
}

/// One short name for a set of saved pages, from their stamps: it changes when
/// a page is added, replaced or rewritten, without reading any of them.
pub fn fingerprint_of(stamps: &[FileStamp]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for stamp in stamps {
        stamp.path.hash(&mut hasher);
        stamp.len.hash(&mut hasher);
        stamp.modified_nanos.hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}
