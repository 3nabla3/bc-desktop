//! Creates a new project folder (onboarding wizard).

use crate::accounts::{valid_currency, validate_open};
use crate::model::{Open, quote};
use crate::project::{EXTENSION, FORMAT, ProjectFile};
use chrono::NaiveDate;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const ALWAYS: &[&str] = &["Equity:Opening-Balances", "Expenses:Uncategorized"];

fn slug(title: &str) -> String {
    let s: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    // Keep the file name well under the 255-byte limit.
    s.trim_matches('-')
        .chars()
        .take(60)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

/// Folder name for `title`, without the characters an OS forbids.
fn folder_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .take(60)
        .collect();
    name.trim_start()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string()
}

/// Where a project titled `title` goes inside the `parent` folder.
fn project_root(parent: &str, title: &str) -> Result<PathBuf, String> {
    let name = folder_name(title);
    // The name can be empty even with a slug: 60 dots, then a letter.
    if slug(title).is_empty() || name.is_empty() {
        return Err("title is required".into());
    }
    Ok(Path::new(parent).join(name))
}

/// Write a new file, failing if it already exists.
fn create(path: &Path, text: &str) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The folder `create_project` would use, for the wizard's preview. None without a usable title.
#[tauri::command]
pub fn project_folder(parent: String, title: String) -> Option<String> {
    project_root(&parent, &title)
        .ok()
        .map(|root| root.to_string_lossy().into_owned())
}

/// Scaffold a project in a subfolder of `parent` named after `title` (must be empty or
/// missing). `accounts` and `categories` are opens built by the wizard. Returns the
/// `.bc-desktop` path.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn create_project(
    parent: String,
    title: String,
    currency: String,
    start_date: NaiveDate,
    currencies: Vec<String>,
    accounts: Vec<Open>,
    categories: Vec<Open>,
) -> Result<String, String> {
    let root = project_root(&parent, &title)?;
    let folder = root.display();
    if let Some(c) = std::iter::once(&currency)
        .chain(&currencies)
        .find(|c| !valid_currency(c))
    {
        return Err(format!("invalid currency {c}"));
    }
    let mut seen = std::collections::HashSet::new();
    for o in accounts.iter().chain(&categories) {
        validate_open(o)?;
        if !seen.insert(&o.account) {
            return Err(format!("{} is listed twice", o.account));
        }
    }
    std::fs::create_dir_all(&root).map_err(|e| format!("{folder}: {e}"))?;
    if std::fs::read_dir(&root)
        .map_err(|e| format!("{folder}: {e}"))?
        .next()
        .is_some()
    {
        return Err(format!("{folder} is not empty"));
    }
    std::fs::create_dir(root.join("journals")).map_err(|e| e.to_string())?;
    std::fs::create_dir(root.join("documents")).map_err(|e| e.to_string())?;

    let mut ledger = format!(
        "option \"title\" {}\noption \"operating_currency\" {}\noption \"documents\" \"documents\"\n\n",
        quote(&title),
        quote(&currency)
    );
    for c in std::iter::once(&currency).chain(currencies.iter().filter(|c| **c != currency)) {
        ledger += &format!("{start_date} commodity {c}\n");
    }
    ledger += "\ninclude \"accounts.beancount\"\ninclude \"prices.beancount\"\n";

    let mut opens: Vec<Open> = ALWAYS
        .iter()
        .filter(|a| !accounts.iter().chain(&categories).any(|o| o.account == **a))
        .map(|a| Open {
            date: start_date,
            account: a.to_string(),
            currencies: vec![],
            meta: BTreeMap::new(),
        })
        .collect();
    opens.extend(accounts);
    opens.extend(categories);
    let accounts_text: String = opens.iter().map(|o| o.to_beancount() + "\n").collect();

    let file = root.join(format!("{}.{EXTENSION}", slug(&title)));
    let settings = ProjectFile {
        format: FORMAT,
        ledger: "ledger.beancount".into(),
    };
    create(&root.join("ledger.beancount"), &ledger)?;
    create(&root.join("accounts.beancount"), &accounts_text)?;
    create(&root.join("prices.beancount"), "")?;
    create(
        &file,
        &serde_json::to_string(&settings).map_err(|e| e.to_string())?,
    )?;
    Ok(file.to_string_lossy().into_owned())
}

/// Importer names and their required `open` metadata keys, for the forms.
#[tauri::command]
pub fn importer_fields() -> Vec<(&'static str, Vec<&'static str>)> {
    crate::importers::importer_fields()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(account: &str, currencies: &[&str], meta: &[(&str, &str)]) -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            account: account.into(),
            currencies: currencies.iter().map(|c| c.to_string()).collect(),
            meta: meta
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn run(parent: &Path, title: &str) -> Result<String, String> {
        create_project(
            parent.to_string_lossy().into(),
            title.into(),
            "CAD".into(),
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            vec!["USD".into(), "CAD".into()],
            vec![open(
                "Liabilities:Visa",
                &["CAD"],
                &[("importer", "scotia-visa"), ("card-last4", "1234")],
            )],
            vec![open("Expenses:Groceries", &[], &[("description", "Food")])],
        )
    }

    #[test]
    fn scaffolds_project() {
        let dir = tempfile::tempdir().unwrap();
        // What else the parent holds doesn't matter.
        std::fs::write(dir.path().join("x"), "").unwrap();
        let root = dir.path().join("Personal Ledger!");
        let file = run(dir.path(), "Personal Ledger!").unwrap();
        assert_eq!(
            file,
            root.join("personal-ledger.bc-desktop").to_string_lossy()
        );
        let p = crate::project::load(Path::new(&file)).unwrap();
        assert_eq!(p.ledger_path(), root.join("ledger.beancount"));
        let ledger = std::fs::read_to_string(root.join("ledger.beancount")).unwrap();
        assert!(ledger.contains("option \"title\" \"Personal Ledger!\""));
        assert!(ledger.contains("2026-01-01 commodity CAD\n2026-01-01 commodity USD\n"));
        assert!(ledger.contains("include \"accounts.beancount\""));
        let accounts = std::fs::read_to_string(root.join("accounts.beancount")).unwrap();
        assert!(accounts.contains("2026-01-01 open Equity:Opening-Balances\n"));
        assert!(accounts.contains("2026-01-01 open Expenses:Uncategorized\n"));
        assert!(accounts.contains(
            "2026-01-01 open Liabilities:Visa  CAD\n  card-last4: \"1234\"\n  importer: \"scotia-visa\"\n"
        ));
        assert!(accounts.contains("open Expenses:Groceries\n  description: \"Food\"\n"));
        assert_eq!(
            std::fs::read_to_string(root.join("prices.beancount")).unwrap(),
            ""
        );
        assert!(root.join("journals").is_dir() && root.join("documents").is_dir());
    }

    #[test]
    fn refuses_non_empty_subfolder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Home");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("x"), "").unwrap();
        assert_eq!(
            run(dir.path(), "Home").unwrap_err(),
            format!("{} is not empty", root.display())
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    }

    #[test]
    fn uses_empty_subfolder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Home")).unwrap();
        assert!(run(dir.path(), "Home").is_ok());
    }

    #[test]
    fn folder_name_is_safe() {
        assert_eq!(folder_name("Hello World"), "Hello World");
        assert_eq!(folder_name(r#"a/b\c:d*e?f"g<h>i|j"#), "a-b-c-d-e-f-g-h-i-j");
        assert_eq!(folder_name("a\tb"), "a-b");
        assert_eq!(folder_name(" ..Home. . "), "..Home");
        assert_eq!(folder_name(&"é".repeat(80)).chars().count(), 60);
    }

    #[test]
    fn title_with_forbidden_characters() {
        let dir = tempfile::tempdir().unwrap();
        let file = run(dir.path(), "Home / Business").unwrap();
        let root = dir.path().join("Home - Business");
        assert_eq!(Path::new(&file).parent(), Some(root.as_path()));
        let ledger = std::fs::read_to_string(root.join("ledger.beancount")).unwrap();
        assert!(ledger.contains("option \"title\" \"Home / Business\""));
    }

    #[test]
    fn title_without_a_slug_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(run(dir.path(), "..").unwrap_err(), "title is required");
        assert_eq!(project_folder("/x".into(), "..".into()), None);
        let dots = ".".repeat(60) + "a";
        assert_eq!(project_folder("/x".into(), dots), None);
    }
}
