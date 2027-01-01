//! The chapter list shown when no source is available. A saved chapter
//! takes precedence over pending work, including a quality upgrade.

use super::{BatchStatus, DownloadQueue, QueuedChapter, SeriesQueueView};
use std::collections::HashSet;

pub struct Row {
    pub key: String,
    pub number: Option<f64>,
    pub name: String,
    pub pages: Option<usize>,
    pub bytes: Option<u64>,
}

pub struct SeriesDownloads {
    pub rows: Vec<Row>,
    pub queue: SeriesQueueView,
    pub on_the_way: usize,
    pub failed_count: usize,
    pub notes: Vec<String>,
}

impl DownloadQueue {
    pub fn series_downloads(
        &self,
        id: &str,
        saved: &[library::DownloadedChapter],
    ) -> SeriesDownloads {
        let queue = self.view_of(id);
        let mut seen: HashSet<&str> = saved.iter().map(|c| c.key.as_str()).collect();
        let mut rows: Vec<_> = saved
            .iter()
            .map(|c| Row {
                key: c.key.clone(),
                number: c.number,
                name: c.name.clone(),
                pages: Some(c.pages),
                bytes: Some(c.bytes),
            })
            .collect();
        let mut on_the_way = 0;
        let mut failed_count = 0;
        for batch in self.batches.iter().filter(|b| b.series_id == id) {
            for (request, key) in batch.requests.iter().zip(&batch.plan) {
                let Some(state) = queue.states.get(key) else {
                    continue;
                };
                if !seen.insert(key) {
                    continue;
                }
                match state {
                    QueuedChapter::Failed => failed_count += 1,
                    _ => on_the_way += 1,
                }
                rows.push(Row {
                    key: key.clone(),
                    number: request.number,
                    name: request.name.clone(),
                    pages: None,
                    bytes: None,
                });
            }
        }
        rows.sort_by(|a, b| {
            a.number
                .unwrap_or(f64::MAX)
                .total_cmp(&b.number.unwrap_or(f64::MAX))
                .then_with(|| a.name.cmp(&b.name))
        });
        let notes = self
            .batches
            .iter()
            .rev()
            .filter(|b| b.series_id == id && matches!(b.status, BatchStatus::Done))
            .flat_map(|b| b.skipped.iter().cloned())
            .take(3)
            .collect();
        SeriesDownloads {
            rows,
            queue,
            on_the_way,
            failed_count,
            notes,
        }
    }
}
