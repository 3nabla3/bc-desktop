//! Open/close/remember the current project, and the project path from argv.

use crate::ledger;
use crate::project::{self, Project};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

fn remembered_file(dir: &Path) -> PathBuf {
    dir.join("last-project")
}

/// The `.bc-desktop` path passed on the command line (file association), if any.
pub fn project_arg(args: &[String]) -> Option<String> {
    args.iter()
        .skip(1)
        .find(|a| a.ends_with(&format!(".{}", project::EXTENSION)))
        .cloned()
}

fn remember(dir: &Path, path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(remembered_file(dir), path.to_string_lossy().as_bytes())
        .map_err(|e| e.to_string())
}

fn forget(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(remembered_file(dir)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Project to open on launch: argv first, else the remembered one.
/// Err is a message for the start screen (the remembered file is gone).
fn startup(args: &[String], dir: &Path) -> Result<Option<String>, String> {
    if let Some(p) = project_arg(args) {
        return Ok(Some(p));
    }
    let Ok(path) = std::fs::read_to_string(remembered_file(dir)) else {
        return Ok(None);
    };
    if Path::new(&path).exists() {
        return Ok(Some(path));
    }
    forget(dir)?;
    Err(format!("The last project, {path}, was not found."))
}

/// A project on the start screen's recent list.
#[derive(Debug, PartialEq, Serialize)]
pub struct RecentProject {
    /// Path of the `.bc-desktop` file.
    path: String,
    folder: String,
    title: String,
    /// Whether the file exists.
    found: bool,
}

fn recent_file(dir: &Path) -> PathBuf {
    dir.join("recent-projects.json")
}

/// Paths of the projects opened before, latest first.
fn recent_paths(dir: &Path) -> Vec<String> {
    // Missing or invalid counts as empty, so the list never stops a project from opening.
    std::fs::read_to_string(recent_file(dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_recent_paths(dir: &Path, paths: &[String]) -> Result<(), String> {
    let text = serde_json::to_string(paths).map_err(|e| e.to_string())?;
    ledger::write_atomic(&recent_file(dir), &text).map_err(|e| e.to_string())
}

fn open(dir: &Path, path: &str) -> Result<Project, String> {
    // Absolute, so the next launch (another cwd) still finds it.
    let path = std::path::absolute(path).map_err(|e| format!("{path}: {e}"))?;
    let project = project::load(&path)?;
    remember(dir, &project.file)?;
    let opened = project.file.to_string_lossy().into_owned();
    let paths: Vec<String> = std::iter::once(opened.clone())
        .chain(recent_paths(dir).into_iter().filter(|p| *p != opened))
        .collect();
    save_recent_paths(dir, &paths)?;
    Ok(project)
}

fn describe(path: String) -> RecentProject {
    let file = Path::new(&path);
    // shortcut: parses every journal just for the title, read only the title if the list gets slow.
    let title = project::load(file)
        .ok()
        .and_then(|p| ledger::load(&p.ledger_path()).title)
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| {
            file.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into()
        });
    RecentProject {
        folder: file
            .parent()
            .unwrap_or(Path::new(""))
            .to_string_lossy()
            .into(),
        title,
        found: file.exists(),
        path,
    }
}

fn remove_recent(dir: &Path, path: &str) -> Result<(), String> {
    let paths: Vec<String> = recent_paths(dir)
        .into_iter()
        .filter(|p| p != path)
        .collect();
    save_recent_paths(dir, &paths)?;
    // Otherwise the next launch would reopen it and list it again.
    if std::fs::read_to_string(remembered_file(dir)).is_ok_and(|last| last == path) {
        forget(dir)?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_project(app: AppHandle, path: String) -> Result<Project, String> {
    open(&config_dir(&app)?, &path)
}

#[tauri::command]
pub async fn recent_projects(app: AppHandle) -> Result<Vec<RecentProject>, String> {
    let dir = config_dir(&app)?;
    // Off the main thread, so a slow drive doesn't freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        recent_paths(&dir).into_iter().map(describe).collect()
    })
    .await
    .map_err(|e| e.to_string())
}

// Sync, like open_project: both run on the main thread, so their writes can't overlap.
#[tauri::command]
pub fn remove_recent_project(app: AppHandle, path: String) -> Result<(), String> {
    remove_recent(&config_dir(&app)?, &path)
}

#[tauri::command]
pub fn startup_project(app: AppHandle) -> Result<Option<String>, String> {
    startup(&std::env::args().collect::<Vec<_>>(), &config_dir(&app)?)
}

#[tauri::command]
pub fn close_project(app: AppHandle) -> Result<(), String> {
    forget(&config_dir(&app)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_order_and_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config");
        let none: Vec<String> = vec!["bc-desktop".into()];
        assert_eq!(startup(&none, &cfg), Ok(None));

        let file = dir.path().join("a.bc-desktop");
        std::fs::write(&file, "{}").unwrap();
        remember(&cfg, &file).unwrap();
        assert_eq!(
            startup(&none, &cfg),
            Ok(Some(file.to_string_lossy().into()))
        );

        let argv = vec![
            "bc-desktop".into(),
            "--flag".into(),
            "/x/b.bc-desktop".into(),
        ];
        assert_eq!(startup(&argv, &cfg), Ok(Some("/x/b.bc-desktop".into())));

        std::fs::remove_file(&file).unwrap();
        assert!(startup(&none, &cfg).is_err());
        // The missing project is forgotten, so the message shows only once.
        assert_eq!(startup(&none, &cfg), Ok(None));

        remember(&cfg, &file).unwrap();
        forget(&cfg).unwrap();
        forget(&cfg).unwrap();
        assert_eq!(startup(&none, &cfg), Ok(None));
    }

    fn new_project(dir: &Path, name: &str) -> String {
        let file = dir.join(format!("{name}.bc-desktop"));
        std::fs::write(
            &file,
            format!(r#"{{"format":1,"ledger":"{name}.beancount"}}"#),
        )
        .unwrap();
        file.to_string_lossy().into()
    }

    #[test]
    fn opening_puts_the_project_first() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config");
        let (a, b) = (new_project(dir.path(), "a"), new_project(dir.path(), "b"));
        assert!(recent_paths(&cfg).is_empty());
        for path in [&a, &b, &a] {
            open(&cfg, path).unwrap();
        }
        assert_eq!(recent_paths(&cfg), [a.clone(), b.clone()]);

        // A project that fails to open is neither added nor moved.
        std::fs::remove_file(&b).unwrap();
        assert!(open(&cfg, &b).is_err());
        assert_eq!(recent_paths(&cfg), [a.clone(), b.clone()]);

        forget(&cfg).unwrap();
        assert_eq!(recent_paths(&cfg), [a, b]);
    }

    #[test]
    fn invalid_recent_list_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let a = new_project(dir.path(), "a");
        std::fs::write(recent_file(dir.path()), "not json").unwrap();
        assert!(recent_paths(dir.path()).is_empty());
        open(dir.path(), &a).unwrap();
        assert_eq!(recent_paths(dir.path()), [a]);
    }

    #[test]
    fn removes_only_that_project() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config");
        let (a, b) = (new_project(dir.path(), "a"), new_project(dir.path(), "b"));
        open(&cfg, &a).unwrap();
        open(&cfg, &b).unwrap();
        remove_recent(&cfg, &a).unwrap();
        assert_eq!(recent_paths(&cfg), std::slice::from_ref(&b));
        assert_eq!(startup(&[], &cfg), Ok(Some(b.clone())));

        remove_recent(&cfg, &b).unwrap();
        assert!(recent_paths(&cfg).is_empty());
        assert_eq!(startup(&[], &cfg), Ok(None));
        assert!(Path::new(&a).exists() && Path::new(&b).exists());
    }

    #[test]
    fn describes_recent_projects() {
        let dir = tempfile::tempdir().unwrap();
        let a = new_project(dir.path(), "a");
        let expected = |title: &str, found| RecentProject {
            path: a.clone(),
            folder: dir.path().to_string_lossy().into(),
            title: title.into(),
            found,
        };
        // No ledger file: the file name.
        assert_eq!(describe(a.clone()), expected("a", true));
        std::fs::write(
            dir.path().join("a.beancount"),
            "option \"title\" \"Home\"\n",
        )
        .unwrap();
        assert_eq!(describe(a.clone()), expected("Home", true));
        std::fs::remove_file(&a).unwrap();
        assert_eq!(describe(a.clone()), expected("a", false));
    }
}
