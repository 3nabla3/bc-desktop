//! Fava, the web interface for beancount: installed with the bundled uv, run as a local
//! server, and shown in its own window.

use crate::{environment, project};
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::webview::{DownloadEvent, NewWindowResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, Url, WebviewUrl, Window, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::AppHandleExt;

const FAVA_VERSION: &str = "1.31";
const PYTHON_VERSION: &str = "3.13";
/// Ignores packages published later, which also fixes the versions of Fava's dependencies.
const EXCLUDE_NEWER_DATE: &str = "2026-12-20";

const WINDOW_LABEL: &str = "fava";
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// A running program, if any.
type Slot = Mutex<Option<Child>>;

#[derive(Default)]
pub struct Processes {
    server: Slot,
    installer: Slot,
}

fn lock(slot: &Slot) -> MutexGuard<'_, Option<Child>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

// Installing

/// Where one pinned version of Fava is installed.
struct Installation {
    directory: PathBuf,
}

impl Installation {
    fn new(data_directory: &Path) -> Self {
        Self {
            directory: data_directory
                .join("fava")
                .join(format!("{FAVA_VERSION}-{EXCLUDE_NEWER_DATE}")),
        }
    }

    fn marker(&self) -> PathBuf {
        self.directory.join("installed")
    }

    fn is_installed(&self) -> bool {
        self.marker().is_file()
    }

    fn program(&self) -> PathBuf {
        self.directory.join("bin").join(executable("fava"))
    }

    /// Runs `installer`, replacing what a failed install left behind. The marker is written
    /// last, and only then are other versions deleted.
    fn install(&self, slot: &Slot, installer: &mut Command) -> Result<(), String> {
        if self.directory.exists() {
            std::fs::remove_dir_all(&self.directory)
                .map_err(|e| format!("{}: {e}", self.directory.display()))?;
        }
        std::fs::create_dir_all(&self.directory)
            .map_err(|e| format!("{}: {e}", self.directory.display()))?;
        let mut child = installer
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", installer.get_program().display()))?;
        let errors = child.stderr.take();
        *lock(slot) = Some(child);
        let mut output = Vec::new();
        if let Some(mut errors) = errors {
            errors.read_to_end(&mut output).map_err(|e| e.to_string())?;
        }
        let finished = lock(slot).take();
        let succeeded = finished
            .and_then(|mut child| child.wait().ok())
            .is_some_and(|status| status.success());
        if !succeeded {
            return Err(format!(
                "Fava could not be installed.\n{}",
                last_lines(&output)
            ));
        }
        std::fs::write(self.marker(), "")
            .map_err(|e| format!("{}: {e}", self.marker().display()))?;
        self.remove_other_versions();
        Ok(())
    }

    /// Leftovers only waste disk space, so failing to delete them is not an error.
    fn remove_other_versions(&self) {
        self.directory
            .parent()
            .and_then(|versions| std::fs::read_dir(versions).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| *path != self.directory)
            .for_each(|path| {
                let _ = std::fs::remove_dir_all(path);
            });
    }
}

fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// A command without a console window, with the app's environment minus what could change
/// which programs, packages or ledgers are loaded.
fn background_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    environment::apply(&mut command, &environment::appimage_cleanup());
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| is_interfering(name))
        .for_each(|name| {
            command.env_remove(name);
        });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Whether a variable is one of the user's own settings for uv, Fava or Python.
fn is_interfering(name: &OsStr) -> bool {
    // Windows ignores the case of variable names.
    let name = name.to_string_lossy().to_uppercase();
    name.starts_with("UV_")
        || name.starts_with("FAVA_")
        || ["BEANCOUNT_FILE", "PYTHONPATH", "PYTHONHOME"].contains(&name.as_str())
}

fn uv_install_command(uv: &Path, installation: &Installation) -> Command {
    let mut command = background_command(uv);
    command
        .args(["tool", "install", "--no-config", "--no-cache"])
        .args(["--managed-python", "--python", PYTHON_VERSION])
        .arg("--exclude-newer")
        .arg(format!("{EXCLUDE_NEWER_DATE}T00:00:00Z"))
        .arg(format!("fava=={FAVA_VERSION}"))
        .env("UV_TOOL_DIR", installation.directory.join("tools"))
        .env("UV_TOOL_BIN_DIR", installation.directory.join("bin"))
        .env(
            "UV_PYTHON_INSTALL_DIR",
            installation.directory.join("python"),
        );
    command
}

/// A resource rather than a Tauri sidecar, which Linux packages would install as `/usr/bin/uv`.
fn bundled_uv(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .resource_dir()
        .map(|directory| directory.join("binaries").join(executable("uv")))
        .map_err(|e| e.to_string())
}

// Running the server

fn server_command(program: &Path, port: u16, ledger: &Path, directory: &Path) -> Command {
    let mut command = background_command(program);
    command
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .arg(ledger)
        .current_dir(directory);
    command
}

/// Fava can't report a port it picks itself, so one is picked for it.
fn free_port() -> Result<u16, String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|e| e.to_string())
}

/// Starts `command` as the one server and waits until `port` accepts connections. If that
/// fails, the server is stopped and the error has the end of its output.
fn start_server(
    server: &Slot,
    mut command: Command,
    port: u16,
    log: &Path,
    timeout: Duration,
) -> Result<(), String> {
    // A file, because a pipe that nobody reads would block the server once full.
    let output = File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let errors = output.try_clone().map_err(|e| e.to_string())?;
    // Locked until stored, so there is no moment when a stop would miss the new process.
    let process = {
        let mut slot = lock(server);
        kill(slot.take());
        let child = command
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors)
            .spawn()
            .map_err(|e| format!("{}: {e}", command.get_program().display()))?;
        slot.insert(child).id()
    };

    let failure = |reason: &str| {
        let output = std::fs::read(log).unwrap_or_default();
        format!("{reason}\n{}", last_lines(&output))
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let attempts = timeout.as_millis() / POLL_INTERVAL.as_millis();
    let outcome = (0..attempts)
        .find_map(|_| {
            // Unlocked between polls, so the server can be stopped while it starts.
            match lock(server).as_mut().filter(|child| child.id() == process) {
                None => return Some(Err("Fava was closed while starting.".into())),
                Some(child) => {
                    if !matches!(child.try_wait(), Ok(None)) {
                        return Some(Err(failure("Fava stopped while starting.")));
                    }
                }
            }
            if TcpStream::connect_timeout(&address, POLL_INTERVAL).is_ok() {
                return Some(Ok(()));
            }
            std::thread::sleep(POLL_INTERVAL);
            None
        })
        .unwrap_or_else(|| Err(failure("Fava took too long to start.")));
    if outcome.is_err() {
        kill(lock(server).take_if(|child| child.id() == process));
    }
    outcome
}

fn kill(child: Option<Child>) {
    if let Some(mut child) = child {
        // Fails only if it already exited.
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// The end of a program's output, where the reason for a failure is.
fn last_lines(output: &[u8]) -> String {
    const LINE_COUNT: usize = 15;
    let text = String::from_utf8_lossy(output);
    let lines: Vec<_> = text.trim().lines().collect();
    lines[lines.len().saturating_sub(LINE_COUNT)..].join("\n")
}

// The window

fn is_fava_page(url: &Url, fava: &Url) -> bool {
    url.origin() == fava.origin()
}

/// Opens a link from Fava's pages in the default browser. Other schemes, such as `file`,
/// could start programs.
fn open_in_browser(app: &AppHandle, url: &Url) {
    if !["http", "https", "mailto"].contains(&url.scheme()) {
        return;
    }
    // The opener plugin would pass the AppImage's own libraries on to the browser.
    if cfg!(target_os = "linux") {
        let mut command = Command::new("xdg-open");
        environment::apply(&mut command, &environment::appimage_cleanup()).arg(url.as_str());
        if let Ok(mut child) = command.spawn() {
            std::thread::spawn(move || child.wait());
        }
    } else {
        let _ = app.opener().open_url(url.as_str(), None::<&str>);
    }
}

/// `path`, or the first of `name (1).csv`, `name (2).csv`, … that doesn't exist.
fn free_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    std::iter::once(path.to_path_buf())
        .chain(
            (1..).map(|number: u32| path.with_file_name(format!("{stem} ({number}){extension}"))),
        )
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

fn open_window(app: &AppHandle, port: u16, title: &str) -> Result<(), String> {
    let fava: Url = format!("http://127.0.0.1:{port}/")
        .parse()
        .map_err(|e| format!("{e}"))?;
    let navigation_app = app.clone();
    let new_window_app = app.clone();
    let origin = fava.clone();
    let window = WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::External(fava))
        .title(format!("{title} - Fava"))
        .inner_size(1200.0, 800.0)
        // Shown below, so that it doesn't jump to its remembered place.
        .visible(false)
        // Tauri's handler would keep dropped documents from reaching Fava's pages.
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            let allowed = is_fava_page(url, &origin);
            if !allowed {
                open_in_browser(&navigation_app, url);
            }
            allowed
        })
        .on_new_window(move |url, _| {
            open_in_browser(&new_window_app, &url);
            NewWindowResponse::Deny
        })
        .on_download(|webview, event| {
            if let DownloadEvent::Requested { destination, .. } = event
                && let Ok(downloads) = webview.path().download_dir()
                && let Some(name) = destination.file_name()
            {
                *destination = free_path(&downloads.join(name));
            }
            true
        })
        .build()
        .map_err(|e| e.to_string())?;
    window
        .show()
        .and_then(|()| window.set_focus())
        .map_err(|e| {
            let _ = window.destroy();
            e.to_string()
        })
}

/// Kills the server, if there is one.
fn stop(app: &AppHandle) {
    kill(lock(&app.state::<Processes>().server).take());
}

/// Also stops a download, which would otherwise go on and disturb the next one.
pub fn stop_all(app: &AppHandle) {
    stop(app);
    kill(lock(&app.state::<Processes>().installer).take());
}

fn close(app: &AppHandle) {
    stop(app);
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        // Not `destroy`, which would skip remembering whether the window is maximized.
        let _ = window.close();
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if let WindowEvent::Destroyed = event {
        match window.label() {
            WINDOW_LABEL => stop(window.app_handle()),
            // An open Fava window would keep the app running.
            "main" => close(window.app_handle()),
            _ => {}
        }
    }
}

// Commands

fn data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map_err(|e| e.to_string())
}

/// Runs `work` where it may block. Async commands need this, and creating a window from a
/// sync command can deadlock on Windows.
async fn off_main_thread(
    work: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn fava_installed(app: AppHandle) -> Result<bool, String> {
    Ok(Installation::new(&data_directory(&app)?).is_installed())
}

#[tauri::command]
pub async fn install_fava(app: AppHandle) -> Result<(), String> {
    off_main_thread(move || {
        let installation = Installation::new(&data_directory(&app)?);
        installation.install(
            &app.state::<Processes>().installer,
            &mut uv_install_command(&bundled_uv(&app)?, &installation),
        )
    })
    .await
}

#[tauri::command]
pub async fn open_fava(app: AppHandle, project: String, title: String) -> Result<(), String> {
    off_main_thread(move || {
        if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
            let _ = window.unminimize();
            return window.set_focus().map_err(|e| e.to_string());
        }
        // Absolute, because the project path from the command line can be relative.
        let file = std::path::absolute(&project).map_err(|e| format!("{project}: {e}"))?;
        let project = project::load(&file)?;
        let data_directory = data_directory(&app)?;
        let port = free_port()?;
        start_server(
            &app.state::<Processes>().server,
            server_command(
                &Installation::new(&data_directory).program(),
                port,
                &project.ledger_path(),
                project.root(),
            ),
            port,
            &data_directory.join("fava.log"),
            START_TIMEOUT,
        )?;
        open_window(&app, port, &title).inspect_err(|_| stop(&app))
    })
    .await
}

/// Sync, so that it runs on the main thread: saving from another one can deadlock with a move or
/// resize (tauri-apps/plugins-workspace#3594).
#[tauri::command]
pub fn close_fava(app: AppHandle) {
    // On Windows, installing an update ends the app without the save on exit. A failed save
    // must not block the update.
    let _ = app.save_window_state(crate::WINDOW_STATE);
    close(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_favas_own_origin_is_a_fava_page() {
        let fava = Url::parse("http://127.0.0.1:5000/").unwrap();
        let allowed = |url: &str| is_fava_page(&Url::parse(url).unwrap(), &fava);
        assert!(allowed(
            "http://127.0.0.1:5000/ledger/income_statement/?a=b"
        ));
        assert!(!allowed("http://127.0.0.1:5001/"));
        assert!(!allowed("http://localhost:5000/"));
        assert!(!allowed("https://127.0.0.1:5000/"));
        assert!(!allowed("http://127.0.0.1:5000@example.com/"));
        assert!(!allowed("file:///etc/passwd"));
    }

    #[test]
    fn a_download_never_replaces_a_file() {
        let directory = tempfile::tempdir().unwrap();
        let wanted = directory.path().join("query.result.csv");
        assert_eq!(free_path(&wanted), wanted);
        std::fs::write(&wanted, "").unwrap();
        let second = directory.path().join("query.result (1).csv");
        assert_eq!(free_path(&wanted), second);
        std::fs::write(&second, "").unwrap();
        assert_eq!(
            free_path(&wanted),
            directory.path().join("query.result (2).csv")
        );
    }

    #[test]
    fn interfering_variables_are_removed() {
        assert!(
            [
                "UV_INDEX_URL",
                "FAVA_HOST",
                "BEANCOUNT_FILE",
                "PYTHONPATH",
                "PYTHONHOME",
            ]
            .iter()
            .all(|name| is_interfering(OsStr::new(name)))
        );
        assert!(
            !["PATH", "HOME"]
                .iter()
                .any(|name| is_interfering(OsStr::new(name)))
        );
    }

    #[test]
    fn only_the_end_of_the_output_is_kept() {
        let output = (1..=40).map(|n| format!("{n}\n")).collect::<String>();
        let kept = last_lines(output.as_bytes());
        assert!(kept.starts_with("26\n") && kept.ends_with("\n40"));
        assert_eq!(last_lines(b"one\n"), "one");
    }
}

/// Tests with shell scripts standing in for uv and Fava.
#[cfg(all(test, unix))]
mod process_tests {
    use super::*;
    use std::time::Instant;

    /// A free port that refuses connections. A process started by another test can inherit
    /// `free_port`'s listener, which keeps accepting until that process has launched.
    fn closed_port() -> u16 {
        let port = free_port().unwrap();
        std::iter::repeat_with(|| {
            std::thread::sleep(Duration::from_millis(1));
            TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        })
        .find(Result::is_err);
        port
    }

    fn script(text: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", text]);
        command
    }

    fn start(server: &Slot, command: Command, port: u16, timeout: Duration) -> Result<(), String> {
        let directory = tempfile::tempdir().unwrap();
        start_server(
            server,
            command,
            port,
            &directory.path().join("fava.log"),
            timeout,
        )
    }

    fn kill_once_started(slot: &Slot) {
        let child = std::iter::repeat_with(|| {
            std::thread::sleep(Duration::from_millis(10));
            lock(slot).take()
        })
        .find(Option::is_some)
        .flatten();
        kill(child);
    }

    #[test]
    fn a_stopped_download_is_not_installed() {
        let data_directory = tempfile::tempdir().unwrap();
        let installation = Installation::new(data_directory.path());
        let slot = Slot::default();
        std::thread::scope(|scope| {
            let installing =
                scope.spawn(|| installation.install(&slot, &mut script("exec sleep 60")));
            kill_once_started(&slot);
            assert!(installing.join().unwrap().is_err());
        });
        assert!(!installation.is_installed());
    }

    #[test]
    fn ready_once_the_port_accepts() {
        let port = closed_port();
        let listener = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                .unwrap()
                .accept()
                .unwrap();
        });
        let server = Mutex::new(None);
        let started = Instant::now();
        start(&server, script("exec sleep 60"), port, START_TIMEOUT).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(300));
        listener.join().unwrap();
        assert!(lock(&server).is_some());
        kill(lock(&server).take());
    }

    #[test]
    fn an_early_exit_returns_the_output() {
        let server = Mutex::new(None);
        let error = start(
            &server,
            script("echo printed; echo broken >&2; exit 1"),
            closed_port(),
            START_TIMEOUT,
        )
        .unwrap_err();
        assert_eq!(error, "Fava stopped while starting.\nprinted\nbroken");
        assert!(lock(&server).is_none());
    }

    #[test]
    fn a_timeout_kills_the_server() {
        let directory = tempfile::tempdir().unwrap();
        let process_file = directory.path().join("process");
        let server = Mutex::new(None);
        let mut command = script(r#"echo $$ > "$0"; echo waiting; exec sleep 60"#);
        command.arg(&process_file);
        let error = start(&server, command, closed_port(), Duration::from_millis(500)).unwrap_err();
        assert_eq!(error, "Fava took too long to start.\nwaiting");
        assert!(lock(&server).is_none());
        let process = std::fs::read_to_string(process_file).unwrap();
        let alive = script(&format!("kill -0 {process}"))
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!alive.success());
    }

    #[test]
    fn can_be_stopped_while_starting() {
        let server = Mutex::new(None);
        std::thread::scope(|scope| {
            let starting = scope.spawn(|| {
                start(
                    &server,
                    script("exec sleep 60"),
                    closed_port(),
                    START_TIMEOUT,
                )
            });
            kill_once_started(&server);
            assert_eq!(
                starting.join().unwrap(),
                Err("Fava was closed while starting.".into())
            );
        });
    }

    #[test]
    fn installed_only_after_a_success() {
        let data_directory = tempfile::tempdir().unwrap();
        let installation = Installation::new(data_directory.path());
        let old_version = data_directory.path().join("fava").join("1.0-2020-01-01");
        std::fs::create_dir_all(&old_version).unwrap();
        let leftover = installation.directory.join("leftover");
        assert!(!installation.is_installed());

        let mut failing = script(r#"touch "$0"; echo offline >&2; exit 1"#);
        assert_eq!(
            installation.install(&Slot::default(), failing.arg(&leftover)),
            Err("Fava could not be installed.\noffline".into())
        );
        assert!(!installation.is_installed());
        assert!(leftover.exists() && old_version.exists());

        installation
            .install(&Slot::default(), &mut script("exit 0"))
            .unwrap();
        assert!(installation.is_installed());
        assert!(!leftover.exists() && !old_version.exists());
    }
}
