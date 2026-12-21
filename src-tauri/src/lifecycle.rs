//! Open/close/remember the current project, and the project path from argv.

use crate::project::{self, Project};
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

#[tauri::command]
pub fn open_project(app: AppHandle, path: String) -> Result<Project, String> {
    // Absolute, so the next launch (another cwd) still finds it.
    let path = std::path::absolute(&path).map_err(|e| format!("{path}: {e}"))?;
    let project = project::load(&path)?;
    remember(&config_dir(&app)?, &project.file)?;
    Ok(project)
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
}
