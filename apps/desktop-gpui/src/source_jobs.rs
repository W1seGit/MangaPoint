//! Catalog operations run on the service runtime, including when a foreground
//! download is active. Only the UI events cross back to the GPUI thread.
use super::{Event, JsonFile, Sender, Service, SourceState};
use catalog::{Catalog, Extension};
use sources::SourceManager;
use std::path::Path;

/// Extension mutations share one lock. Inventory reads may be superseded by
/// a new request. Neither kind of network I/O holds up local profile writes.
#[derive(Default)]
pub(super) struct SourceJobs {
    mutations: std::sync::Arc<tokio::sync::Mutex<()>>,
    discovery: Option<tokio::task::JoinHandle<()>>,
}

impl Service {
    pub(super) fn discover_sources(&mut self) {
        if let Some(previous) = self.sources.discovery.take() {
            previous.abort();
        }
        let client = self.client();
        let language = self.settings.language.clone();
        let events = self.events.clone();
        let path = self.paths.health_file();
        self.sources.discovery = Some(tokio::task::spawn_local(async move {
            let result: anyhow::Result<_> = async {
                let client = client.await?;
                Ok(SourceManager::new(&client).installed(&language).await?)
            }
            .await;
            match result {
                Ok(items) => {
                    let mut sources: Vec<_> = items.iter().map(|i| i.source.clone()).collect();
                    sources.sort_by_cached_key(|s| s.name.to_lowercase());
                    let _ = events.try_send(Event::SourceList(items));
                    let _ = events
                        .try_send(Event::InstalledSources(sources, JsonFile::new(path).load()));
                }
                Err(error) => {
                    let _ = events.try_send(Event::DiscoveryFailed(error.to_string()));
                }
            }
        }));
    }

    pub(super) fn change_extensions(&self, action: Action) {
        let lock = self.sources.mutations.clone();
        let client = self.client();
        let events = self.events.clone();
        let paths = self.paths.clone();
        tokio::task::spawn_local(async move {
            let _pending = lock.lock().await;
            extension_job(client.await, paths, events, action).await;
        });
    }

    pub(super) fn check_sources(&self, jobs: Vec<(catalog::Source, sources::CheckOptions)>) {
        let client = self.client();
        let events = self.events.clone();
        let path = self.paths.health_file();
        tokio::task::spawn_local(async move {
            match client.await {
                Ok(client) => retest(&client, jobs, &path, &events).await,
                Err(error) => {
                    let _ = events.try_send(Event::TestsStopped);
                    let _ = events.try_send(Event::Warning(error.to_string()));
                }
            }
        });
    }
}

pub enum Action {
    List,
    Add(String),
    Recommended(&'static str),
    Install(String),
    Remove(String),
}

async fn update_store(
    client: &impl Catalog,
    paths: &library::AppPaths,
    action: Action,
) -> anyhow::Result<Vec<Extension>> {
    let manager = SourceManager::new(client);
    let file = JsonFile::<SourceState>::new(paths.sources_file());
    let mut state = file.load();
    if !state.default_store_added {
        manager.ensure_default_store(&mut state).await?;
        file.save(&state)?;
    }
    let extensions = match action {
        Action::List => return Ok(client.fetch_extensions().await?),
        Action::Add(url) => Some(manager.add_store(&mut state, &url).await?),
        Action::Install(pkg) => {
            manager.install_custom(&mut state, &pkg).await?;
            None
        }
        Action::Recommended(id) => {
            manager
                .answer(&mut state, id, library::Choice::Install)
                .await?;
            None
        }
        Action::Remove(pkg) => {
            manager.remove(&mut state, &pkg).await?;
            None
        }
    };
    file.save(&state)?;
    // The catalog order is also the order in the original sources dialog.
    let extensions = match extensions {
        Some(items) => items,
        None => client.fetch_extensions().await?,
    };
    Ok(extensions)
}

/// The service serializes extension mutations so successive installations
/// cannot overwrite each other's choices. Report completion independently of
/// the download queue, including when the dialog was closed in the meantime.
async fn extension_job(
    client: anyhow::Result<catalog::SuwayomiClient>,
    paths: library::AppPaths,
    events: Sender<Event>,
    action: Action,
) {
    let fail = match action {
        Action::List => "Could not load sources",
        Action::Add(_) => "Could not add that store",
        Action::Remove(_) => "Could not remove it",
        _ => "Could not install it",
    };
    let success = match action {
        Action::List => None,
        Action::Add(_) => Some(""),
        Action::Remove(_) => Some("Source removed."),
        _ => Some("Installed. Press Retest to check it."),
    };
    let result = async {
        let client = client?;
        update_store(&client, &paths, action).await
    }
    .await;
    match result {
        Ok(items) => {
            let count = items.len();
            let _ = events.try_send(Event::Store(items));
            if let Some(message) = success {
                let _ = events.try_send(Event::Success(if message.is_empty() {
                    format!("Store added: {count} extensions available.")
                } else {
                    message.to_string()
                }));
                let _ = events.try_send(Event::RefreshSources);
            }
        }
        Err(error) => {
            let _ = events.try_send(Event::ExtensionError(format!("{fail}: {error}")));
        }
    }
}

async fn retest(
    client: &impl Catalog,
    jobs: Vec<(catalog::Source, sources::CheckOptions)>,
    path: &Path,
    events: &Sender<Event>,
) {
    let file = JsonFile::<library::HealthDb>::new(path.to_owned());
    sources::test_many(client, jobs, 3, |source, test| {
        let mut health = file.load();
        health.record_test(&source.id, &source.name, test.clone());
        if let Err(e) = file.save(&health) {
            let _ = events.try_send(Event::Warning(e.to_string()));
        }
        let _ = events.try_send(Event::Tested(source.id.clone(), test.clone()));
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::{Action, SourceManager, retest, update_store};
    use catalog::fake::{FakeCatalog, chapter};
    use library::{AppPaths, HealthDb, JsonFile, SourceState, Verdict};

    #[tokio::test]
    async fn custom_store_install_retest_and_remove() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::new(temp.path());
        let client = FakeCatalog::new();
        client.add_extension("extra", "Extra", "en", "extra-en");
        client.add_manga("extra-en", 1, "Reading");
        client.set_chapters(1, vec![chapter(7, 1., 0)]);
        client.set_pages(7, &["page.jpg"]);
        client.set_bytes(
            "page.jpg",
            include_bytes!("../../../docs/screenshots/series.jpg").to_vec(),
        );
        let url = "https://store.example/index.min.json";
        let all = update_store(&client, &paths, Action::Add(url.into())).await?;
        assert_eq!(all.len(), 1);
        assert_eq!(
            JsonFile::<SourceState>::new(paths.sources_file())
                .load()
                .custom_stores,
            [url]
        );
        assert!(
            update_store(&client, &paths, Action::Add("file:///wrong".into()))
                .await
                .is_err()
        );
        update_store(&client, &paths, Action::Install("extra".into())).await?;
        let installed = SourceManager::new(&client).installed("en").await?;
        assert_eq!(installed.len(), 1);
        let (tx, rx) = async_channel::unbounded();
        retest(
            &client,
            vec![(installed[0].source.clone(), Default::default())],
            &paths.health_file(),
            &tx,
        )
        .await;
        assert!(
            matches!(rx.try_recv(),Ok(crate::Event::Tested(_,record)) if record.verdict==Verdict::Pass)
        );
        let health = JsonFile::<HealthDb>::new(paths.health_file()).load();
        assert_eq!(health.latest("extra-en").unwrap().verdict, Verdict::Pass);
        update_store(&client, &paths, Action::Remove("extra".into())).await?;
        assert!(!client.is_installed("extra"));
        let state = JsonFile::<SourceState>::new(paths.sources_file()).load();
        assert!(state.custom_extensions.is_empty());
        assert_eq!(state.custom_stores, [url]);
        Ok(())
    }
}
