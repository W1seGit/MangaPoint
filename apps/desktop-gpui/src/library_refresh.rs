//! Fill gaps in profiles that predate saved titles, covers or chapter totals.
//! The profile owner serializes commits. Network work holds only the small
//! lookup for the current book and never the library or the UI.
use super::*;
use std::collections::{HashSet, VecDeque};

#[rustfmt::skip]
#[path="../../desktop/src/logic/backoff.rs"]
mod backoff;

#[derive(Default)]
pub(super) struct Refresh {
    queued: VecDeque<String>,
    pending: HashSet<String>,
    active: usize,
    counted: HashSet<String>,
    failures: backoff::Backoff,
}

struct Lookup {
    id: String,
    added: u64,
    sources: Vec<library::SavedSource>,
    chapters: Vec<(String, i64)>,
    details: bool,
    total: bool,
}

/// Applied to both library copies. Ignore a late result for a removed book,
/// a replacement with the same title, or fields filled by a faster request.
pub struct Supplement {
    pub id: String,
    added: u64,
    tried_details: bool,
    info: Option<library::SeriesInfo>,
    cover: Option<Vec<u8>>,
    count: Option<usize>,
    sources: Vec<library::SavedSource>,
}

impl Supplement {
    fn target<'a>(&self, db: &'a LibraryDb) -> Option<&'a Book> {
        db.find(&self.id)
            .filter(|book| book.added_at == self.added && !book.is_imported() && !book.is_sample())
    }
    pub fn apply(&self, db: &mut LibraryDb) -> bool {
        let Some(book) = self.target(db) else {
            return false;
        };
        let sources = book.sources.is_empty() && !self.sources.is_empty();
        let details = book.info.is_none() && self.info.is_some();
        let count = book.chapter_total.is_none() && self.count.is_some();
        if sources {
            db.add_sources(&self.id, self.sources.clone());
        }
        if details && let Some(info) = &self.info {
            db.set_info(&self.id, info.clone());
        }
        if count && let Some(total) = self.count {
            db.set_chapter_total(&self.id, total);
        }
        sources || details || count
    }
}

impl Refresh {
    pub(super) fn new() -> Self {
        Self {
            failures: backoff::Backoff::new(),
            ..Self::default()
        }
    }
    fn offer(&mut self, book: &Book, priority: bool, at: u64) {
        if book.is_imported()
            || book.is_sample()
            || (book.sources.is_empty() && book.chapters.is_empty())
        {
            return;
        }
        let details = book.info.is_none() && self.failures.may_try(&book.id, at);
        let count = book.chapter_total.is_none() && !self.counted.contains(&book.id);
        if (details || count) && self.pending.insert(book.id.clone()) {
            if priority {
                self.queued.push_front(book.id.clone());
            } else {
                self.queued.push_back(book.id.clone());
            }
        }
    }
    fn next(&mut self, db: &LibraryDb, at: u64) -> Option<Lookup> {
        while self.active < 2 {
            let id = self.queued.pop_front()?;
            let Some(book) = db.find(&id).filter(|b| !b.is_imported() && !b.is_sample()) else {
                self.pending.remove(&id);
                continue;
            };
            let details = book.info.is_none() && self.failures.may_try(&id, at);
            let total = book.chapter_total.is_none() && self.counted.insert(id.clone());
            if !details && !total {
                self.pending.remove(&id);
                continue;
            }
            let chapters = if book.sources.is_empty() {
                let mut seen = std::collections::HashMap::new();
                book.chapters
                    .iter()
                    .filter_map(|c| {
                        let n = seen.entry(&c.source_id).or_insert(0);
                        *n += 1;
                        (*n <= 3).then(|| (c.source_id.clone(), c.chapter_id))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            self.active += 1;
            return Some(Lookup {
                id,
                added: book.added_at,
                sources: book.sources.clone(),
                chapters,
                details,
                total,
            });
        }
        None
    }
    fn finished(&mut self, result: &Supplement, at: u64) {
        self.active = self.active.saturating_sub(1);
        self.pending.remove(&result.id);
        if result.tried_details {
            if result.info.is_some() {
                self.failures.succeeded(&result.id);
            } else {
                self.failures.failed(&result.id, at);
            }
        }
    }
}
impl Lookup {
    async fn run(mut self, client: &impl catalog::Catalog) -> Supplement {
        let recover = self.sources.is_empty();
        if recover {
            self.sources = catalog_search::recover(client, &self.chapters).await;
        }
        let details = async {
            if self.details {
                catalog_search::details(client, &self.sources).await
            } else {
                None
            }
        };
        let count = async {
            if self.total && !self.sources.is_empty() {
                catalog_search::merged_chapters(client, &self.sources)
                    .await
                    .ok()
                    .map(|(chapters, _)| chapters.len())
                    .filter(|&n| n > 0)
            } else {
                None
            }
        };
        let (details, count) = tokio::join!(details, count);
        let (info, cover) = details.map_or((None, None), |(info, cover)| (Some(info), cover));
        Supplement {
            id: self.id,
            added: self.added,
            tried_details: self.details,
            info,
            cover,
            count,
            sources: if recover { self.sources } else { Vec::new() },
        }
    }
}

impl Service {
    pub(super) fn refresh_books(&mut self, one: Option<&str>) {
        if self.connected().is_none() {
            return;
        }
        let at = now();
        if let Some(id) = one {
            if let Some(book) = self.db.find(id) {
                self.refresh.offer(book, true, at);
            }
        } else {
            for book in &self.db.series {
                self.refresh.offer(book, false, at);
            }
        }
        self.start_lookups();
    }
    fn start_lookups(&mut self) {
        let Some(client) = self.connected() else {
            return;
        };
        while let Some(job) = self.refresh.next(&self.db, now()) {
            let worker = self.worker.clone();
            let client = client.clone();
            if job.details {
                self.emit(Event::LoadingDetails(job.id.clone(), true));
            }
            tokio::task::spawn_local(async move {
                let update = job.run(&client).await;
                if let Some(tx) = worker.upgrade() {
                    let _ = tx.try_send((Command::Supplement(Box::new(update)), CancelFlag::new()));
                }
            });
        }
    }
    pub(super) fn supplement(
        &mut self,
        mut update: Box<Supplement>,
        files: &LibraryFiles,
    ) -> Result<()> {
        self.refresh.finished(&update, now());
        if update.tried_details {
            self.emit(Event::LoadingDetails(update.id.clone(), false));
        }
        self.start_lookups();
        let Some(book) = update.target(&self.db) else {
            return Ok(());
        };
        if book.info.is_none()
            && let Some(info) = &mut update.info
        {
            let path = files.cover_path(&update.id);
            if let Some(bytes) = update.cover.take() {
                match import::save_cover(&path, &bytes) {
                    Ok(()) => self.emit(Event::InvalidateCover(path.clone())),
                    Err(error) => tracing::warn!("Could not cache cover: {error}"),
                }
            }
            info.has_cover = path.exists();
        }
        if update.apply(&mut self.db) {
            JsonFile::new(self.paths.library_file()).save(&self.db)?;
            self.emit(Event::Supplement(update));
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use catalog::{
        MangaDetails,
        fake::{FakeCatalog, chapter},
    };

    fn stored(n: i64) -> Book {
        Book {
            id: format!("book{n}"),
            added_at: 100,
            sources: vec![library::SavedSource {
                source_id: "1".into(),
                source_name: "Garden".into(),
                manga_id: n,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn db() -> LibraryDb {
        LibraryDb {
            series: (1..=5).map(stored).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn queue_has_a_bound_and_never_fetches_imports_or_duplicate_jobs() {
        let mut db = db();
        db.series[2].imported = Some(Default::default());
        db.series[3].title = library::SAMPLE_TITLE.to_owned();
        let mut queue = Refresh::new();
        for _ in 0..2 {
            for b in &db.series {
                queue.offer(b, false, 3);
            }
        }
        assert_eq!(queue.queued.len(), 3);
        let first = queue.next(&db, 3).unwrap();
        assert!(queue.next(&db, 3).is_some());
        assert!(queue.next(&db, 3).is_none());
        queue.offer(&db.series[0], true, 4);
        assert_eq!(queue.queued.len(), 1);
        let failed = Supplement {
            id: first.id,
            added: first.added,
            tried_details: true,
            count: None,
            info: None,
            cover: None,
            sources: vec![],
        };
        queue.finished(&failed, 10);
        queue.offer(&db.series[0], true, 39);
        assert_eq!(queue.queued.len(), 1);
        queue.offer(&db.series[0], true, 40);
        let retry = queue.next(&db, 40).unwrap();
        assert_eq!(retry.id, failed.id);
        assert!(retry.details && !retry.total);
    }

    #[test]
    fn removed_replaced_and_already_updated_titles_ignore_stale_info() {
        let mut db = db();
        let update = Supplement {
            id: "book1".into(),
            added: 100,
            tried_details: true,
            count: Some(2),
            info: Some(library::SeriesInfo {
                author: "old".into(),
                ..Default::default()
            }),
            cover: None,
            sources: vec![],
        };
        db.series[0].info = Some(library::SeriesInfo {
            author: "new".into(),
            ..Default::default()
        });
        assert!(update.apply(&mut db));
        assert_eq!(db.series[0].info.as_ref().unwrap().author, "new");
        assert_eq!(db.series[0].chapter_total, Some(2));
        db.remove_series("book1");
        assert!(!update.apply(&mut db));
        let mut replacement = stored(1);
        replacement.added_at = 101;
        db.series.push(replacement);
        assert!(!update.apply(&mut db));
        assert_eq!(db.find("book1").unwrap().chapter_total, None);
    }

    #[test]
    fn recovered_source_supplies_merged_count_and_the_saved_cover() {
        let client = FakeCatalog::new();
        client.add_manga("1", 1, "Garden");
        let info = MangaDetails {
            id: 1,
            title: "Garden".into(),
            description: Some("  A train  ".into()),
            author: None,
            artist: None,
            genre: vec![],
            status: None,
            thumbnail_url: Some("cover".into()),
        };
        client.set_manga_details(1, info.clone());
        client.set_details(902, info);
        client.set_bytes(
            "cover",
            include_bytes!("../../../docs/screenshots/library.jpg").to_vec(),
        );
        client.set_chapters(1, vec![chapter(902, 2., 200), chapter(901, 1., 100)]);
        let mut db = db();
        db.series[0].sources.clear();
        db.series[0].chapters = vec![library::DownloadedChapter {
            key: "local".into(),
            chapter_id: 902,
            source_id: "1".into(),
            ..Default::default()
        }];
        let mut queue = Refresh::new();
        queue.offer(&db.series[0], false, 0);
        let job = queue.next(&db, 0).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let update = rt.block_on(job.run(&client));
        assert!(update.cover.as_ref().unwrap().starts_with(&[0xff, 0xd8]));
        assert!(update.apply(&mut db));
        let b = &db.series[0];
        assert_eq!(b.sources[0].manga_id, 1);
        assert_eq!(b.info.as_ref().unwrap().description, "A train");
        assert_eq!(b.chapter_total, Some(2));
        assert_eq!(b.chapters.len(), 1);
        queue.finished(&update, 1);
        queue.offer(b, false, 2);
        assert!(queue.next(&db, 2).is_none());
    }
}
