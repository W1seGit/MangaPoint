//! Durable export queue. The service and export task run on the same local
//! executor. Checkpoints and history writes are synchronous transactions on
//! that owner, while the pipeline does conversion and delivery asynchronously.
use super::*;
use crate::export::Batch;
use mangapoint_desktop_core::{
    drive_identity::{DriveCheck, DriveIdentity, check_drive, identity_of},
    export::{SavedExport, SavedExportItem},
};
use pipeline::{ExportJob, ExportTarget};
use std::path::Path;

pub(super) struct Running {
    flag: CancelFlag,
    task: tokio::task::JoinHandle<Result<String>>,
}

impl Running {
    pub(super) fn stop(&self) {
        self.flag.cancel();
        self.flag.resume();
    }

    pub(super) async fn join(self) -> Result<String> {
        self.task.await?
    }
}

fn save(paths: &AppPaths, plan: &SavedExport, events: &Sender<Event>) -> Result<()> {
    let file = JsonFile::new(paths.export_job_file());
    if plan.items.is_empty() {
        match std::fs::remove_file(file.path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    } else {
        file.save(plan)?;
    }
    let _ = events.try_send(Event::ExportPlan(Box::new(plan.clone())));
    Ok(())
}

fn load(paths: &AppPaths) -> Result<SavedExport> {
    let file = JsonFile::new(paths.export_job_file());
    let plan = file.load();
    ensure!(
        !file.is_protected(),
        "Could not read the unfinished export. Check the data folder."
    );
    Ok(plan)
}

pub(super) fn check_destination(
    mount: &Path,
    previous: Option<&DriveIdentity>,
    confirmed: Option<&DriveIdentity>,
    drives: &[pipeline::export::Drive],
) -> Result<Option<(DriveIdentity, DriveIdentity)>> {
    match check_drive(previous, mount, drives) {
        DriveCheck::Changed { was, now } if confirmed != Some(&now) => Ok(Some((was, now))),
        DriveCheck::Missing(was) => anyhow::bail!(
            "The reader drive ({}) is not connected. Plug it in, then carry on.",
            was.describe()
        ),
        _ => Ok(None),
    }
}

impl Service {
    pub(super) fn restore_export(&self) -> Result<()> {
        let mut plan = load(&self.paths)?;
        if plan.items.is_empty() {
            return Ok(());
        }
        plan.retain_available(&self.db);
        save(&self.paths, &plan, &self.events)
    }

    pub(super) async fn next_command(
        &mut self,
        rx: &Receiver<Request>,
    ) -> Result<Request, async_channel::RecvError> {
        loop {
            let Some(running) = &mut self.export else {
                return rx.recv().await;
            };
            tokio::select! {
                biased;
                result = &mut running.task => {
                    let result = result.map_err(anyhow::Error::from).and_then(|r| r);
                    let flag = running.flag.clone();
                    if result.is_err() {
                        self.notify_completion("Export", &result, &flag);
                    }
                    self.export = None;
                    self.emit(Event::ExportFinished(result));
                }
                command = rx.recv() => return command,
            }
        }
    }

    pub(super) async fn begin_export(
        &mut self,
        batch: Batch,
        target: ExportTarget,
        flag: &CancelFlag,
    ) -> Result<String> {
        ensure!(
            !batch.books.is_empty(),
            "Choose at least one chapter to export."
        );
        ensure!(
            self.export.is_none() && load(&self.paths)?.items.is_empty(),
            "An export is already waiting. Resume or remove it in Tasks."
        );
        let drive = if let ExportTarget::Device { mount, .. } = &target {
            let drives = tokio::task::spawn_blocking(pipeline::export::removable_drives).await?;
            identity_of(mount, &drives)
        } else {
            None
        };
        let plan = SavedExport {
            items: batch
                .books
                .iter()
                .map(|book| SavedExportItem {
                    series_id: book.id.clone(),
                    keys: book
                        .chapters
                        .iter()
                        .map(|chapter| chapter.key.clone())
                        .collect(),
                })
                .collect(),
            grouping: batch.grouping.into(),
            target: Some(target),
            drive,
            next: 0,
            original_format: batch.original,
        };
        self.launch_export(batch, plan, flag)
    }

    pub(super) async fn resume_export(
        &mut self,
        confirmed: Option<DriveIdentity>,
        flag: &CancelFlag,
    ) -> Result<String> {
        ensure!(self.export.is_none(), "An export is already running.");
        let mut plan = load(&self.paths)?;
        plan.retain_available(&self.db);
        if plan.items.is_empty() {
            save(&self.paths, &plan, &self.events)?;
            anyhow::bail!("The selected chapters are no longer in your library.");
        }
        if let Some(ExportTarget::Device { mount, .. }) = &plan.target {
            let drives = tokio::task::spawn_blocking(pipeline::export::removable_drives).await?;
            if let Some((was, now)) =
                check_destination(mount, plan.drive.as_ref(), confirmed.as_ref(), &drives)?
            {
                self.emit(Event::DriveChanged(mount.clone(), was, now));
                return Ok(String::new());
            }
            plan.drive = identity_of(mount, &drives);
        }
        let mut books = Vec::with_capacity(plan.items.len());
        for item in &plan.items {
            let mut book = self
                .db
                .find(&item.series_id)
                .context("Book no longer in the library")?
                .clone();
            let keys: std::collections::HashSet<_> = item.keys.iter().collect();
            book.chapters.retain(|c| keys.contains(&c.key));
            books.push(book);
        }
        let batch = Batch {
            books,
            grouping: plan.grouping.into(),
            original: plan.original_format,
            device: self.settings.device_profile(),
        };
        self.launch_export(batch, plan, flag)
    }

    fn launch_export(
        &mut self,
        batch: Batch,
        plan: SavedExport,
        flag: &CancelFlag,
    ) -> Result<String> {
        let target = plan
            .target
            .clone()
            .context("This export has no destination.")?;
        let mut jobs = Vec::with_capacity(batch.books.len());
        for (book, item) in batch.books.into_iter().zip(&plan.items) {
            let mut job = ExportJob::new(
                book,
                item.keys.clone(),
                batch.device.clone(),
                target.clone(),
                self.paths.spool_dir(),
            );
            job.grouping = batch.grouping;
            job.language = self.settings.language.clone();
            job.original = batch.original.map(|format| pipeline::OriginalExport {
                format,
                rtl: library::reading::export_rtl(
                    self.db.reading_of(&job.series.id).map(|r| &r.prefs),
                    job.series.info.as_ref(),
                ),
            });
            jobs.push(job);
        }
        // No output is opened unless the exact plan was committed first.
        save(&self.paths, &plan, &self.events)?;
        let task = tokio::task::spawn_local(convert(
            self.paths.clone(),
            files(&self.paths, &self.settings),
            self.events.clone(),
            jobs,
            self.settings.notifications,
            flag.clone(),
        ));
        self.export = Some(Running {
            flag: flag.clone(),
            task,
        });
        Ok(String::new())
    }

    /// A confirmed removal must never race a still-running writer, even when
    /// it was paused. Preserve the other series as a resumable queue.
    pub(super) async fn stop_exports_for(&mut self, ids: &[String]) -> Result<()> {
        let mut plan = load(&self.paths)?;
        let current = plan
            .items
            .first()
            .is_some_and(|b| ids.contains(&b.series_id));
        let count = plan.items.len();
        plan.items.retain(|b| !ids.contains(&b.series_id));
        if count == plan.items.len() {
            return Ok(());
        }
        if current && let Some(mut running) = self.export.take() {
            running.stop();
            if tokio::time::timeout(Duration::from_secs(30), &mut running.task)
                .await
                .is_err()
            {
                self.export = Some(running);
                anyhow::bail!("The export is still stopping. Wait a moment and try again.");
            }
            self.emit(Event::ExportFinished(Ok(String::new())));
            // The last file may have finished while cancellation was in flight.
            plan = load(&self.paths)?;
            plan.items.retain(|b| !ids.contains(&b.series_id));
        }
        save(&self.paths, &plan, &self.events)
    }

    pub(super) fn remove_export(&mut self, id: &str) -> Result<String> {
        let mut plan = load(&self.paths)?;
        let index = plan
            .items
            .iter()
            .position(|item| item.series_id == id)
            .context("This export already finished.")?;
        plan.items.remove(index);
        save(&self.paths, &plan, &self.events)?;
        if index == 0
            && let Some(active) = &self.export
        {
            active.stop();
        }
        Ok(String::new())
    }
}

fn destination(target: &ExportTarget) -> String {
    match target {
        ExportTarget::Folder { path } => format!("folder {}", path.display()),
        ExportTarget::Device { mount, folder } => {
            format!("the reader at {}", mount.join(folder).display())
        }
        ExportTarget::WebDav { base_url, .. } => format!("the reader over Wi-Fi ({base_url})"),
    }
}

async fn convert(
    paths: AppPaths,
    files: LibraryFiles,
    events: Sender<Event>,
    jobs: Vec<ExportJob>,
    notifications: bool,
    flag: CancelFlag,
) -> Result<String> {
    for job in jobs {
        ensure!(!flag.is_cancelled(), "Cancelled.");
        let plan = load(&paths)?;
        if plan
            .items
            .first()
            .is_none_or(|item| item.series_id != job.series.id)
        {
            // Removed from the waiting list while the preceding book ran.
            continue;
        }
        let _ = events.try_send(Event::ExportStarted(
            job.series.id.clone(),
            job.series.title.clone(),
            job.chapter_keys.len(),
        ));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sink = events.clone();
        let monitor = tokio::spawn(async move {
            let mut limit = crate::transfers::PageThrottle::default();
            let mut sent = None;
            while let Some(event) = rx.recv().await {
                if !limit.show(&event) {
                    continue;
                }
                if let pipeline::JobEvent::Sent { done, total } = &event {
                    let percent = done.saturating_mul(100) / (*total).max(1);
                    if sent == Some(percent) {
                        continue;
                    }
                    sent = Some(percent);
                }
                let _ = sink.try_send(Event::ExportProgress(event));
            }
        });
        let outcome = pipeline::export_series(&files, &job, Some(tx), &flag).await;
        monitor.await?;
        let out = outcome?;
        let suffix = match job.target {
            ExportTarget::Device { .. } => ". Safe to unplug.",
            ExportTarget::WebDav { .. } => ". Sent to the reader.",
            _ => "",
        };
        let summary = format!("Exported {} file(s){suffix}", out.files.len());
        let title = job.series.title.clone();
        // History may have been edited while this book converted. Re-read it
        // here and commit without yielding to another profile command.
        let history = JsonFile::<library::ExportsDb>::new(paths.exports_file());
        let mut records = history.load();
        let series = job.series;
        records.add(library::ExportRecord {
            id: format!(
                "{}-{}",
                series.id,
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            ),
            series_id: series.id.clone(),
            title: series.title,
            chapters: out.chapters,
            pages: out.pages,
            format: job
                .original
                .as_ref()
                .map_or_else(
                    || series.settings.output().extension(),
                    |o| o.format.extension(),
                )
                .into(),
            files: out
                .files
                .into_iter()
                .map(|f| library::ExportedFileRecord {
                    path: f.location,
                    bytes: f.bytes,
                })
                .collect(),
            target: destination(&job.target),
            preset_id: series.preset_id,
            settings: Some(series.settings),
            chapter_keys: job.chapter_keys,
            at: now(),
        });
        history.save(&records)?;
        let _ = events.try_send(Event::Exports(records));
        let mut plan = load(&paths)?;
        if plan
            .items
            .first()
            .is_some_and(|item| item.series_id == series.id)
        {
            plan.items.remove(0);
            save(&paths, &plan, &events)?;
        }
        // A later book may fail or be cancelled. Only announce completed
        // writes after their history and recovery queue are durable.
        let _ = events.try_send(Event::Success(format!(
            "{title}: {}",
            summary.to_lowercase()
        )));
        Service::system_notification(
            notifications,
            "Export finished".into(),
            format!("{title}: {summary}"),
            &flag,
        );
    }
    Ok(String::new())
}
