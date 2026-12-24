//! Open the user's terminal in the project folder.

use crate::project;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

/// Terminal launchers to try, in order: the user's own default first.
#[cfg(windows)]
fn launchers() -> Vec<Command> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

    // Without `-d .`, Windows Terminal starts in its profile's folder, not in ours.
    let mut windows_terminal = Command::new("wt.exe");
    windows_terminal.args(["-d", "."]);
    // This app has no console for PowerShell to use, so it needs its own.
    let mut powershell = Command::new("powershell.exe");
    powershell.creation_flags(CREATE_NEW_CONSOLE);
    vec![windows_terminal, powershell]
}

/// Terminal launchers to try, in order: the user's own default first.
#[cfg(not(windows))]
fn launchers() -> Vec<Command> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    [
        Some("xdg-terminal-exec".into()),
        std::env::var_os("TERMINAL").filter(|terminal| !terminal.is_empty()),
        Some("x-terminal-emulator".into()),
    ]
    .into_iter()
    .flatten()
    .map(|program: OsString| {
        let mut command = Command::new(program);
        // Its own process group, so it outlives this app.
        command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    })
    .collect()
}

/// Environment changes that undo what an AppImage sets for itself, so programs run in the
/// terminal don't load its bundled libraries. `None` means remove the variable.
fn appimage_cleanup(
    variables: &[(OsString, OsString)],
    appimage_directory: &OsStr,
) -> Vec<(OsString, Option<OsString>)> {
    // Set by the AppImage launcher, but without a path that gives them away.
    const LAUNCHER_VARIABLES: [&str; 6] = [
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "GDK_BACKEND",
        "GTK_THEME",
    ];
    let is_bundled = |path: &Path| path.starts_with(appimage_directory);

    variables
        .iter()
        .filter_map(|(name, value)| {
            if LAUNCHER_VARIABLES.iter().any(|variable| name == variable) {
                return Some((name.clone(), None));
            }
            let paths: Vec<_> = std::env::split_paths(value).collect();
            if !paths.iter().any(|path| is_bundled(path)) {
                return None;
            }
            let kept: Vec<_> = paths
                .into_iter()
                .filter(|path| !path.as_os_str().is_empty() && !is_bundled(path))
                .collect();
            let cleaned = std::env::join_paths(kept)
                .ok()
                .filter(|joined| !joined.is_empty());
            Some((name.clone(), cleaned))
        })
        .collect()
}

/// Starts the first launcher that works, in `directory`.
fn launch_first(
    launchers: Vec<Command>,
    directory: &Path,
    environment_changes: &[(OsString, Option<OsString>)],
) -> Result<(), String> {
    // Otherwise a missing folder would look like a missing terminal.
    if !directory.is_dir() {
        return Err(format!("{} was not found.", directory.display()));
    }
    let mut child = launchers
        .into_iter()
        .find_map(|mut launcher| {
            environment_changes
                .iter()
                .for_each(|(name, value)| match value {
                    Some(value) => {
                        launcher.env(name, value);
                    }
                    None => {
                        launcher.env_remove(name);
                    }
                });
            launcher.current_dir(directory).spawn().ok()
        })
        .ok_or("No terminal found.")?;
    // Reaps the process when the terminal closes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[tauri::command]
pub fn open_terminal(project: String) -> Result<(), String> {
    // Absolute, because the project path from the command line can be relative.
    let file = std::path::absolute(&project).map_err(|e| format!("{project}: {e}"))?;
    let project = project::load(&file)?;
    let environment_changes = std::env::var_os("APPDIR")
        .filter(|directory| !directory.is_empty())
        .map(|directory| appimage_cleanup(&std::env::vars_os().collect::<Vec<_>>(), &directory))
        .unwrap_or_default();
    launch_first(launchers(), project.root(), &environment_changes)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A stand-in terminal that writes its folder and `$MARKER` to `output`.
    fn fake_terminal(output: &Path) -> Command {
        let mut command = Command::new("sh");
        command
            .args([
                "-c",
                r#"echo "$PWD $MARKER" > "$0.partial"; mv "$0.partial" "$0""#,
            ])
            .arg(output);
        command
    }

    fn wait_for(output: &Path) -> String {
        (0..100)
            .find_map(|_| {
                std::fs::read_to_string(output).ok().or_else(|| {
                    std::thread::sleep(Duration::from_millis(20));
                    None
                })
            })
            .expect("the terminal never started")
    }

    #[test]
    fn falls_back_to_the_first_launcher_that_starts() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let first = root.join("first");
        let second = root.join("second");
        let launchers = vec![
            Command::new("bc-desktop-no-such-terminal"),
            fake_terminal(&first),
            fake_terminal(&second),
        ];
        let changes = [("MARKER".into(), Some("cleaned".into()))];
        launch_first(launchers, &root, &changes).unwrap();
        assert_eq!(
            wait_for(&first).trim(),
            format!("{} cleaned", root.display())
        );
        assert!(!second.exists());
    }

    #[test]
    fn reports_a_missing_terminal_or_folder() {
        let directory = tempfile::tempdir().unwrap();
        let missing = || vec![Command::new("bc-desktop-no-such-terminal")];
        assert_eq!(
            launch_first(missing(), directory.path(), &[]),
            Err("No terminal found.".into())
        );
        let gone = directory.path().join("gone");
        assert_eq!(
            launch_first(missing(), &gone, &[]),
            Err(format!("{} was not found.", gone.display()))
        );
    }

    #[test]
    fn appimage_paths_are_removed() {
        let variables: Vec<(OsString, OsString)> = [
            ("APPDIR", "/tmp/.mount_bc"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_bc/usr/lib:"),
            ("PATH", "/tmp/.mount_bc/usr/bin:/usr/bin:/bin"),
            ("GDK_BACKEND", "x11"),
            ("HOME", "/home/someone"),
        ]
        .map(|(name, value)| (name.into(), value.into()))
        .into();
        assert_eq!(
            appimage_cleanup(&variables, OsStr::new("/tmp/.mount_bc")),
            vec![
                ("APPDIR".into(), None),
                ("LD_LIBRARY_PATH".into(), None),
                ("PATH".into(), Some("/usr/bin:/bin".into())),
                ("GDK_BACKEND".into(), None),
            ]
        );
    }
}
