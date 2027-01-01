//! Import commands for explicitly enabled debug builds of both desktops.
//! Tests use an isolated inbox and regular local files, never the file picker.
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub target: Option<String>,
    pub paths: Vec<PathBuf>,
    pub more: bool,
    pub auto: bool,
}

/// Consume a complete command. Writers can rename a temporary file to
/// `.txt` to publish a request atomically. Ignore directories and symlinks.
pub fn next(dir: &Path) -> Option<Request> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let file = entry.path();
        if file.extension().is_none_or(|ext| ext != "txt")
            || !entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let mut request = Request::default();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if line == "auto" {
                request.auto = true;
            } else if line == "more" {
                request.more = true;
            } else if let Some(id) = line.strip_prefix("series:") {
                request.target = Some(id.trim().to_owned());
            } else {
                request.paths.push(PathBuf::from(line));
            }
        }
        if !request.paths.is_empty() && std::fs::remove_file(file).is_ok() {
            return Some(request);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_one_import_command_without_touching_the_book() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let image = dir.join("a book.png");
        std::fs::write(&image, b"fixture").unwrap();
        let tmp = dir.join("request.incoming");
        std::fs::write(
            &tmp,
            format!("   \nseries: example  \nmore\nauto\n{}\n", image.display()),
        )
        .unwrap();
        assert!(next(dir).is_none());
        std::fs::rename(tmp, dir.join("request.txt")).unwrap();
        let request = next(dir).unwrap();
        assert_eq!(
            request,
            Request {
                target: Some("example".into()),
                more: true,
                auto: true,
                paths: vec![image.clone()]
            }
        );
        assert_eq!(std::fs::read(image).unwrap(), b"fixture");
        assert!(next(dir).is_none());
    }
}
