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
        ensure!(!sources.is_empty(), "No sources are installed yet.");
        sources.retain(|s| !self.settings.search_excluded_sources.contains(&s.id));
        ensure!(
            !sources.is_empty(),
            "No source is chosen. Open Sources and choose at least one."
        );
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

pub async fn details(
    client: &impl catalog::Catalog,
    sources: &[SavedSource],
) -> Option<(library::SeriesInfo, Option<Vec<u8>>)> {
    let names: Vec<_> = sources
        .iter()
        .map(|s| (s.source_id.clone(), s.source_name.clone()))
        .collect();
    for source in sources.iter().take(4) {
        let Ok(Ok(details)) = tokio::time::timeout(
            Duration::from_secs(15),
            client.manga_details(source.manga_id),
        )
        .await
        else {
            continue;
        };
        let mut cover = None;
        if let Some(path) = details.thumbnail_url.as_ref().or(source.thumbnail.as_ref())
            && let Ok(Ok(bytes)) =
                tokio::time::timeout(Duration::from_secs(12), client.get_bytes(path)).await
        {
            cover = super::series_info::small_cover(&bytes);
        }
        let info = super::series_info::series_info_from(&details, names, cover.is_some(), now());
        return Some((info, cover));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use catalog::{MangaDetails, fake::FakeCatalog};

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
