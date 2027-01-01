//! One background owner for the local catalog. Library and reader commands
//! remain available while Java starts or while the browser is downloading.
use crate::service::Event;
use anyhow::{Context, Result};
use async_channel::Sender;
use catalog::{RunningServer, SuwayomiClient, browser};
use library::{AppPaths, JsonFile, SetupStep, SourceState};
use mangapoint_desktop_core::{
    self as core, BootState, MAX_RESTARTS, RESTART_ERROR, RESTART_WINDOW, RestartBudget,
    WATCH_INTERVAL,
};
use std::time::Instant;
use tokio::{sync::watch, task::JoinHandle};

#[derive(Clone, Copy)]
struct Request {
    generation: u64,
    browser: bool,
    remove_browser: bool,
}

type Connection = Option<(u64, Result<SuwayomiClient, String>)>;

pub struct Engine {
    request: watch::Sender<Request>,
    connection: watch::Receiver<Connection>,
    task: JoinHandle<()>,
}

impl Engine {
    pub fn new(paths: AppPaths, settings: &library::Settings, events: Sender<Event>) -> Self {
        let installed = core::installed(&paths);
        let _ = events.try_send(Event::Installed(installed));
        let auto = installed || settings.setup_step == SetupStep::Done;
        // The debug walkthrough skips onboarding in a fresh temporary profile.
        // It must never trigger provisioning just by opening an empty Library.
        #[cfg(debug_assertions)]
        let auto = auto
            && !(std::env::var_os("MANGAPOINT_NATIVE_SMOKE").is_some()
                && std::env::var_os("MANGAPOINT_HOME").is_some());
        let (request, rx) = watch::channel(Request {
            generation: u64::from(auto),
            browser: settings.browser_support,
            remove_browser: false,
        });
        let (tx, connection) = watch::channel(None);
        let task = tokio::task::spawn_local(supervise(paths, events, rx, tx, WATCH_INTERVAL));
        Self {
            request,
            connection,
            task,
        }
    }

    pub fn start(&self, browser: bool) {
        self.request.send_modify(|r| {
            r.generation += 1;
            r.remove_browser = r.browser && !browser;
            r.browser = browser;
        });
    }

    pub fn current(&self) -> Option<SuwayomiClient> {
        let latest = self.request.borrow().generation;
        match self.connection.borrow().as_ref() {
            Some((id, Ok(client))) if *id == latest => Some(client.clone()),
            _ => None,
        }
    }

    /// Snapshot the connection request without borrowing the worker while
    /// Java starts. If browser support is toggled again in the meantime, the
    /// next generation also satisfies the pending request.
    pub fn client(&self) -> impl Future<Output = Result<SuwayomiClient>> + use<> {
        let latest = self.request.borrow().generation;
        let mut connection = self.connection.clone();
        async move {
            anyhow::ensure!(latest > 0, "Install the catalog engine to use sources.");
            let state = connection
                .wait_for(|v| v.as_ref().is_some_and(|(id, _)| *id >= latest))
                .await
                .context("Catalog supervisor stopped")?;
            let (_, result) = state.as_ref().unwrap();
            result.clone().map_err(anyhow::Error::msg)
        }
    }
    pub async fn stop(self) {
        drop(self.request);
        let _ = self.task.await;
    }
}

async fn supervise(
    paths: AppPaths,
    events: Sender<Event>,
    mut request: watch::Receiver<Request>,
    connection: watch::Sender<Connection>,
    interval: std::time::Duration,
) {
    let report = |phase| {
        let _ = events.try_send(Event::Boot(phase));
    };
    let mut budget = RestartBudget::new();
    if request.borrow().generation == 0 && request.changed().await.is_err() {
        return;
    }
    let mut crashed = false;
    loop {
        let options = *request.borrow_and_update();
        connection.send_replace(None);
        report(BootState::Starting {
            message: if crashed {
                "The catalog engine stopped; restarting…"
            } else {
                "Preparing…"
            }
            .into(),
            percent: None,
        });
        let launch = async {
            core::stop_leftover_servers(&paths.server_data_dir()).await;
            if options.remove_browser
                && !crashed
                && let Err(e) = browser::remove(&paths.server_data_dir())
            {
                let _ = events.try_send(Event::Warning(format!(
                    "Could not remove browser support: {e}"
                )));
            }
            let server = core::start_engine(&paths, options.browser, report).await?;
            if let Err(e) = add_store(&paths, &server).await {
                let _ = events.try_send(Event::Warning(format!(
                    "Could not add the source catalog: {e}"
                )));
            }
            Ok::<_, String>(server)
        };
        // Dropping the in-flight startup future also kills a partially started
        // child. It cannot overwrite a later attempt or outlive the app.
        let result = tokio::select! {
            biased;
            change = request.changed() => {
                if change.is_err() { return }
                crashed = false;
                continue;
            }
            result = launch => result,
        };
        let failure = match result {
            Ok(mut server) => {
                connection.send_replace(Some((options.generation, Ok(server.client.clone()))));
                let _ = events.try_send(Event::CatalogPort(server.port));
                report(BootState::Ready);
                loop {
                    tokio::select! {
                        changed = request.changed() => {
                            connection.send_replace(None);
                            let _ = server.stop().await;
                            if changed.is_err() { return }
                            crashed = false;
                            break;
                        }
                        _ = tokio::time::sleep(interval) => {
                            if server.has_exited() {
                                tracing::warn!("The catalog engine stopped unexpectedly. {}", server.log_tail(1500));
                                connection.send_replace(None);
                                crashed = true;
                                break;
                            }
                        }
                    }
                }
                if !crashed || budget.allow(Instant::now(), MAX_RESTARTS, RESTART_WINDOW) {
                    continue;
                }
                budget.clear();
                RESTART_ERROR.to_owned()
            }
            Err(error) => error,
        };
        connection.send_replace(Some((options.generation, Err(failure.clone()))));
        tracing::error!("{failure}");
        report(BootState::Failed(failure));
        if request.changed().await.is_err() {
            return;
        }
        crashed = false;
    }
}

async fn add_store(paths: &AppPaths, server: &RunningServer) -> Result<()> {
    let file = JsonFile::<SourceState>::new(paths.sources_file());
    let mut state = file.load();
    if !state.default_store_added {
        sources::SourceManager::new(&server.client)
            .ensure_default_store(&mut state)
            .await?;
        file.save(&state)?;
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

    fn fixture(paths: &AppPaths) {
        let install = paths
            .suwayomi_dir()
            .join(format!("suwayomi-{}", catalog::release::VERSION_TAG));
        fs::create_dir_all(install.join("bin")).unwrap();
        fs::write(install.join("bin/Suwayomi-Server.jar"), []).unwrap();
        fs::create_dir_all(install.join("jre/bin")).unwrap();
        let program = install.join("jre/bin/java");
        fs::write(&program, include_bytes!("../tests/fixtures/catalog.py")).unwrap();
        fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn first_run_waits_for_consent_and_stops_without_launching() {
        let temp = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(temp.path());
        let (tx, rx) = async_channel::unbounded();
        tokio::task::LocalSet::new()
            .run_until(async {
                let engine = Engine::new(paths.clone(), &library::Settings::default(), tx);
                assert!(matches!(rx.recv().await, Ok(Event::Installed(false))));
                assert!(engine.client().await.is_err());
                tokio::task::yield_now().await;
                assert!(rx.is_empty());
                engine.stop().await;
                assert!(!paths.suwayomi_dir().exists());
            })
            .await;
    }

    async fn wait_for_boot(rx: &async_channel::Receiver<Event>) -> BootState {
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                match rx.recv().await.unwrap() {
                    Event::Boot(phase @ (BootState::Ready | BootState::Failed(_))) => return phase,
                    Event::Warning(message) => panic!("{message}"),
                    _ => {}
                }
            }
        })
        .await
        .expect("catalog did not finish starting")
    }

    #[tokio::test]
    #[ignore = "launches the offline Python catalog with a delayed response"]
    async fn source_refresh_does_not_block_profile_writes() {
        use crate::service::{self, Command};
        let temp = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(temp.path());
        fixture(&paths);
        let home = paths.clone();
        let (events, rx) = async_channel::unbounded();
        let (tx, commands) = async_channel::unbounded();
        let worker = tx.downgrade();
        let thread = std::thread::spawn(move || {
            service::run(commands, events, worker, home, Default::default())
        });
        assert_eq!(wait_for_boot(&rx).await, BootState::Ready);
        let gate = paths.server_data_dir().join("fixture.hold");
        fs::write(&gate, []).unwrap();
        let send = |command| tx.try_send((command, pipeline::CancelFlag::new())).unwrap();
        send(Command::Discover);
        let wait_for = |path: std::path::PathBuf| async move {
            tokio::time::timeout(Duration::from_secs(2), async {
                while !path.exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .is_ok()
        };
        let blocked = wait_for(paths.server_data_dir().join("fixture.waiting")).await;
        send(Command::SaveLayout(Default::default()));
        let saved = wait_for(paths.root.join("export-layout.json")).await;
        fs::remove_file(gate).unwrap();
        let refresh = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Event::SourceList(items) = rx.recv().await.unwrap() {
                    return items.len();
                }
            }
        })
        .await;
        send(Command::Quit);
        thread.join().unwrap().unwrap();
        assert!(blocked, "the catalog did not enter the delayed response");
        assert!(saved, "the local profile write stalled on source discovery");
        assert_eq!(refresh.unwrap(), 2);
    }

    #[tokio::test]
    #[ignore = "launches the offline Python catalog in a temporary Linux profile"]
    async fn real_child_restart_limit_manual_retry_and_shutdown() {
        let temp = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(temp.path());
        fixture(&paths);
        let (events, rx) = async_channel::unbounded();
        let (request, commands) = watch::channel(Request {
            generation: 1,
            browser: false,
            remove_browser: false,
        });
        let (tx, connection) = watch::channel(None);
        let task = tokio::spawn(supervise(
            paths.clone(),
            events,
            commands,
            tx,
            Duration::from_millis(25),
        ));
        let engine = Engine {
            request,
            connection,
            task,
        };
        let pid = || fs::read_to_string(paths.server_data_dir().join("fixture.pid")).unwrap();
        for _ in 0..=MAX_RESTARTS {
            assert_eq!(wait_for_boot(&rx).await, BootState::Ready);
            let client = engine.client().await.unwrap();
            assert_eq!(client.list_sources().await.unwrap().len(), 2);
            assert!(
                JsonFile::<SourceState>::new(paths.sources_file())
                    .load()
                    .default_store_added
            );
            fs::write(paths.server_data_dir().join("fixture.stop"), []).unwrap();
        }
        assert_eq!(
            wait_for_boot(&rx).await,
            BootState::Failed(RESTART_ERROR.into())
        );
        assert!(engine.current().is_none());
        assert!(engine.client().await.is_err());
        let old = pid();
        engine.start(false);
        assert_eq!(wait_for_boot(&rx).await, BootState::Ready);
        assert_ne!(old, pid());
        let live = pid();
        engine.stop().await;
        assert!(!std::path::Path::new("/proc").join(live).exists());
    }
}
