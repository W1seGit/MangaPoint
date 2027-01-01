//! System file choosers shared by the two desktop clients.
use rfd::AsyncFileDialog;
use std::path::{Path, PathBuf};

/// Use native separators even in paths read from a portable profile.
pub fn native_path(path: &Path) -> PathBuf {
    if cfg!(target_os = "windows") {
        PathBuf::from(path.display().to_string().replace('/', "\\"))
    } else {
        path.to_path_buf()
    }
}

fn nearest_existing(path: &Path) -> Option<&Path> {
    path.ancestors().find(|dir| dir.is_dir())
}

pub enum Folder {
    Downloads,
    Export,
    Reader,
}

impl Folder {
    pub async fn pick(self, start: Option<PathBuf>) -> Option<PathBuf> {
        let title = match self {
            Self::Downloads => "Where should downloads be kept?",
            Self::Export => "Where should the files go?",
            Self::Reader => "Where is your reader?",
        };
        let mut picker = AsyncFileDialog::new().set_title(title);
        if let Some(path) = start.as_deref().and_then(nearest_existing) {
            picker = picker.set_directory(native_path(path));
        }
        picker
            .pick_folder()
            .await
            .map(|file| file.path().to_path_buf())
    }
}

pub async fn import_paths(folder: bool, more: bool) -> Option<Vec<PathBuf>> {
    let picker = AsyncFileDialog::new();
    if folder {
        let path = picker
            .set_title("Choose a folder to import")
            .pick_folder()
            .await?;
        return Some(vec![path.path().to_path_buf()]);
    }
    let title = if more {
        "Choose more books and pictures to import"
    } else {
        "Choose books and pictures to import"
    };
    let files = picker
        .set_title(title)
        .add_filter(
            "Comics, books and pictures",
            &pipeline::import::IMPORT_EXTENSIONS,
        )
        .pick_files()
        .await?;
    Some(files.into_iter().map(|f| f.path().to_path_buf()).collect())
}

pub async fn cover() -> Option<PathBuf> {
    let files = AsyncFileDialog::new()
        .set_title("Choose a cover picture")
        .add_filter("Pictures", &["jpg", "jpeg", "png", "webp", "gif"])
        .pick_files()
        .await?;
    files.first().map(|f| f.path().to_path_buf())
}

pub async fn reading_state(save: bool) -> Option<PathBuf> {
    let picker = AsyncFileDialog::new().add_filter("Reading state", &["mpstate", "json"]);
    let file = if save {
        picker
            .set_title("Save the reading state")
            .set_file_name("mangapoint-reading.mpstate")
            .save_file()
            .await?
    } else {
        picker
            .set_title("Load a reading state")
            .pick_files()
            .await?
            .into_iter()
            .next()?
    };
    Some(file.path().to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_opens_at_the_closest_folder_that_exists() {
        let here = std::env::temp_dir();
        assert_eq!(nearest_existing(&here), Some(here.as_path()));
        let missing = here.join("mangapoint-not-made").join("deeper");
        assert_eq!(nearest_existing(&missing), Some(here.as_path()));
    }

    #[test]
    fn a_native_path_keeps_a_unix_path_and_unmixes_a_windows_one() {
        let mixed = native_path(Path::new(r"C:\Data/Series/c1/1.png"));
        if cfg!(target_os = "windows") {
            assert_eq!(mixed, Path::new(r"C:\Data\Series\c1\1.png"));
        } else {
            assert_eq!(mixed, Path::new(r"C:\Data/Series/c1/1.png"));
        }
    }
}
