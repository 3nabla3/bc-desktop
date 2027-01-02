//! Creates a new project folder (onboarding wizard).

use crate::accounts::{valid_currency, validate_open};
use crate::import::{OPENING_BALANCES, UNCATEGORIZED, holds_money};
use crate::importers::{IMPORTERS, Importer};
use crate::model::{Amount, Balance, Open, Posting, Txn, quote};
use crate::project::{EXTENSION, FORMAT, ProjectFile, to_text};
use chrono::NaiveDate;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const ALWAYS: &[&str] = &[OPENING_BALANCES, UNCATEGORIZED];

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

/// Each balance is in an asset or liability account of `accounts`, once, in a currency it takes.
pub(crate) fn check_balances(balances: &[Balance], accounts: &[Open]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for Balance {
        account, amount, ..
    } in balances
    {
        let open = accounts
            .iter()
            .find(|o| o.account == *account)
            .filter(|_| holds_money(account))
            .ok_or(format!("{account} can't have a starting balance"))?;
        let currency = &amount.currency;
        if !valid_currency(currency)
            || !(open.currencies.is_empty() || open.currencies.contains(currency))
        {
            return Err(format!("{account} can't have a balance in {currency:?}"));
        }
        if !seen.insert(account) {
            return Err(format!("{account} has two starting balances"));
        }
    }
    Ok(())
}

/// What `balance` needs to be true from `date` on.
pub(crate) fn opening_transaction(date: NaiveDate, balance: Balance) -> Txn {
    let Balance {
        account, amount, ..
    } = balance;
    let other = Amount::new(-amount.number, &amount.currency);
    Txn {
        date,
        flag: '*',
        payee: None,
        narration: "Starting balance".into(),
        meta: BTreeMap::new(),
        postings: vec![
            Posting::new(&account, Some(amount)),
            Posting::new(OPENING_BALANCES, Some(other)),
        ],
    }
}

/// Scaffold a project in a subfolder of `parent` named after `title` (must be empty or
/// missing). `accounts` and `categories` are opens built by the wizard, and `balances` what
/// was in the accounts on `start_date`, whatever their own date. Returns the `.beanbook` path.
#[tauri::command]
pub fn create_project(
    parent: String,
    title: String,
    currency: String,
    start_date: NaiveDate,
    accounts: Vec<Open>,
    categories: Vec<Open>,
    balances: Vec<Balance>,
) -> Result<String, String> {
    let root = project_root(&parent, &title)?;
    let folder = root.display();
    if !valid_currency(&currency) {
        return Err(format!("invalid currency {currency}"));
    }
    let mut seen = std::collections::HashSet::new();
    for o in accounts.iter().chain(&categories) {
        validate_open(o)?;
        if !seen.insert(&o.account) {
            return Err(format!("{} is listed twice", o.account));
        }
    }
    check_balances(&balances, &accounts)?;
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

    let ledger = format!(
        "option \"title\" {}\noption \"operating_currency\" {}\noption \"documents\" \"documents\"\n\ninclude \"accounts.beancount\"\ninclude \"prices.beancount\"\n",
        quote(&title),
        quote(&currency)
    );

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
    let accounts_text: String = opens
        .iter()
        .flat_map(|o| {
            let balance = balances
                .iter()
                .find(|b| b.account == o.account && !b.amount.number.is_zero());
            let opening = balance.map(|b| opening_transaction(start_date, b.clone()));
            [Some(o.to_beancount()), opening.map(|t| t.to_beancount())]
        })
        .flatten()
        .map(|text| text + "\n")
        .collect();

    let file = root.join(format!("{}.{EXTENSION}", slug(&title)));
    let settings = ProjectFile {
        format: FORMAT,
        ledger: "ledger.beancount".into(),
        rules: vec![],
        imports: Default::default(),
    };
    let main = root.join("ledger.beancount");
    create(&main, &ledger)?;
    create(&root.join("accounts.beancount"), &accounts_text)?;
    create(&root.join("prices.beancount"), "")?;
    create(
        &file,
        // Not `save`: a new file must not replace one.
        &to_text(&settings)?,
    )?;
    Ok(file.to_string_lossy().into_owned())
}

/// The importers and the metadata each one needs on its `open`, for the forms.
#[tauri::command]
pub fn importer_fields() -> &'static [Importer] {
    IMPORTERS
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
            vec![open(
                "Liabilities:Visa",
                &["CAD"],
                &[("importer", "scotia-visa"), ("card-last4", "1234")],
            )],
            vec![open("Expenses:Groceries", &[], &[("description", "Food")])],
            vec![],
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
            root.join("personal-ledger.beanbook").to_string_lossy()
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{\n  \"format\": 1,\n  \"ledger\": \"ledger.beancount\"\n}\n"
        );
        let p = crate::project::load(Path::new(&file)).unwrap();
        assert_eq!(p.ledger_path(), root.join("ledger.beancount"));
        let ledger = std::fs::read_to_string(root.join("ledger.beancount")).unwrap();
        assert!(ledger.contains("option \"title\" \"Personal Ledger!\""));
        assert!(ledger.contains("option \"operating_currency\" \"CAD\""));
        assert!(!ledger.contains("commodity"));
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

    const CHEQUING: &str = "Assets:Scotia:Chequing";
    const VISA: &str = "Liabilities:Scotia:Visa";

    fn run_with(parent: &Path, balances: &[(&str, i64, &str)]) -> Result<String, String> {
        let start = NaiveDate::from_ymd_opt(2026, 3, 2).unwrap();
        let chequing = &[("importer", "scotia-chequing"), ("account-last4", "7350")];
        let visa = &[("importer", "scotia-visa"), ("card-last4", "4821")];
        let accounts = [
            open(CHEQUING, &["CAD"], chequing),
            open(VISA, &["CAD"], visa),
            open("Income:Salary", &[], &[]),
        ];
        let balances = balances.iter().map(|(account, cents, currency)| Balance {
            date: start,
            account: account.to_string(),
            amount: Amount::new(rust_decimal::Decimal::new(*cents, 2), currency),
        });
        create_project(
            parent.to_string_lossy().into(),
            "Home".into(),
            "CAD".into(),
            start,
            accounts
                .map(|o| Open { date: start, ..o })
                .into_iter()
                .collect(),
            vec![],
            balances.collect(),
        )
    }

    #[test]
    fn starting_balances_then_an_import() {
        let dir = tempfile::tempdir().unwrap();
        // The Visa file has a row of the same amount on the same day.
        let file = run_with(
            dir.path(),
            &[(CHEQUING, 120_000, "CAD"), (VISA, -9_400, "CAD")],
        )
        .unwrap();
        let paths = ["scotia-chequing_7350_031426.csv", "scotia-visa.csv"]
            .map(|name| format!("tests/fixtures/{name}"));
        let files = crate::import::prepare_import(file.clone(), "2026-03".into(), paths.into())
            .unwrap()
            .files;
        assert_eq!(
            files
                .iter()
                .map(|f| (f.txns.len(), f.duplicates))
                .collect::<Vec<_>>(),
            [(6, 0), (5, 0)]
        );
        let ledger = crate::import::commit_import(
            file.clone(),
            "2026-03".into(),
            files,
            vec![],
            vec![],
            None,
        )
        .unwrap()
        .ledger;
        assert!(ledger.errors.is_empty(), "{:?}", ledger.errors);
        let postings = ledger.txns.iter().flat_map(|t| &t.postings);
        let total: rust_decimal::Decimal = postings
            .filter(|p| p.account == CHEQUING)
            .filter_map(|p| Some(p.amount.as_ref()?.number))
            .sum();
        assert_eq!(ledger.balances.len(), 1);
        assert_eq!(total, ledger.balances[0].amount.number);

        // Skipped when bean-check isn't installed (CI).
        let main = crate::project::load(Path::new(&file))
            .unwrap()
            .ledger_path();
        if let Ok(check) = std::process::Command::new("bean-check").arg(main).output() {
            let errors = String::from_utf8_lossy(&check.stderr);
            assert!(check.status.success(), "{errors}");
        }
    }

    #[test]
    fn starting_balances_are_under_their_open() {
        let dir = tempfile::tempdir().unwrap();
        run_with(dir.path(), &[(CHEQUING, 120_000, "CAD"), (VISA, 0, "CAD")]).unwrap();
        let root = dir.path().join("Home");
        let accounts = std::fs::read_to_string(root.join("accounts.beancount")).unwrap();
        assert!(accounts.contains(
            "  importer: \"scotia-chequing\"\n\n2026-03-02 * \"Starting balance\"\n  \
             Assets:Scotia:Chequing  1200 CAD\n  Equity:Opening-Balances  -1200 CAD\n\n2026-03-02 open"
        ));
        // A zero one is not written.
        assert_eq!(accounts.matches("Starting balance").count(), 1);
        let journals = std::fs::read_dir(root.join("journals")).unwrap();
        assert_eq!(journals.count(), 0);
    }

    #[test]
    fn refused_balances_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for balances in [
            &[("Assets:Unknown", 100, "CAD")][..],
            &[("Income:Salary", 100, "CAD")],
            &[(CHEQUING, 100, "USD")],
            &[(CHEQUING, 100, "CAD"), (CHEQUING, 200, "CAD")],
        ] {
            assert!(run_with(dir.path(), balances).is_err(), "{balances:?}");
            assert!(!dir.path().join("Home").exists());
        }
    }
}
