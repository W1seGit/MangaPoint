//! A batch is submitted once so the pipeline can schedule chapters and pages
//! concurrently. Only the profile owner commits completed chapters.
use super::*;
use async_channel::Sender;
use pipeline::JobEvent;
use std::{collections::BTreeMap, time::Duration};

#[derive(Default)]
pub struct Progress {
    pub total: usize,
    pub done: usize,
    pub active: BTreeMap<usize, (String, usize, usize)>,
    pub pages: usize,
    pub started: Option<Instant>,
}
impl Progress {
    pub fn begin(&mut self, total: usize) {
        *self = Self {
            total,
            started: Some(Instant::now()),
            ..Default::default()
        };
    }
    pub fn note(&mut self, event: JobEvent) {
        match event {
            JobEvent::ChapterStarted { index, name, .. } => {
                self.active.insert(index, (name, 0, 0));
            }
            JobEvent::PageDone {
                chapter_index,
                done,
                total,
            } => {
                if let Some((_, previous, pages)) = self.active.get_mut(&chapter_index) {
                    self.pages += done.saturating_sub(*previous);
                    *previous = done;
                    *pages = total;
                }
            }
            JobEvent::ChapterDone { index } => {
                self.active.remove(&index);
            }
            _ => {}
        }
    }
    pub fn fraction(&self) -> f32 {
        let partial: f32 = self
            .active
            .values()
            .map(|(_, done, total)| *done as f32 / (*total).max(1) as f32)
            .sum();
        ((self.done as f32 + partial) / self.total.max(1) as f32).clamp(0., 1.)
    }
}

pub struct Transfer<C> {
    pub client: C,
    pub files: library::LibraryFiles,
    pub title: String,
    pub requests: Vec<ChapterRequest>,
    pub settings: library::Settings,
    pub worker: Sender<Request>,
    pub events: Sender<Event>,
    pub flag: CancelFlag,
}
impl<C: catalog::Catalog> Transfer<C> {
    pub async fn run(&self) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = library::series_id(&self.title);
        let policy = Default::default();
        let task = pipeline::download_chapters(
            &self.client,
            &self.files,
            &id,
            &self.requests,
            self.settings.page_quality,
            self.settings.download_limits(),
            &policy,
            Some(tx),
            &self.flag,
        );
        let monitor = async {
            let mut last = std::collections::HashMap::<usize, Instant>::new();
            while let Some(event) = rx.recv().await {
                match event {
                    JobEvent::ChapterSaved { chapter } => {
                        let _ = self.worker.try_send((
                            Command::StoreChapter(self.title.clone(), chapter),
                            self.flag.clone(),
                        ));
                        continue;
                    }
                    JobEvent::PageDone {
                        chapter_index,
                        done,
                        total,
                    } => {
                        if done != total
                            && last
                                .get(&chapter_index)
                                .is_some_and(|at| at.elapsed() < Duration::from_millis(50))
                        {
                            continue;
                        }
                        last.insert(chapter_index, Instant::now());
                    }
                    _ => {}
                }
                let _ = self.events.try_send(Event::DownloadProgress(event));
            }
        };
        let (result, ()) = futures_util::future::join(task, monitor).await;
        let result = result.map_err(anyhow::Error::from).and_then(|out| {
            if let Some(skip) = out.skipped.first() {
                anyhow::bail!(
                    "{} · {}. Retry or remove it from Tasks.",
                    skip.name,
                    skip.reason
                );
            }
            Ok(format!(
                "{} · {} downloaded",
                self.title,
                quantity(out.chapters.len(), "chapter")
            ))
        });
        let _ = self
            .worker
            .try_send((Command::DownloadFinished(result), self.flag.clone()));
    }
}

/// Parallel downloads can finish in any order. A failed chapter stays queued.
pub fn acknowledge(queue: &mut service::Queue, key: &str) {
    if let Some((_, requests)) = queue.first_mut() {
        requests.retain(|r| request_key(r) != key);
        if requests.is_empty() {
            queue.remove(0);
        }
    }
}
pub fn request_key(r: &ChapterRequest) -> String {
    r.key.clone().unwrap_or_else(|| {
        library::chapter_key(r.number, r.options.first().map_or(0, |c| c.chapter_id))
    })
}

#[cfg(test)]
mod tests {
    use super::{Transfer, acknowledge};
    use crate::{Command, Event};
    use catalog::fake::FakeCatalog;
    use pipeline::{CancelFlag, ChapterRef, ChapterRequest};
    #[test]
    fn parallel_chapters_update_the_matching_queue_entries() {
        let dir = tempfile::tempdir().unwrap();
        let client = FakeCatalog::new();
        client.set_latency_ms(10);
        let requests = (1..=3)
            .map(|n| {
                let path = format!("image-{n}");
                client.set_pages(n, &[&path]);
                client.set_bytes(
                    &path,
                    include_bytes!("../../../docs/screenshots/library.jpg").to_vec(),
                );
                ChapterRequest {
                    name: format!("Ch. {n}"),
                    key: Some(format!("c{n}")),
                    number: Some(n as f64),
                    options: vec![ChapterRef {
                        chapter_id: n,
                        source_id: "first".into(),
                    }],
                }
            })
            .collect::<Vec<_>>();
        let mut queue = vec![("Book".into(), requests.clone())];
        acknowledge(&mut queue, "c2");
        assert_eq!(
            queue[0]
                .1
                .iter()
                .map(|r| r.key.as_deref().unwrap())
                .collect::<Vec<_>>(),
            vec!["c1", "c3"]
        );
        let (worker, saved) = async_channel::unbounded();
        let (events, progress) = async_channel::unbounded();
        let job = Transfer {
            client,
            files: library::LibraryFiles::new(dir.path()),
            title: "Book".into(),
            requests,
            settings: library::Settings {
                page_quality: library::PageQuality::Full,
                ..Default::default()
            },
            worker,
            events,
            flag: CancelFlag::new(),
        };
        tokio::runtime::Runtime::new().unwrap().block_on(job.run());
        let mut count = 0;
        while let Ok((job, _)) = saved.try_recv() {
            match job {
                Command::StoreChapter(_, chapter) => {
                    acknowledge(&mut queue, &chapter.key);
                    count += 1;
                }
                Command::DownloadFinished(result) => {
                    result.unwrap();
                }
                _ => panic!("unexpected command"),
            }
        }
        assert!(job.client.max_in_flight() > 1);
        assert_eq!(count, 3);
        assert!(queue.is_empty());
        assert!(
            std::iter::from_fn(|| progress.try_recv().ok()).any(|v| matches!(
                v,
                Event::DownloadProgress(pipeline::JobEvent::PageDone { .. })
            ))
        );
    }
}
