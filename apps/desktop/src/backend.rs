//! Starting, stopping and restarting the local catalog server.

use crate::state::{paths, AppState, BootState, Services};
use catalog::{browser, RunningServer};
use dioxus::prelude::*;
use library::Choice;
use mangapoint_desktop_core::{
    self as engine, InstanceLock, RestartBudget, MAX_RESTARTS, RESTART_WINDOW, WATCH_INTERVAL,
};
pub use mangapoint_desktop_core::{acquire_instance_lock, LockError};
use sources::SourceManager;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tracing::{error, info, warn};

static SERVER: Mutex<Option<RunningServer>> = Mutex::new(None);

/// Bumped at every boot, so a watchdog from an earlier boot knows to stop.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// One start of the engine at a time: the watchdog's restart, "Try again" and
/// the browser switches must not each start one.
static BOOTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Set once the app is closing, so nothing starts an engine after that.
static CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RESTARTS: Mutex<RestartBudget> = Mutex::new(RestartBudget::new());

/// Bring the server up, showing progress, and publish it to the app.
/// Safe to call again: any server already running is stopped first.
///
/// The first run does not download the engine by itself: with it missing, this
/// stops at [`BootState::NeedsEngine`] until called again with `install` set.
pub async fn boot(state: AppState, install: bool) {
    boot_with(state, install, "Preparing…").await;
}

async fn boot_with(state: AppState, install: bool, first_message: &str) {
    let _one_at_a_time = BOOTING.lock().await;
    if CLOSING.load(Ordering::SeqCst) {
        return;
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let mut boot = state.boot;
    let mut services = state.services;
    services.set(None);
    crate::covers::set_client(None);
    let installed = engine::installed(paths());
    if !installed && !install && state.ui.settings.peek().setup_step != library::SetupStep::Done {
        boot.set(BootState::NeedsEngine);
        return;
    }
    boot.set(BootState::Starting {
        message: first_message.into(),
        percent: None,
    });
    stop_running().await;
    engine::stop_leftover_servers(&paths().server_data_dir()).await;

    match start(state).await {
        Ok(_) if CLOSING.load(Ordering::SeqCst) => {
            // The app closed while the engine was starting: do not leave it behind.
            if let Some(mut server) = SERVER.lock().unwrap().take() {
                server.kill_now();
            }
        }
        Ok(svc) => {
            crate::covers::set_client(Some(svc.client.clone()));
            services.set(Some(svc));
            // Make sure the default extension store is known.
            if let Some(client) = state.client() {
                let mut sources = state.sources.read().clone();
                let was_added = sources.default_store_added;
                let result = SourceManager::new(&*client)
                    .ensure_default_store(&mut sources)
                    .await;
                let mut s = state.sources;
                s.set(sources);
                state.save_sources();
                match result {
                    Ok(()) if !was_added => info!("Added the default source catalog (Keiyoushi)"),
                    Ok(()) => {}
                    Err(e) => state.error(format!("Could not add the source catalog: {e}")),
                }
            }
            info!("Ready");
            boot.set(BootState::Ready);
            // If the engine dies later (out of memory, a crash), notice and restart it.
            // Boxed because the watchdog can itself call `boot_with`.
            let watcher: Pin<Box<dyn Future<Output = ()>>> =
                Box::pin(watch_engine(state, generation));
            dioxus::core::spawn_forever(watcher);
            // Downloads that were waiting when the app closed carry on.
            crate::ui::work::ensure_queue_running(state);
            crate::ui::work::restore_export(state);
        }
        Err(message) => {
            error!("{message}");
            boot.set(BootState::Failed(message));
        }
    }
}

/// While the engine is up, check every few seconds that its process is still
/// running; if it died, start it again, within the restart budget.
async fn watch_engine(state: AppState, generation: u64) {
    let mut boot = state.boot;
    let mut services = state.services;
    loop {
        tokio::time::sleep(WATCH_INTERVAL).await;
        if GENERATION.load(Ordering::SeqCst) != generation {
            return; // A newer boot (or a deliberate restart) took over.
        }
        let died = {
            let mut guard = SERVER.lock().unwrap();
            let gone = guard.as_mut().is_some_and(|s| s.has_exited());
            if gone {
                guard.take()
            } else {
                None
            }
        };
        let Some(dead) = died else { continue };
        warn!(
            "The catalog engine stopped by itself. End of its log:\n{}",
            dead.log_tail(1500)
        );
        drop(dead);
        let allowed = RESTARTS
            .lock()
            .unwrap()
            .allow(Instant::now(), MAX_RESTARTS, RESTART_WINDOW);
        if !allowed {
            RESTARTS.lock().unwrap().clear();
            services.set(None);
            crate::covers::set_client(None);
            let message = engine::RESTART_ERROR.to_string();
            error!("{message}");
            boot.set(BootState::Failed(message));
            return;
        }
        info!("Restarting the catalog engine");
        boot_with(state, true, "The catalog engine stopped; restarting…").await;
        return; // The new boot starts its own watchdog.
    }
}

async fn start(state: AppState) -> Result<Services, String> {
    let mut boot = state.boot;
    let browser = state.ui.settings.read().browser_support;
    let server = engine::start_engine(paths(), browser, |phase| boot.set(phase)).await?;
    let services = Services {
        client: Arc::new(server.client.clone()),
        port: server.port,
        data_dir: paths().server_data_dir(),
    };
    *SERVER.lock().unwrap() = Some(server);
    Ok(services)
}

async fn stop_running() {
    let server = SERVER.lock().unwrap().take();
    if let Some(server) = server {
        info!("Stopping the catalog server");
        let _ = server.stop().await;
    }
}

/// End the server right now. Used when the window closes or on Ctrl+C.
pub fn shutdown() {
    // Nothing should restart it from here on.
    CLOSING.store(true, Ordering::SeqCst);
    GENERATION.fetch_add(1, Ordering::SeqCst);
    if let Some(mut server) = SERVER.lock().unwrap().take() {
        info!("Closing: stopping the catalog server");
        server.kill_now();
    }
    // Only now may another copy of the app start: its engine can use the database.
    release_instance_lock();
}

static INSTANCE_LOCK: Mutex<Option<InstanceLock>> = Mutex::new(None);

/// Keep `lock` until [`shutdown`] (or the process ends).
pub fn keep_instance_lock(lock: InstanceLock) {
    *INSTANCE_LOCK.lock().unwrap() = Some(lock);
}

fn release_instance_lock() {
    INSTANCE_LOCK.lock().unwrap().take();
}

/// Turn browser support on and restart the server so it downloads and uses it.
pub async fn enable_browser(state: AppState) {
    info!("Turning on browser support; restarting the catalog server");
    let mut settings = state.ui.settings;
    settings.write().browser_support = true;
    state.save_settings();
    boot(state, true).await;
}

/// Turn browser support off and delete the downloaded runtime.
pub async fn disable_browser(state: AppState) {
    info!("Turning off browser support and deleting its files");
    let mut settings = state.ui.settings;
    settings.write().browser_support = false;
    state.save_settings();
    stop_running().await;
    let dir = paths().server_data_dir();
    let freed = browser::size_on_disk(&dir);
    match browser::remove(&dir) {
        Ok(()) => info!("Removed browser support ({} MB freed)", freed / 1_000_000),
        Err(e) => state.error(format!("Could not remove browser support: {e}")),
    }
    boot(state, true).await;
}

/// Install a built-in source. Returns whether it was installed.
pub async fn install_default(state: AppState, id: &str) -> bool {
    let Some(client) = state.client() else {
        return false;
    };
    let Some(default) = sources::defaults::find(id) else {
        return false;
    };
    info!("Installing source {}…", default.name);
    let started = Instant::now();
    let mut sources_state = state.sources.read().clone();
    let result = SourceManager::new(&*client)
        .answer(&mut sources_state, id, Choice::Install)
        .await;
    let mut s = state.sources;
    s.set(sources_state);
    state.save_sources();
    match result {
        Ok(()) => {
            info!(
                "Installed source {} in {:.1}s",
                default.name,
                started.elapsed().as_secs_f32()
            );
            true
        }
        Err(e) => {
            state.error(format!("Could not install {}: {e}", default.name));
            false
        }
    }
}
