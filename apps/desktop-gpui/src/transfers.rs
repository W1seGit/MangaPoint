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
    pub saved: std::collections::HashSet<String>,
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
    pub replace: bool,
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
        let task = pipeline::download_chapters_as(
            &self.client,
            &self.files,
            &id,
            &self.requests,
            self.settings.page_quality,
            self.replace,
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
        let result = result.map_err(anyhow::Error::from).map(|out| {
            let bytes = out.chapters.iter().map(|c| c.bytes).sum();
            let mut summary = format!(
                "Downloaded {}, {}",
                quantity(out.chapters.len(), "chapter"),
                wording::human_bytes(bytes)
            );
            if !out.skipped.is_empty() {
                summary.push_str(&format!("; {} could not be downloaded", out.skipped.len()));
            }
            summary
        });
        let _ = self
            .worker
            .try_send((Command::DownloadFinished(result), self.flag.clone()));
    }
}

pub fn batch(
    title: String,
    mut requests: Vec<ChapterRequest>,
    choice: pipeline::SourceChoice,
) -> crate::queue::Batch {
    // Adaptive ordering can change the first source. Fix the key before it does.
    let plan = requests
        .iter_mut()
        .map(|r| {
            let key = request_key(r);
            r.key = Some(key.clone());
            key
        })
        .collect();
    crate::queue::Batch::new(
        library::series_id(&title),
        title,
        requests,
        plan,
        choice,
        Default::default(),
        service::now(),
    )
}

impl Point {
    pub fn redownload_original(&mut self, keys: &[String]) {
        let Some(book) = self.db.find(&self.book) else {
            return;
        };
        let (requests, plan) = mangapoint_desktop_core::reading::original_requests(book, keys);
        if requests.is_empty() {
            self.problem(
                "These chapters did not come from a source, so they cannot be downloaded again.",
            );
            return;
        }
        let names = book
            .info
            .as_ref()
            .map(|i| i.source_names.iter().cloned().collect())
            .unwrap_or_default();
        let batch = crate::queue::Batch::new(
            book.id.clone(),
            book.title.clone(),
            requests,
            plan,
            pipeline::SourceChoice::Adaptive,
            names,
            service::now(),
        )
        .replacing_at(library::PageQuality::Full);
        let added = self.queue.add(batch);
        if added.chapters == 0 {
            self.success("Those chapters are already waiting to be downloaded.");
            return;
        }
        self.save_queue();
        self.start_next();
        self.success(format!(
            "Downloading {} again in original quality…",
            crate::wording::plural(added.chapters, "chapter")
        ));
    }
    pub fn save_queue(&self) {
        let _ = self
            .tx
            .try_send((Command::SaveQueue(self.queue.to_saved()), CancelFlag::new()));
    }
    pub fn waiting_count(&self) -> usize {
        self.queue
            .batches
            .iter()
            .filter(|b| b.status.is_active())
            .count()
    }
    pub fn start_next(&mut self) {
        if self.busy {
            return;
        }
        let Some(id) = self.queue.next_to_start() else {
            return;
        };
        let Some(b) = self.queue.get(id) else { return };
        // Keep positions stable for the progress and retry events even if an
        // older queue names a source no longer available for a chapter.
        let mut requests = b.requests.clone();
        for (request, key) in requests.iter_mut().zip(&b.plan) {
            request.key = Some(key.clone());
            if let pipeline::SourceChoice::Only(id) = &b.choice {
                request.options.retain(|o| &o.source_id == id);
            }
        }
        self.progress.begin(requests.len());
        self.send(
            Command::Download {
                title: b.title.clone(),
                requests,
                quality: b.quality,
                replace: b.replace,
            },
            "Starting download…",
        );
        if self.busy {
            self.downloading = true;
            self.queue.start(id);
            if let Some(b) = self.queue.get_mut(id) {
                b.cancel = self.flag.clone();
            }
            self.save_queue();
        }
    }
    pub fn finish_download(&mut self, result: anyhow::Result<String>) {
        use crate::queue::BatchStatus;
        let Some(b) = self.queue.running() else {
            return;
        };
        let id = b.id;
        if b.pausing && self.progress.saved.len() < b.plan.len() {
            self.queue.park(id, &self.progress.saved);
            self.status.clear();
            self.save_queue();
            return;
        }
        let mut skipped = b.skipped.clone();
        let mut failed = b.failed.clone();
        let (status, summary) = if self.flag.is_cancelled() && b.progress.stopping && !b.pausing {
            (
                BatchStatus::Cancelled,
                "Cancelled. Chapters that finished are kept.".into(),
            )
        } else {
            match result {
                Ok(summary) => (BatchStatus::Done, summary),
                Err(e) => {
                    let msg = format!("{e:#}");
                    for (key, request) in b.plan.iter().zip(&b.requests) {
                        if !self.progress.saved.contains(key) && !failed.contains(key) {
                            failed.push(key.clone());
                            skipped.push(format!("{} · {msg}", request.name));
                        }
                    }
                    (BatchStatus::Failed(msg.clone()), msg)
                }
            }
        };
        if status == BatchStatus::Done {
            self.success(format!("{}: {}", b.title, summary.to_lowercase()));
        } else {
            self.status = summary.clone();
        }
        self.queue.finish(id, status, summary, skipped, failed);
        self.queue.set_stats(
            id,
            crate::queue::BatchStats {
                secs: self.progress.started.map_or(0, |t| t.elapsed().as_secs()),
                pages: self.progress.pages,
            },
        );
        self.save_queue();
    }
}

pub fn request_key(r: &ChapterRequest) -> String {
    r.key.clone().unwrap_or_else(|| {
        library::chapter_key(r.number, r.options.first().map_or(0, |c| c.chapter_id))
    })
}

#[cfg(test)]
mod tests {
    use super::Transfer;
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
            replace: false,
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
    fn full_quality_upgrade_swaps_the_chapter_without_reusing_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let files = library::LibraryFiles::new(dir.path());
        let id = library::series_id("Book");
        std::fs::create_dir_all(files.chapter_dir(&id, "c")).unwrap();
        let old = include_bytes!("../../../docs/screenshots/library.jpg");
        for i in 0..2 {
            std::fs::write(files.page_path(&id, "c", i), old).unwrap();
        }
        let client = FakeCatalog::new();
        let full = include_bytes!("../../../docs/screenshots/read.jpg");
        client.set_pages(48, &["page", "slow"]);
        client.set_path_latency_ms("slow", 5000);
        let (events, progress) = async_channel::unbounded();
        client.set_bytes("page", full.to_vec());
        let (worker, saved) = async_channel::unbounded();
        let mut job = Transfer {
            speed_file: dir.path().join("speed.json"),
            client,
            files,
            title: "Book".into(),
            replace: true,
            requests: vec![ChapterRequest {
                name: "Ch. 1".into(),
                key: Some("c".into()),
                number: Some(1.),
                options: vec![ChapterRef {
                    chapter_id: 48,
                    source_id: "s".into(),
                }],
            }],
            settings: library::Settings {
                page_quality: library::PageQuality::Full,
                ..Default::default()
            },
            worker,
            events,
            flag: CancelFlag::new(),
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let flag = job.flag.clone();
        rt.block_on(async {
            let cancel = async {
                while let Ok(event) = progress.recv().await {
                    if matches!(
                        event,
                        Event::DownloadProgress(pipeline::JobEvent::PageDone { done: 1, .. })
                    ) {
                        flag.cancel();
                        return;
                    }
                }
            };
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                futures_util::future::join(job.run(), cancel),
            )
            .await
            .expect("download did not start");
        });
        assert!(std::fs::read(job.files.page_path(&id, "c", 0)).unwrap() == old.as_slice());
        assert!(matches!(
            saved.try_recv().unwrap().0,
            Command::DownloadFinished(Err(_))
        ));
        job.client.set_pages(48, &["page"]);
        job.flag = CancelFlag::new();
        rt.block_on(job.run());
        let Command::StoreChapter(_, chapter) = saved.try_recv().unwrap().0 else {
            panic!("no chapter")
        };
        assert_eq!(chapter.quality, Some(library::PageQuality::Full));
        assert!(std::fs::read(job.files.page_path(&id, "c", 0)).unwrap() == full.as_slice());
        assert_eq!(job.files.page_files(&id, "c").len(), 1);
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
        let mut pending: std::collections::HashSet<_> =
            requests.iter().map(super::request_key).collect();
        let (worker, saved) = async_channel::unbounded();
        let (events, progress) = async_channel::unbounded();
        let mut job = Transfer {
            speed_file: dir.path().join("speed.json"),
            client,
            files: library::LibraryFiles::new(dir.path()),
            title: "Book".into(),
            replace: false,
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
                    assert!(pending.remove(&chapter.key));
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
        assert!(pending.is_empty());
        assert!(
            std::iter::from_fn(|| progress.try_recv().ok()).any(|v| matches!(
                v,
                Event::DownloadProgress(pipeline::JobEvent::PageDone { .. })
            ))
        );
    }
}
