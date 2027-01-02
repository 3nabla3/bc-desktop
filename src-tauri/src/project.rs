//! The `<slug>.beanbook` project file.

use crate::ledger;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FORMAT: u32 = 1;
pub const EXTENSION: &str = "beanbook";

/// Files a statement row with exactly this payee and description to `account`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// Empty for a row without one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub payee: String,
    pub description: String,
    pub account: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub format: u32,
    /// Main ledger file, relative to the project file.
    pub ledger: String,
    // Older versions ignore it, so `FORMAT` didn't change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    /// Path of the `.beanbook` file.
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
        return Err(format!("{} needs a newer Beanbook", file.display()));
    }
    Ok(Project {
        file: file.to_path_buf(),
        settings,
    })
}

/// The text of a `.beanbook` file.
pub fn to_text(settings: &ProjectFile) -> Result<String, String> {
    serde_json::to_string_pretty(settings)
        .map(|text| text + "\n")
        .map_err(|e| e.to_string())
}

pub fn save(project: &Project) -> Result<(), String> {
    let text = to_text(&project.settings)?;
    ledger::write_atomic(&project.file, &text)
        .map_err(|e| format!("{}: {e}", project.file.display()))
}

#[tauri::command]
pub fn load_rules(project: String) -> Result<Vec<Rule>, String> {
    Ok(load(Path::new(&project))?.settings.rules)
}

/// Returns the rules left.
#[tauri::command]
pub fn remove_rule(project: String, rule: Rule) -> Result<Vec<Rule>, String> {
    let mut project = load(Path::new(&project))?;
    project.settings.rules.retain(|r| *r != rule);
    save(&project)?;
    Ok(project.settings.rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(payee: &str, description: &str) -> Rule {
        Rule {
            payee: payee.into(),
            description: description.into(),
            account: "Expenses:Food".into(),
        }
    }

    /// A project file from before rules existed.
    fn old_project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.beanbook");
        std::fs::write(&file, r#"{"format":1,"ledger":"main.beancount"}"#).unwrap();
        (dir, file)
    }

    #[test]
    fn rules_survive_a_save() {
        let (_dir, file) = old_project();
        let read = || std::fs::read_to_string(&file).unwrap();
        let mut project = load(&file).unwrap();
        assert!(project.settings.rules.is_empty());
        save(&project).unwrap();
        assert_eq!(
            read(),
            "{\n  \"format\": 1,\n  \"ledger\": \"main.beancount\"\n}\n"
        );

        let rules = [rule("Metro", "groceries"), rule("", "POS 12")];
        project.settings.rules = rules.to_vec();
        save(&project).unwrap();
        assert_eq!(load(&file).unwrap().settings.rules, rules);
        assert_eq!(
            read(),
            r#"{
  "format": 1,
  "ledger": "main.beancount",
  "rules": [
    {
      "payee": "Metro",
      "description": "groceries",
      "account": "Expenses:Food"
    },
    {
      "description": "POS 12",
      "account": "Expenses:Food"
    }
  ]
}
"#
        );
    }

    #[test]
    fn remove_rule_keeps_the_rest() {
        let (_dir, file) = old_project();
        let mut project = load(&file).unwrap();
        project.settings.rules = vec![rule("Metro", "a"), rule("", "a"), rule("Metro", "b")];
        save(&project).unwrap();
        let path = file.to_string_lossy().into_owned();
        let left = remove_rule(path.clone(), rule("", "a")).unwrap();
        assert_eq!(left, [rule("Metro", "a"), rule("Metro", "b")]);
        assert_eq!(load_rules(path).unwrap(), left);
        assert_eq!(load(&file).unwrap().settings.ledger, "main.beancount");
    }
}
