//! Catalog work runs outside the serialized command loop. Opening a result,
//! showing its cover or starting a new query need not wait on a slow source.
use super::{
    search_rules::one_per_source,
    service::{Event, now},
};
use anyhow::{Result, ensure};
use async_channel::Sender;
use catalog::{Catalog, Source};
use futures_util::StreamExt;
use library::{HealthDb, JsonFile, SavedSource, Settings};
use pipeline::CancelFlag;
use search::{RankContext, RankedSeries, SearchState, rank_series};
use std::{collections::HashMap, path::PathBuf, time::Duration};

#[rustfmt::skip]
#[path="../../desktop/src/ui/search/enrich.rs"]
mod enrich;

pub type Key = (String, i64);

pub enum Update {
    NoSources,
    NoneSelected,
    Results(Vec<RankedSeries>, usize, usize, Vec<String>),
    Tags(Vec<(Key, Vec<String>)>),
    Finished(Result<()>),
}

pub fn saved_sources(series: &RankedSeries, limit: usize) -> Vec<SavedSource> {
    one_per_source(&series.members, limit)
        .into_iter()
        .map(|m| {
            let c = m.candidate;
            SavedSource {
                source_id: c.source_id,
                source_name: c.source_name,
                lang: c.lang,
                manga_id: c.manga_id,
                thumbnail: c.thumbnail,
            }
        })
        .collect()
}

pub async fn available(client: &impl Catalog, lang: &str) -> Result<Vec<Source>> {
    let mut installed: Vec<_> = sources::SourceManager::new(client)
        .installed(lang)
        .await?
        .into_iter()
        .map(|s| s.source)
        .collect();
    installed.sort_by_cached_key(|s| s.name.to_lowercase());
    Ok(installed)
}

pub struct Query<C> {
    pub client: C,
    pub events: Sender<Event>,
    pub generation: u64,
    pub query: String,
    pub settings: Settings,
    pub health: PathBuf,
}

impl<C: Catalog + 'static> Query<C> {
    pub fn start(self, flag: CancelFlag) {
        tokio::task::spawn_local(async move {
            let future = self.run();
            futures_util::pin_mut!(future);
            while !flag.is_cancelled() {
                if let Ok(result) =
                    tokio::time::timeout(Duration::from_millis(100), &mut future).await
                {
                    self.publish(Update::Finished(result));
                    return;
                }
            }
        });
    }
    fn publish(&self, value: Update) {
        let _ = self.events.try_send(Event::Search(self.generation, value));
    }
    async fn run(&self) -> Result<()> {
        let mut sources = available(&self.client, &self.settings.language).await?;
        let file = JsonFile::<HealthDb>::new(self.health.clone());
        let mut health = file.load();
        let _ = self
            .events
            .try_send(Event::InstalledSources(sources.clone(), health.clone()));
        if sources.is_empty() {
            self.publish(Update::NoSources);
            return Ok(());
        }
        sources.retain(|s| !self.settings.search_excluded_sources.contains(&s.id));
        if sources.is_empty() {
            self.publish(Update::NoneSelected);
            return Ok(());
        }
        let mut state = SearchState::new(&self.query, sources.len());
        let stream = search::search_stream(
            &self.client,
            sources,
            self.query.clone(),
            Duration::from_secs(20),
            8,
        );
        futures_util::pin_mut!(stream);
        let mut first = HashMap::new();
        let rank = |state: &SearchState, health: &HealthDb, details: &HashMap<_, _>| {
            rank_series(
                state.clusters(),
                &self.query,
                &RankContext {
                    health,
                    language: &self.settings.language,
                    preferred_sources: &self.settings.preferred_sources,
                    now_ms: now() as i64 * 1000,
                    enrichment: details,
                },
            )
        };
        let mut candidates = Vec::new();
        while let Some(event) = stream.next().await {
            state.apply(&event);
            search::fanout::record_health(&mut health, &event);
            let ranked = rank(&state, &health, &first);
            if state.is_finished() {
                candidates = ranked
                    .iter()
                    .take(8)
                    .flat_map(|s| s.members.iter().take(3).map(|m| m.candidate.clone()))
                    .collect();
            }
            self.publish(Update::Results(
                ranked,
                state.answered,
                state.total_sources,
                state.failures.iter().map(|f| f.0.name.clone()).collect(),
            ));
        }
        file.save(&health)?;
        if candidates.is_empty() {
            return Ok(());
        }
        first = enrich::enrich_remembered(&self.client, &candidates).await;
        let ranked = rank(&state, &health, &first);
        let keys = ranked
            .iter()
            .take(150)
            .map(|r| r.best().candidate.key())
            .collect::<Vec<_>>();
        self.publish(Update::Results(
            ranked,
            state.answered,
            state.total_sources,
            state.failures.iter().map(|f| f.0.name.clone()).collect(),
        ));
        let mut tags = futures_util::stream::iter(keys)
            .map(|key| async move {
                let tags = match tokio::time::timeout(
                    Duration::from_secs(20),
                    self.client.manga_details(key.1),
                )
                .await
                {
                    Ok(Ok(details)) => details.genre,
                    _ => Vec::new(),
                };
                (key, tags)
            })
            .buffer_unordered(6)
            .ready_chunks(12);
        while let Some(batch) = tags.next().await {
            self.publish(Update::Tags(batch))
        }
        Ok(())
    }
}

pub struct Listing {
    pub sources: Vec<SavedSource>,
    pub requests: Vec<pipeline::ChapterRequest>,
    pub merged: Vec<search::MergedChapter>,
    pub unreachable: usize,
}

pub(super) async fn merged_chapters(
    client: &impl Catalog,
    sources: &[SavedSource],
) -> (Vec<search::MergedChapter>, usize) {
    let ids = sources.iter().map(|s| s.manga_id).collect::<Vec<_>>();
    let lists = search::fanout::fetch_chapter_lists(client, &ids, Duration::from_secs(60), 6).await;
    let unreachable = lists.iter().filter(|v| v.is_none()).count();
    // A merged option references its source by position, including gaps.
    let members = lists
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect::<Vec<_>>();
    (search::merge_chapters(&members), unreachable)
}

async fn chapter_lists(client: &impl Catalog, sources: Vec<SavedSource>) -> Listing {
    let (merged, unreachable) = merged_chapters(client, &sources).await;
    let source_ids = sources
        .iter()
        .map(|s| s.source_id.clone())
        .collect::<Vec<_>>();
    let requests = pipeline::requests_from_merged(&merged, &source_ids);
    Listing {
        sources,
        requests,
        merged,
        unreachable,
    }
}

impl Listing {
    // An empty list is a valid result in the workspace. The planner needs
    // actionable chapters, so keep its specific recovery messages.
    fn for_plan(self) -> Result<Self> {
        ensure!(
            self.unreachable < self.sources.len(),
            "No source answered. Try again."
        );
        ensure!(!self.requests.is_empty(), "No chapters available.");
        Ok(self)
    }
}

/// Older profiles may only have chapter IDs. Try up to three per source.
pub(super) async fn recover(client: &impl Catalog, chapters: &[(String, i64)]) -> Vec<SavedSource> {
    let mut names: HashMap<_, _> = client
        .list_sources()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|s| (s.id, (s.name, s.lang)))
        .collect();
    let mut attempts = HashMap::new();
    let mut sources = vec![];
    for (id, chapter) in chapters {
        let count = attempts.entry(id).or_insert(0);
        if *count >= 3 {
            continue;
        }
        *count += 1;
        if let Ok(details) = client.manga_of_chapter(*chapter).await {
            *count = 3;
            let (source_name, lang) = names.remove(id).unwrap_or_default();
            sources.push(SavedSource {
                source_id: id.clone(),
                source_name,
                lang,
                manga_id: details.id,
                thumbnail: details.thumbnail_url,
            });
        }
    }
    sources
}

/// The library snapshot is collected by the worker before launching the requests.
/// Keep source recovery and network waits outside the profile writer.
pub struct PlanSource {
    id: String,
    sources: Vec<SavedSource>,
    chapters: Vec<(String, i64)>,
}

impl PlanSource {
    pub fn from_book(id: String, db: &library::LibraryDb) -> Self {
        let book = db.find(&id).filter(|b| !b.is_imported());
        let sources = book.map(|b| b.sources.clone()).unwrap_or_default();
        let chapters = if sources.is_empty() {
            book.into_iter()
                .flat_map(|b| &b.chapters)
                .map(|c| (c.source_id.clone(), c.chapter_id))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            id,
            sources,
            chapters,
        }
    }
}

pub async fn load_plan(
    generation: u64,
    jobs: Vec<PlanSource>,
    client: impl Catalog,
    events: Sender<Event>,
    worker: async_channel::WeakSender<super::service::Request>,
    cancel: CancelFlag,
) {
    let requests = async {
        let load = |job: PlanSource| {
            let client = &client;
            async move {
                let recovered = job.sources.is_empty();
                let sources = if recovered {
                    recover(client, &job.chapters).await
                } else {
                    job.sources
                };
                let listing = if sources.is_empty() {
                    Err(anyhow::anyhow!(
                        "No source for this series could be found. Search for it once and add it to your library again."
                    ))
                } else {
                    chapter_lists(client, sources).await.for_plan()
                };
                (job.id, recovered, listing)
            }
        };
        // Each series already queries its sources in parallel.
        let mut results = futures_util::stream::iter(jobs)
            .map(load)
            .buffer_unordered(4);
        while let Some((id, recovered, listing)) = results.next().await {
            if cancel.is_cancelled() {
                break;
            }
            if let Ok(v) = &listing
                && let Some(worker) = worker.upgrade()
            {
                let backfill = if recovered { v.sources.clone() } else { vec![] };
                let _ = worker.try_send((
                    super::service::Command::ChapterTotal(id.clone(), v.requests.len(), backfill),
                    CancelFlag::new(),
                ));
            }
            if events
                .try_send(Event::PlanChapters(generation, id, listing))
                .is_err()
            {
                break;
            }
        }
    };
    tokio::select! { biased;
        _=cancel.cancelled()=>{},
        _=requests=>{}
    }
}

pub struct Lookup {
    pub generation: u64,
    pub title: String,
    pub sources: Vec<SavedSource>,
    pub search_result: bool,
}

impl Lookup {
    pub async fn load(
        mut self,
        client: catalog::SuwayomiClient,
        chapters: Vec<(String, i64)>,
        events: Sender<Event>,
        worker: async_channel::WeakSender<super::service::Request>,
    ) {
        let generation = self.generation;
        let backfill = self.sources.is_empty();
        if backfill {
            self.sources = recover(&client, &chapters).await;
        }
        let metadata = client.clone();
        let for_info = self.sources.clone();
        let tx = events.clone();
        tokio::spawn(async move {
            if let Some((mut info, thumbnails)) =
                fetch_details(&metadata, &for_info, chapters).await
            {
                let _ = tx.try_send(Event::TitleInfo(generation, Box::new(info.clone()), None));
                if let Some(cover) = load_cover(&metadata, thumbnails).await {
                    info.has_cover = true;
                    let _ = tx.try_send(Event::TitleInfo(generation, Box::new(info), Some(cover)));
                }
            }
        });
        // Search opens the best four. The Library asks all saved sources.
        if self.search_result {
            self.sources.truncate(4)
        }
        let listing = chapter_lists(&client, self.sources).await;
        if !listing.requests.is_empty()
            && let Some(worker) = worker.upgrade()
        {
            let recovered = if backfill {
                listing.sources.clone()
            } else {
                vec![]
            };
            let _ = worker.try_send((
                super::service::Command::ChapterTotal(
                    library::series_id(&self.title),
                    listing.requests.len(),
                    recovered,
                ),
                CancelFlag::new(),
            ));
        }
        let _ = events.try_send(Event::Chapters(generation, Ok(listing)));
    }
}

pub async fn details(
    client: &impl Catalog,
    sources: &[SavedSource],
) -> Option<(library::SeriesInfo, Option<Vec<u8>>)> {
    let (mut info, thumbnails) = fetch_details(client, sources, vec![]).await?;
    let cover = load_cover(client, thumbnails).await;
    info.has_cover = cover.is_some();
    Some((info, cover))
}

async fn fetch_details(
    client: &impl Catalog,
    sources: &[SavedSource],
    chapters: Vec<(String, i64)>,
) -> Option<(library::SeriesInfo, Vec<String>)> {
    let names = sources
        .iter()
        .map(|s| (s.source_id.clone(), s.source_name.clone()))
        .collect();
    let addresses = sources
        .iter()
        .map(|s| (s.manga_id, s.thumbnail.clone()))
        .collect();
    let (details, thumbnails) = sources::details::details_race(client, chapters, addresses).await;
    let details = details?;
    let info = super::series_info::series_info_from(&details, names, false, now());
    Some((info, thumbnails))
}

async fn load_cover(client: &impl Catalog, thumbnails: Vec<String>) -> Option<Vec<u8>> {
    let bytes = sources::details::first_picture(client, thumbnails).await?;
    tokio::task::spawn_blocking(move || super::series_info::small_cover(&bytes))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use catalog::{MangaDetails, fake::FakeCatalog};

    #[test]
    fn planner_loads_independent_titles_after_a_source_failure_and_stops_on_cancel() {
        let run = |cancelled: bool| {
            let client = FakeCatalog::new();
            let jobs = (1..=7)
                .map(|i| {
                    let id = format!("s{i}");
                    client.add_manga(&id, i, "Book");
                    client.set_chapters(i, vec![catalog::fake::chapter(i, i as f64, 100)]);
                    PlanSource {
                        id: id.clone(),
                        sources: vec![SavedSource {
                            source_id: id,
                            manga_id: i,
                            ..Default::default()
                        }],
                        chapters: vec![],
                    }
                })
                .collect();
            client.fail_source("s2", catalog::fake::Fault::Other);
            let (tx, rx) = async_channel::unbounded();
            let (work, commands) = async_channel::unbounded();
            let flag = CancelFlag::new();
            if cancelled {
                flag.cancel();
            }
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(load_plan(15, jobs, client, tx, work.downgrade(), flag));
            (rx, commands)
        };
        let (events, commands) = run(false);
        let mut seen = std::collections::HashSet::new();
        while let Ok(event) = events.try_recv() {
            let Event::PlanChapters(15, id, result) = event else {
                panic!("unexpected event")
            };
            assert_eq!(result.is_err(), id == "s2");
            if let Ok(listing) = result {
                assert_eq!(listing.requests[0].options[0].source_id, id);
            }
            seen.insert(id);
        }
        assert_eq!(seen.len(), 7);
        assert_eq!(commands.len(), 6);
        let (events, commands) = run(true);
        assert!(events.is_empty() && commands.is_empty());
    }

    #[test]
    fn saved_series_checks_all_sources_and_keeps_member_numbers_after_failures() {
        let client = FakeCatalog::new();
        let sources = (1..=8)
            .map(|i| {
                let id = format!("s{i}");
                client.add_manga(&id, i, "Book");
                client.set_chapters(i, vec![catalog::fake::chapter(i, i as f64, 100)]);
                SavedSource {
                    source_id: id,
                    manga_id: i,
                    ..Default::default()
                }
            })
            .collect();
        client.fail_source("s2", catalog::fake::Fault::Other);
        client.set_call_latency_ms(3);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listing = rt.block_on(chapter_lists(&client, sources));
        assert_eq!(listing.unreachable, 1);
        assert_eq!(listing.requests.len(), 7);
        assert!((2..=6).contains(&client.max_calls_in_flight()));
        for request in listing.requests {
            assert_eq!(request.options.len(), 1);
            let option = &request.options[0];
            assert_eq!(option.source_id, format!("s{}", option.chapter_id));
            assert_ne!(option.chapter_id, 2);
        }
    }

    #[test]
    fn empty_catalog_and_unreachable_sources_are_distinct_workspace_results() {
        let client = FakeCatalog::new();
        client.add_manga("one", 1, "Book");
        client.set_chapters(1, vec![]);
        let sources = vec![SavedSource {
            source_id: "one".into(),
            manga_id: 1,
            ..Default::default()
        }];
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listing = rt.block_on(chapter_lists(&client, sources.clone()));
        assert_eq!(listing.unreachable, 0);
        assert!(listing.requests.is_empty());
        client.fail_source("one", catalog::fake::Fault::Other);
        let failed = rt.block_on(chapter_lists(&client, sources));
        assert_eq!(failed.unreachable, 1);
        assert!(failed.requests.is_empty());
        let unlinked = rt.block_on(chapter_lists(&client, vec![]));
        assert!(unlinked.sources.is_empty() && unlinked.unreachable == 0);
    }

    #[test]
    fn legacy_source_recovery_uses_a_second_chapter_when_the_first_is_gone() {
        let client = FakeCatalog::new();
        client.set_details(
            17,
            MangaDetails {
                id: 7,
                title: "Book".into(),
                description: None,
                author: None,
                artist: None,
                genre: vec![],
                status: None,
                thumbnail_url: Some("thumb".into()),
            },
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let recovered = rt.block_on(recover(
            &client,
            &[("a".into(), 12), ("a".into(), 17), ("a".into(), 18)],
        ));
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].manga_id, 7);
        assert_eq!(recovered[0].thumbnail.as_deref(), Some("thumb"));
    }

    #[test]
    fn language_exclusions_and_metadata_reach_the_native_grid() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (events, rx) = async_channel::unbounded();
        let query = Query {
            client: FakeCatalog::new(),
            generation: 7,
            events,
            health: dir.path().join("health.json"),
            query: "Book".into(),
            settings: Settings {
                language: "es".into(),
                search_excluded_sources: vec!["excluded".into()],
                ..Default::default()
            },
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(tokio::task::LocalSet::new().run_until(async move {
            for (i, (source, lang)) in [("first", "es"), ("excluded", "es"), ("english", "en")]
                .into_iter()
                .enumerate()
            {
                query.client.add_extension(source, source, lang, source);
                query.client.install_extension(source).await?;
                query.client.add_manga(source, i as i64, "Book");
            }
            query.client.set_manga_details(
                0,
                MangaDetails {
                    id: 0,
                    title: "Book".into(),
                    description: Some("  A book  ".into()),
                    author: None,
                    artist: None,
                    genre: vec!["Mystery".into()],
                    status: None,
                    thumbnail_url: Some("cover".into()),
                },
            );
            query.client.set_bytes(
                "cover",
                include_bytes!("../../../docs/screenshots/library.jpg").to_vec(),
            );
            let (info, cover) = details(
                &query.client,
                &[SavedSource {
                    source_id: "first".into(),
                    manga_id: 0,
                    ..Default::default()
                }],
            )
            .await
            .unwrap();
            assert_eq!(info.description, "A book");
            assert!(cover.unwrap().starts_with(&[0xff, 0xd8]));
            query.start(CancelFlag::new());
            let mut hits = vec![];
            let mut tags = vec![];
            while let Ok(event) = rx.recv().await {
                match event {
                    Event::InstalledSources(installed, _) => assert_eq!(installed.len(), 3),
                    Event::Search(7, Update::Results(found, _, total, _)) => {
                        assert_eq!(total, 2);
                        hits = found;
                    }
                    Event::Search(7, Update::Tags(batch)) => tags.extend(batch),
                    Event::Search(7, Update::Finished(result)) => {
                        result?;
                        break;
                    }
                    _ => panic!("unexpected update"),
                }
            }
            assert_eq!(hits.len(), 1);
            // Language affects ranking. Exclusions determine which sources are skipped.
            assert_eq!(hits[0].members.len(), 2);
            assert!(
                !hits[0]
                    .members
                    .iter()
                    .any(|m| m.candidate.source_id == "excluded")
            );
            assert_eq!(hits[0].best().candidate.source_id, "first");
            assert_eq!(tags, vec![(("first".into(), 0), vec!["Mystery".into()])]);
            assert_eq!(saved_sources(&hits[0], 8)[0].manga_id, 0);
            Ok::<_, anyhow::Error>(())
        }))
    }
}
