//! Durable queue shared by both desktops. A plan references existing library
//! chapters, never duplicates their pages or stores a rendered UI snapshot.
use crate::drive_identity::DriveIdentity;
use pipeline::{ExportTarget, Grouping};
use serde::{Deserialize, Serialize};

/// What is kept of an export that has not finished, so it can go on after the
/// app was closed. The chapters already converted are kept too, so going on
/// does not do them again.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedExport {
    pub items: Vec<SavedExportItem>,
    pub grouping: SavedGrouping,
    pub target: Option<ExportTarget>,
    /// The drive the reader was on when the export began, to notice a
    /// different one under the same letter when it is resumed.
    pub drive: Option<DriveIdentity>,
    /// The first series that is not finished.
    pub next: usize,
    /// Set when the files are made from the pages as they are (a phone or
    /// tablet), and as what.
    pub original_format: Option<pipeline::OriginalFormat>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedExportItem {
    pub series_id: String,
    pub keys: Vec<String>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub enum SavedGrouping {
    #[default]
    Single,
    PerChapter,
    EveryN(usize),
}

impl From<Grouping> for SavedGrouping {
    fn from(g: Grouping) -> Self {
        match g {
            Grouping::Single => Self::Single,
            Grouping::PerChapter => Self::PerChapter,
            Grouping::EveryN(n) => Self::EveryN(n),
        }
    }
}

impl From<SavedGrouping> for Grouping {
    fn from(g: SavedGrouping) -> Self {
        match g {
            SavedGrouping::Single => Self::Single,
            SavedGrouping::PerChapter => Self::PerChapter,
            SavedGrouping::EveryN(n) => Self::EveryN(n.max(1)),
        }
    }
}

impl SavedExport {
    /// Drop completed entries and chapters that no longer exist, preserving
    /// the user's series order. Older files use an index into the full list.
    pub fn retain_available(&mut self, library: &library::LibraryDb) {
        self.items.drain(..self.next.min(self.items.len()));
        self.next = 0;
        self.items.retain_mut(|item| {
            let Some(series) = library.find(&item.series_id) else {
                return false;
            };
            item.keys.retain(|key| series.chapter(key).is_some());
            !item.keys.is_empty()
        });
    }
}

#[cfg(test)]
mod saved_export_tests {
    use super::*;

    #[test]
    fn an_unfinished_export_is_kept_with_where_to_go_on() {
        let saved = SavedExport {
            items: vec![
                SavedExportItem {
                    series_id: "a".into(),
                    keys: vec!["c1".into(), "c2".into()],
                },
                SavedExportItem {
                    series_id: "b".into(),
                    keys: vec!["c1".into()],
                },
            ],
            grouping: SavedGrouping::from(Grouping::EveryN(25)),
            target: Some(ExportTarget::Folder { path: "out".into() }),
            drive: None,
            next: 1,
            original_format: Some(pipeline::OriginalFormat::Pdf),
        };
        let back: SavedExport =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back.next, 1);
        assert_eq!(back.items.len(), 2);
        assert_eq!(back.items[0].keys, ["c1", "c2"]);
        assert_eq!(back.target, saved.target);
        assert_eq!(Grouping::from(back.grouping), Grouping::EveryN(25));
        assert_eq!(back.original_format, Some(pipeline::OriginalFormat::Pdf));
        // A plan saved before this existed is an ordinary one.
        assert_eq!(
            serde_json::from_str::<SavedExport>(r#"{"next":2}"#)
                .unwrap()
                .original_format,
            None
        );
        // Nothing saved is nothing to resume.
        assert!(serde_json::from_str::<SavedExport>("{}")
            .unwrap()
            .items
            .is_empty());
    }
}
