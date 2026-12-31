//! A batch is submitted once so the pipeline can schedule chapters and pages
//! concurrently. Only the profile owner commits completed chapters.
use super::*;
use async_channel::Sender;
use pipeline::JobEvent;
use std::{collections::BTreeMap, time::Duration};

#[derive(Default)]
pub struct Progress {
    pub export: Option<(String, String)>,
    pub writing: bool,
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
    pub fn note_export(&mut self, event: JobEvent, status: &mut String) {
        match &event {
            JobEvent::ChapterStarted { index, total, .. } => {
                self.writing = false;
                *status = format!("Converting chapter {} of {total}", index + 1)
            }
            JobEvent::ChapterDone { .. } => self.done += 1,
            JobEvent::Writing { file } => {
                self.writing = true;
                *status = format!("Writing {file}")
            }
            JobEvent::Sent { done, total } => {
                *status = format!("Sending {}%", done.saturating_mul(100) / (*total).max(1))
            }
            JobEvent::Flushing => *status = "Flushing writes…".into(),
            _ => {}
        }
        self.note(event)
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

/// Limit page updates while preserving chapter, completion and failure events.
#[derive(Default)]
pub struct PageThrottle(std::collections::HashMap<usize, Instant>);
impl PageThrottle {
    pub fn show(&mut self, event: &JobEvent) -> bool {
        if let JobEvent::PageDone {
            chapter_index,
            done,
            total,
        } = event
        {
            if done == total {
                self.0.remove(chapter_index);
            } else if self
                .0
                .get(chapter_index)
                .is_some_and(|at| at.elapsed() < Duration::from_millis(50))
            {
                return false;
            } else {
                self.0.insert(*chapter_index, Instant::now());
            }
        }
        true
    }
}

pub struct Transfer<C> {
    pub client: C,
    pub files: library::LibraryFiles,
    pub speed_file: PathBuf,
    pub title: String,
    pub requests: Vec<ChapterRequest>,
    pub settings: library::Settings,
    pub worker: Sender<Request>,
    pub events: Sender<Event>,
    pub flag: CancelFlag,
}
impl<C: catalog::Catalog> Transfer<C> {
    /// Single-source requests have already been restricted by the picker. Only
    /// compare sources that cover about as many chapters as the best one.
    async fn order_sources(&mut self) {
        let file = library::JsonFile::<library::SpeedDb>::new(&self.speed_file);
        let mut speeds = file.load();
        let ranked = pipeline::rank_sources(&self.requests, |id| speeds.speed(id));
        if ranked.len() < 2 {
            return;
        }
        let tier = pipeline::top_tier(&ranked);
        if tier.len() >= 2 {
            let now = service::now();
            let probes: Vec<_> = tier
                .into_iter()
                .filter(|r| !speeds.is_fresh(&r.source_id, now))
                .filter_map(|r| {
                    let option = self
                        .requests
                        .iter()
                        .flat_map(|q| &q.options)
                        .find(|o| o.source_id == r.source_id)?;
                    Some((r.source_id.clone(), option.clone()))
                })
                .collect();
            if !probes.is_empty() {
                let _ = self
                    .events
                    .try_send(Event::Status("Checking which source is fastest…".into()));
                for (id, speed) in pipeline::probe::probe_sources_cancellable(
                    &self.client,
                    &probes,
                    &pipeline::RetryPolicy::default(),
                    &self.flag,
                )
                .await
                {
                    match speed {
                        Some(rate) => speeds.record(&id, rate, service::now()),
                        None => speeds.record_failure(&id, service::now()),
                    }
                }
                if let Err(error) = file.save(&speeds) {
                    let _ = self.events.try_send(Event::Warning(error.to_string()));
                }
                let _ = self.events.try_send(Event::Speeds(speeds.clone()));
                let _ = self.events.try_send(Event::Status("Downloading…".into()));
            }
        }
        let ranked = pipeline::rank_sources(&self.requests, |id| speeds.speed(id));
        self.requests = pipeline::apply_choice(
            std::mem::take(&mut self.requests),
            &pipeline::SourceChoice::Adaptive,
            &ranked,
        )
        .requests;
    }
    pub async fn run(&mut self) {
        self.order_sources().await;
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
            let mut limit = PageThrottle::default();
            while let Some(event) = rx.recv().await {
                if let JobEvent::ChapterSaved { chapter } = event {
                    let _ = self.worker.try_send((
                        Command::StoreChapter(self.title.clone(), chapter),
                        self.flag.clone(),
                    ));
                    continue;
                }
                if !limit.show(&event) {
                    continue;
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
    fn adaptive_tests_equivalent_sources_once_and_reuses_the_fastest() {
        let dir = tempfile::tempdir().unwrap();
        let client = FakeCatalog::new();
        for (id, name) in [(1, "slow"), (2, "fast")] {
            client.set_pages(id, &[name]);
            client.set_bytes(
                name,
                include_bytes!("../../../docs/screenshots/library.jpg").to_vec(),
            );
        }
        client.set_path_latency_ms("slow", 50);
        let mut job = Transfer {
            speed_file: dir.path().join("speed.json"),
            client,
            files: library::LibraryFiles::new(dir.path()),
            title: "Book".into(),
            requests: vec![ChapterRequest {
                name: "First".into(),
                key: Some("c1".into()),
                number: Some(1.),
                options: vec![
                    ChapterRef {
                        chapter_id: 1,
                        source_id: "slow".into(),
                    },
                    ChapterRef {
                        chapter_id: 2,
                        source_id: "fast".into(),
                    },
                ],
            }],
            settings: Default::default(),
            worker: async_channel::unbounded().0,
            events: async_channel::unbounded().0,
            flag: CancelFlag::new(),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(job.order_sources());
        assert_eq!(job.requests[0].options[0].source_id, "fast");
        let calls = job.client.calls();
        assert!(calls.iter().any(|c| c == "pages 1"));
        assert!(calls.iter().any(|c| c == "pages 2"));
        job.requests[0].options.reverse();
        rt.block_on(job.order_sources());
        assert_eq!(job.client.calls(), calls);
        assert_eq!(job.requests[0].options[0].source_id, "fast");
    }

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
        let mut job = Transfer {
            speed_file: dir.path().join("speed.json"),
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
