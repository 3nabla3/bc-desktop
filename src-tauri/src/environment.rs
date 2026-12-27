//! Environment for the programs this app starts.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

/// Variables to change; `None` means remove the variable.
pub type EnvironmentChanges = Vec<(OsString, Option<OsString>)>;

/// Undoes what an AppImage sets for itself, so programs don't load its bundled libraries.
/// Changes nothing outside an AppImage.
pub fn appimage_cleanup() -> EnvironmentChanges {
    std::env::var_os("APPDIR")
        .filter(|directory| !directory.is_empty())
        .map(|directory| cleanup(&std::env::vars_os().collect::<Vec<_>>(), &directory))
        .unwrap_or_default()
}

pub fn apply<'command>(
    command: &'command mut Command,
    changes: &[(OsString, Option<OsString>)],
) -> &'command mut Command {
    changes
        .iter()
        .fold(command, |command, (name, value)| match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        })
}

fn cleanup(variables: &[(OsString, OsString)], appimage_directory: &OsStr) -> EnvironmentChanges {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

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
            cleanup(&variables, OsStr::new("/tmp/.mount_bc")),
            vec![
                ("APPDIR".into(), None),
                ("LD_LIBRARY_PATH".into(), None),
                ("PATH".into(), Some("/usr/bin:/bin".into())),
                ("GDK_BACKEND".into(), None),
            ]
        );
    }
}
