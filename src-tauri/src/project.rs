//! The `<slug>.bc-desktop` project file.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FORMAT: u32 = 1;
pub const EXTENSION: &str = "bc-desktop";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub format: u32,
    /// Main ledger file, relative to the project file.
    pub ledger: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    /// Path of the `.bc-desktop` file.
    pub file: PathBuf,
    pub settings: ProjectFile,
}

impl Project {
    pub fn root(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new("."))
    }
    pub fn ledger_path(&self) -> PathBuf {
        self.root().join(&self.settings.ledger)
    }
}

pub fn load(file: &Path) -> Result<Project, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let settings: ProjectFile =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if settings.format > FORMAT {
        return Err(format!("{} needs a newer bc-desktop", file.display()));
    }
    Ok(Project {
        file: file.to_path_buf(),
        settings,
    })
}
