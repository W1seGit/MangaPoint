//! Catalog lifecycle and profile ownership for both desktop renderers.
//! The web build has no dependency on a process manager or a desktop runtime.

use catalog::provision::Progress;
use catalog::release::{current_asset, VERSION_TAG};
use catalog::server::read_tail;
use catalog::{browser, provision, RunningServer, ServerConfig};
use library::AppPaths;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tracing::{info, warn};
// Plain formatting functions also used by the Dioxus frontend.
#[rustfmt::skip]
#[path = "../../ui/src/logic/format.rs"]
pub mod wording;
pub mod chooser;
#[cfg(debug_assertions)]
pub mod debug_import;
pub mod drive_identity;
pub mod export;
pub mod extensions;
mod logfile;
pub mod reader_target;
pub mod reading;
pub mod reading_state;
pub mod updates;
use tracing_subscriber::fmt::time::SystemTime;
use tracing_subscriber::EnvFilter;

/// What the console shows by default: MangaPoint's own progress messages
/// (installing, searching, exporting…) and real errors from anything else.
/// Set `MANGAPOINT_LOG` to change it, for example
/// `MANGAPOINT_LOG=mangapoint=debug,warn`.
const DEFAULT_LOG: &str = "mangapoint=info,error";

pub fn init_logging(paths: &AppPaths) {
    let filter =
        EnvFilter::try_from_env("MANGAPOINT_LOG").unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG));
    // The log is kept in the data folder (added to at every start, rolled over
    // at a size limit); a debug build also prints it.
    let file = logfile::LogFile::open(paths.root().join("logs")).ok();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_timer(SystemTime)
        .with_writer(logfile::Sink(file))
        .compact()
        .try_init();
    // A crash leaves its reason in the log.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("The app crashed: {info}");
        previous(info);
    }));
}

#[derive(Clone, PartialEq, Debug)]
pub enum BootState {
    Starting {
        message: String,
        percent: Option<u8>,
    },
    Ready,
    /// The first run: the catalog engine is not on this computer, and nothing is
    /// downloaded until the user says so.
    NeedsEngine,
    Failed(String),
}

/// How often the running engine is checked.
pub const WATCH_INTERVAL: Duration = Duration::from_secs(5);
/// Automatic restarts allowed within [`RESTART_WINDOW`] before giving up.
pub const MAX_RESTARTS: usize = 3;
pub const RESTART_WINDOW: Duration = Duration::from_secs(600);

/// How many times the engine may be restarted automatically in a time window.
#[derive(Default)]
pub struct RestartBudget {
    times: Vec<Instant>,
}

impl RestartBudget {
    pub const fn new() -> Self {
        Self { times: Vec::new() }
    }

    /// Record a restart at `now` if the budget allows one; false if the
    /// engine has already been restarted `max` times within `window`.
    pub fn allow(&mut self, now: Instant, max: usize, window: Duration) -> bool {
        self.times
            .retain(|t| now.saturating_duration_since(*t) < window);
        if self.times.len() >= max {
            return false;
        }
        self.times.push(now);
        true
    }

    pub fn clear(&mut self) {
        self.times.clear();
    }
}

pub const RESTART_ERROR: &str =
    "The catalog engine keeps stopping, so it was not restarted again. \
    Its log is in the data folder under server-data/logs. Try again, \
    and if it keeps happening restart the app or your computer.";

pub fn installed(paths: &AppPaths) -> bool {
    provision::locate_install(&paths.suwayomi_dir().join(format!("suwayomi-{VERSION_TAG}"))).is_ok()
}

/// Start one engine. Polling the browser download ends with this future, so a
/// delayed progress report can never overwrite the final ready or failed state.
pub async fn start_engine(
    paths: &AppPaths,
    browser_support: bool,
    mut report: impl FnMut(BootState),
) -> Result<RunningServer, String> {
    let asset = current_asset().map_err(|e| e.to_string())?;

    info!("Checking for the catalog engine (Suwayomi {VERSION_TAG})");
    let mut last_percent = 255u8;
    let mut logged_quarter = 255u64;
    let mut downloaded = false;
    let install = provision(&paths.suwayomi_dir(), &asset, |p| {
        let (message, percent) = match p {
            Progress::Downloading {
                done,
                total: Some(t),
            } if t > 0 => {
                downloaded = true;
                let quarter = done * 4 / t;
                if quarter != logged_quarter {
                    logged_quarter = quarter;
                    info!(
                        "Downloading the catalog engine ({} MB)… {}%",
                        t / 1_000_000,
                        quarter * 25
                    );
                }
                let pct = (done * 100 / t) as u8;
                (format!("Downloading the catalog engine… {pct}%"), Some(pct))
            }
            Progress::Downloading { .. } => ("Downloading the catalog engine…".to_string(), None),
            Progress::Verifying => {
                info!("Download finished; checking its checksum");
                ("Checking the download…".to_string(), None)
            }
            Progress::Extracting => {
                info!("Checksum matches; unpacking (this takes a minute)");
                ("Unpacking…".to_string(), None)
            }
            Progress::Done => return,
        };
        // Redraw only when the percentage actually moves.
        if percent != Some(last_percent) {
            last_percent = percent.unwrap_or(255);
            report(BootState::Starting { message, percent });
        }
    })
    .await
    .map_err(|e| format!("Could not install the catalog engine: {e}"))?;
    if downloaded {
        info!("Catalog engine installed in {}", install.dir.display());
    } else {
        info!("Catalog engine already installed");
    }

    let browser_on = browser_support && browser::supported();
    let config = ServerConfig {
        install,
        data_dir: paths.server_data_dir(),
        browser_support: browser_on,
    };
    let needs_browser_download = browser_on && !browser::is_installed(&config.data_dir);
    if needs_browser_download {
        info!("Starting the catalog server; browser support is on, so it will download about 270 MB first");
    } else {
        info!(
            "Starting the catalog server (browser support {})",
            if browser_on { "on" } else { "off" }
        );
    }
    report(BootState::Starting {
        message: if needs_browser_download {
            "Starting, and downloading browser support (about 270 MB)…".into()
        } else {
            "Starting the catalog engine…".into()
        },
        percent: None,
    });

    // While the server starts it may download browser support; show how far along it is.
    let log = config.data_dir.join("logs").join("mangapoint-server.log");
    let started_at = Instant::now();
    let server = RunningServer::start(&config);
    tokio::pin!(server);
    let mut last = None;
    let server = loop {
        tokio::select! {
            result = &mut server => break result,
            _ = tokio::time::sleep(Duration::from_millis(800)), if browser_on => {
                if let Some(p) = browser::download_progress(&read_tail(&log, 4096)) {
                    if last != Some(p.percent) {
                        last = Some(p.percent);
                        report(BootState::Starting {
                            message: format!("Downloading browser support… {}%", p.percent),
                            percent: Some(p.percent),
                        });
                    }
                }
            }
        }
    }
    .map_err(|e| format!("The catalog engine did not start: {e}"))?;
    info!(
        "Catalog server ready on 127.0.0.1:{} after {:.1}s (local only, password protected)",
        server.port,
        started_at.elapsed().as_secs_f32()
    );

    Ok(server)
}

const ROOT_DIR_ARG: &str = "-Dsuwayomi.tachidesk.config.server.rootDir=";

/// Is this command line a Suwayomi server using `data_dir`?
///
/// Matching on the command line (rather than a remembered process id) finds
/// a server left behind however the last run ended, and cannot be fooled by
/// a recycled process id.
fn is_our_server(cmd: &[String], data_dir: &str) -> bool {
    let norm = |p: &str| {
        if cfg!(windows) || p.as_bytes().get(1) == Some(&b':') {
            p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
        } else {
            p.trim_end_matches('/').to_owned()
        }
    };
    cmd.windows(2).any(|args| {
        args[0] == "-jar" && args[1].rsplit(['/', '\\']).next() == Some("Suwayomi-Server.jar")
    }) && cmd.iter().any(|a| {
        a.strip_prefix(ROOT_DIR_ARG)
            .is_some_and(|dir| norm(dir) == norm(data_dir))
    })
}

/// A catalog server left over from an earlier run (a crash, or Ctrl+C in the
/// terminal) keeps the database locked, so a new one cannot start. Stop any
/// such server and wait until it has really exited.
pub async fn stop_leftover_servers(data_dir: &Path) {
    let data_dir = data_dir.display().to_string();
    let find = || {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        let leftovers: Vec<Pid> = sys
            .processes()
            .iter()
            .filter(|(_, p)| {
                let cmd: Vec<String> = p
                    .cmd()
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                if !is_our_server(&cmd, &data_dir) {
                    return false;
                }
                let parent = p
                    .parent()
                    .and_then(|pp| sys.process(pp).map(|proc| (pp.as_u32(), proc_stem(proc))));
                if belongs_to_other_live_app(parent.as_ref().map(|(i, n)| (*i, n.as_str()))) {
                    warn!("A catalog server belongs to another MangaPoint that is still open; leaving it alone");
                    return false;
                }
                true
            })
            .map(|(pid, p)| {
                p.kill();
                *pid
            })
            .collect();
        leftovers
    };

    let killed = find();
    if killed.is_empty() {
        return;
    }
    warn!(
        "A catalog server from an earlier run was still running (process {}); stopping it",
        killed
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    // Wait for it to let go of the database before starting a new one.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&killed),
            true,
            ProcessRefreshKind::nothing(),
        );
        if killed.iter().all(|pid| sys.process(*pid).is_none()) {
            info!("The earlier server has stopped");
            return;
        }
        if Instant::now() > deadline {
            warn!("The earlier server is slow to stop; continuing anyway");
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn proc_stem(p: &sysinfo::Process) -> String {
    let name = p.name().to_string_lossy().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

fn our_exe_stem() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.file_stem()?.to_string_lossy().to_lowercase())
}

// Both renderers open the same catalog database and use the same profile.
fn is_desktop_process(name: &str, ours: &str) -> bool {
    name == ours || matches!(name, "mangapoint" | "mangapoint-gpui")
}

/// Is the server's parent another running copy of this app (not this one)?
/// Such a server is in use and must not be stopped.
fn belongs_to_other_live_app(parent: Option<(u32, &str)>) -> bool {
    let (Some((pid, name)), Some(ours)) = (parent, our_exe_stem()) else {
        return false;
    };
    pid != std::process::id() && is_desktop_process(name, &ours)
}

// ---- One copy of the app per data folder -------------------------------------

/// Held while this copy of the app runs; releasing it lets another start.
pub struct InstanceLock {
    path: PathBuf,
    pid: u32,
}

#[derive(Debug)]
pub enum LockError {
    /// Another copy of the app, with this process id, is using the data folder.
    Held(u32),
    Io(std::io::Error),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::Held(pid) => write!(
                f,
                "MangaPoint is already open (process {pid}) and using this data folder"
            ),
            LockError::Io(e) => write!(f, "could not create the lock file: {e}"),
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Only remove a file that is still ours.
        let mine = std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| t.trim().parse::<u32>().ok())
            == Some(self.pid);
        if mine {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Take the lock for the data folder `root`, or say who has it.
pub fn acquire_instance_lock(root: &Path) -> Result<InstanceLock, LockError> {
    acquire_lock_with(root, std::process::id(), &|pid| {
        pid != std::process::id() && is_app_process(pid)
    })
}

/// Is `pid` a running copy of this app? (A recycled process id belonging to
/// some other program does not count.)
fn is_app_process(pid: u32) -> bool {
    let pid = Pid::from_u32(pid);
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    match (sys.process(pid), our_exe_stem()) {
        (Some(p), Some(ours)) => is_desktop_process(&proc_stem(p), &ours),
        (Some(_), None) => true,
        (None, _) => false,
    }
}

/// The lock is a file `mangapoint.lock` holding the owner's process id. A
/// file whose owner is not running (a crash, a power cut) is stale and is
/// taken over.
fn acquire_lock_with(
    root: &Path,
    my_pid: u32,
    owner_running: &dyn Fn(u32) -> bool,
) -> Result<InstanceLock, LockError> {
    use std::io::Write;
    std::fs::create_dir_all(root).map_err(LockError::Io)?;
    let path = root.join("mangapoint.lock");
    let mut empty_reads = 0;
    for _ in 0..6 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(my_pid.to_string().as_bytes())
                    .map_err(LockError::Io)?;
                return Ok(InstanceLock { path, pid: my_pid });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let owner = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|t| t.trim().parse::<u32>().ok());
                match owner {
                    Some(pid) if owner_running(pid) => return Err(LockError::Held(pid)),
                    None if empty_reads == 0 => {
                        // The other copy may be between creating and filling the file.
                        empty_reads += 1;
                        std::thread::sleep(Duration::from_millis(150));
                        continue;
                    }
                    _ => {}
                }
                let _ = std::fs::remove_file(&path);
            }
            Err(e) => return Err(LockError::Io(e)),
        }
    }
    Err(LockError::Io(std::io::Error::other(
        "the lock file keeps changing",
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    const DATA: &str = r"C:\Users\me\AppData\Roaming\MangaPoint\server-data";

    #[test]
    fn protect_both_desktop_apps_and_only_match_the_exact_jar() {
        assert!(is_desktop_process("mangapoint-gpui", "mangapoint"));
        assert!(is_desktop_process("mangapoint", "mangapoint-gpui"));
        assert!(!is_desktop_process("other", "mangapoint-gpui"));
        for jar in ["Other-Suwayomi-Server.jar", "Suwayomi-Server.jar.backup"] {
            let args = cmd(&["java", &format!("{ROOT_DIR_ARG}{DATA}"), "-jar", jar]);
            assert!(!is_our_server(&args, DATA));
        }
    }

    #[cfg(unix)]
    #[test]
    fn case_sensitive_profiles_are_distinct() {
        let args = cmd(&[
            "java",
            &format!("{ROOT_DIR_ARG}/home/user/Profile"),
            "-jar",
            "Suwayomi-Server.jar",
        ]);
        assert!(!is_our_server(&args, "/home/user/profile"));
    }

    #[test]
    fn recognises_our_server_by_jar_and_data_folder() {
        let ours = cmd(&[
            r"C:\x\jre\bin\java.exe",
            "--enable-native-access=ALL-UNNAMED",
            &format!("{ROOT_DIR_ARG}{DATA}"),
            "-Dsuwayomi.tachidesk.config.server.port=4567",
            "-jar",
            r"C:\x\bin\Suwayomi-Server.jar",
        ]);
        assert!(is_our_server(&ours, DATA));
    }

    #[test]
    fn ignores_servers_for_other_folders_and_unrelated_programs() {
        let other_folder = cmd(&[
            "java.exe",
            &format!(r"{ROOT_DIR_ARG}C:\other\data"),
            "-jar",
            "Suwayomi-Server.jar",
        ]);
        assert!(
            !is_our_server(&other_folder, DATA),
            "another data folder is not ours"
        );

        let not_suwayomi = cmd(&[
            "java.exe",
            &format!("{ROOT_DIR_ARG}{DATA}"),
            "-jar",
            "other.jar",
        ]);
        assert!(!is_our_server(&not_suwayomi, DATA));

        let no_root = cmd(&["java.exe", "-jar", "Suwayomi-Server.jar"]);
        assert!(!is_our_server(&no_root, DATA));
        assert!(!is_our_server(&[], DATA));
    }

    #[test]
    fn path_spelling_differences_still_match() {
        let c = cmd(&[
            "java.exe",
            &format!("{ROOT_DIR_ARG}c:/users/me/appdata/roaming/mangapoint/server-data/"),
            "-jar",
            "Suwayomi-Server.jar",
        ]);
        assert!(
            is_our_server(&c, DATA),
            "case, slashes and a trailing slash do not matter"
        );
    }

    fn lock_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mangapoint-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn restarts_are_limited_to_three_in_ten_minutes() {
        let mut b = RestartBudget::new();
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        assert!(b.allow(s(0), 3, RESTART_WINDOW));
        assert!(b.allow(s(60), 3, RESTART_WINDOW));
        assert!(b.allow(s(120), 3, RESTART_WINDOW));
        assert!(
            !b.allow(s(180), 3, RESTART_WINDOW),
            "a fourth within the window is refused"
        );
        // The first one has aged out of the window.
        assert!(b.allow(s(601), 3, RESTART_WINDOW));
        assert!(!b.allow(s(602), 3, RESTART_WINDOW));
        b.clear();
        assert!(b.allow(s(603), 3, RESTART_WINDOW));
    }

    #[test]
    fn a_second_copy_cannot_take_the_data_folder_until_the_first_lets_go() {
        let dir = lock_dir("second");
        let alive = |_: u32| true;
        let first = acquire_lock_with(&dir, 100, &alive).unwrap();
        match acquire_lock_with(&dir, 200, &alive) {
            Err(LockError::Held(100)) => {}
            other => panic!("expected Held(100), got {:?}", other.map(|_| ())),
        }
        drop(first);
        let second = acquire_lock_with(&dir, 200, &alive).unwrap();
        drop(second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_left_by_a_dead_copy_is_taken_over() {
        let dir = lock_dir("stale");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mangapoint.lock"), "4242").unwrap();
        let lock = acquire_lock_with(&dir, 100, &|_| false).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("mangapoint.lock")).unwrap(),
            "100"
        );
        drop(lock);
        assert!(!dir.join("mangapoint.lock").exists());
        // A garbled file counts as stale too.
        std::fs::write(dir.join("mangapoint.lock"), "").unwrap();
        assert!(acquire_lock_with(&dir, 100, &|_| true).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_real_process_check_sees_this_process_but_not_a_missing_one() {
        // Test binaries are not named like the app, so only check absence here.
        assert!(!is_app_process(u32::MAX - 1));
        let dir = lock_dir("real");
        let first = acquire_instance_lock(&dir).unwrap();
        // The recorded owner is this very process, which is never "another copy".
        assert!(acquire_instance_lock(&dir).is_ok());
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_whose_app_is_gone_is_not_protected() {
        assert!(!belongs_to_other_live_app(None));
        assert!(!belongs_to_other_live_app(Some((
            std::process::id(),
            "anything"
        ))));
        assert!(!belongs_to_other_live_app(Some((1, "explorer"))));
        let ours = our_exe_stem().unwrap();
        assert!(belongs_to_other_live_app(Some((
            std::process::id() + 1,
            &ours
        ))));
    }
}
