//! Project view commands: the parsed ledger, "Add account" and "Edit account".

use crate::ledger::{self, Ledger};
use crate::model::{Open, quote};
use crate::project;
use std::path::Path;

const ROOTS: &[&str] = &["Assets", "Liabilities", "Equity", "Income", "Expenses"];

/// Whether beancount accepts this account name.
#[tauri::command]
pub fn valid_account(name: &str) -> bool {
    let mut parts = name.split(':');
    ROOTS.contains(&parts.next().unwrap_or(""))
        && name.contains(':')
        && parts.all(|p| {
            p.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit())
                && p.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
}

/// Name, currencies and metadata keys of an `open` beancount will accept.
pub fn validate_open(open: &Open) -> Result<(), String> {
    if !valid_account(&open.account) {
        return Err(format!("invalid account name {}", open.account));
    }
    if let Some(c) = open.currencies.iter().find(|c| !valid_currency(c)) {
        return Err(format!("invalid currency {c}"));
    }
    if let Some(k) = open.meta.keys().find(|k| !ledger::is_meta_key(k)) {
        return Err(format!("invalid metadata key {k}"));
    }
    Ok(())
}

pub fn valid_currency(c: &str) -> bool {
    c.starts_with(|c: char| c.is_ascii_uppercase())
        && c.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "'._-".contains(c))
}

/// Shared precondition of every write command.
pub fn writable(l: &Ledger) -> Result<(), String> {
    match l
        .errors
        .iter()
        .find(|e| e.ends_with(ledger::MISPLACED_OPEN))
    {
        Some(e) => Err(format!("{e}; fix it before making changes")),
        None => Ok(()),
    }
}

#[tauri::command]
pub fn load_ledger(project: String) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    Ok(ledger::load(&p.ledger_path()))
}

/// Append an `open` to `accounts.beancount`, then return the re-parsed ledger.
#[tauri::command]
pub fn add_account(project: String, open: Open) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    validate_open(&open)?;
    let l = ledger::load(&p.ledger_path());
    writable(&l)?;
    if l.opens.iter().any(|o| o.account == open.account) {
        return Err(format!("{} is already open", open.account));
    }
    // Next to the main ledger, which includes it (that's where scaffold puts it).
    let file = p.ledger_path().with_file_name("accounts.beancount");
    ledger::append(&file, &open.to_beancount()).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(ledger::load(&p.ledger_path()))
}

/// Replace the `open` `before` with `after` in `accounts.beancount`, touching
/// only its block, then return the re-parsed ledger.
#[tauri::command]
pub fn update_account(project: String, before: Open, after: Open) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    update(&p.ledger_path(), &before, &after)?;
    Ok(ledger::load(&p.ledger_path()))
}

fn update(main: &Path, before: &Open, after: &Open) -> Result<(), String> {
    let l = ledger::load(main);
    writable(&l)?;
    validate_open(after)?;
    let a = &before.account;
    if after.account != *a {
        return Err("an account can't be renamed".into());
    }
    let stale = || format!("{a} changed on disk; reload the project");
    let mut found = l.opens.iter().filter(|o| o.account == *a);
    match (found.next(), found.next()) {
        (_, Some(_)) => return Err(format!("{a} is opened more than once")),
        (Some(o), None) if o == before => {}
        _ => return Err(stale()),
    }
    // Currencies are checked only when narrowed: keeping them can't add a violation.
    let narrowed = !after.currencies.is_empty()
        && (before.currencies.is_empty()
            || before
                .currencies
                .iter()
                .any(|c| !after.currencies.contains(c)));
    check_usage(&l, after, narrowed)?;

    let file = main.with_file_name("accounts.beancount");
    let err = |e: std::io::Error| format!("{}: {e}", file.display());
    let mut text = std::fs::read_to_string(&file).map_err(err)?;
    let range = ledger::blocks(&text)
        .into_iter()
        .find(|r| {
            let w: Vec<&str> = ledger::strip_comment(&text[r.clone()])
                .split_whitespace()
                .take(3)
                .collect();
            w.get(1..) == Some(&["open", a.as_str()][..])
        })
        .ok_or_else(stale)?;
    let original = text.clone();
    let merged = merge(&text[range.clone()], before, after);
    text.replace_range(range, &merged);
    ledger::write_atomic(&file, &text).map_err(err)?;
    // Safety net: the parser must read back exactly `after`, else undo.
    if ledger::load(main).opens.iter().find(|o| o.account == *a) != Some(after) {
        ledger::write_atomic(&file, &original).map_err(err)?;
        return Err(format!(
            "{a}: the edit didn't read back as saved; nothing was changed"
        ));
    }
    Ok(())
}

/// The new date and currencies must still cover the account's postings and balances.
fn check_usage(l: &Ledger, open: &Open, currencies: bool) -> Result<(), String> {
    let a = &open.account;
    let postings = l.txns.iter().flat_map(|t| {
        t.postings.iter().filter(|p| p.account == *a).map(move |p| {
            let c = match &p.amount {
                Some(x) => Some(x.currency.clone()),
                None => crate::import::inferred(t, p)
                    .and_then(|q| q.amount)
                    .map(|x| x.currency),
            };
            ("posting", t.date, c)
        })
    });
    let balances = l
        .balances
        .iter()
        .filter(|b| b.account == *a)
        .map(|b| ("balance", b.date, Some(b.amount.currency.clone())));
    for (kind, date, cur) in postings.chain(balances) {
        if date < open.date {
            return Err(format!("{a} has a {kind} on {date}, before {}", open.date));
        }
        if !currencies {
            continue;
        }
        match cur {
            Some(c) if !open.currencies.contains(&c) => {
                return Err(format!("{a} already uses {c}"));
            }
            Some(_) => {}
            None => {
                return Err(format!(
                    "{a} has a posting on {date} whose currency can't be inferred; leave the currencies empty"
                ));
            }
        }
    }
    Ok(())
}

/// The `open` block with `before`→`after` applied: unchanged lines stay raw,
/// keys only in the file (not in `before`) are never touched.
fn merge(block: &str, before: &Open, after: &Open) -> String {
    // shortcut: a block with mixed line endings comes back all CRLF, fine until files mix them.
    let nl = if block.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = block.lines().map(String::from).collect();
    if before.date != after.date || before.currencies != after.currencies {
        let code = ledger::strip_comment(&lines[0]);
        // The booking method (`"FIFO"`) isn't modeled: carried over as written.
        let booking = code.find('"').map(|i| code[i..].trim_end());
        let comment = &lines[0][code.len()..];
        lines[0] = [
            Some(after.header().as_str()),
            booking,
            Some(comment).filter(|c| !c.is_empty()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    }
    let mut last = 0;
    let mut i = 1;
    while i < lines.len() {
        let code = ledger::strip_comment(&lines[i]);
        if let Some((k, _)) = ledger::split_meta(code.trim()) {
            match after.meta.get(&k) {
                None if before.meta.contains_key(&k) => {
                    lines.remove(i);
                    continue;
                }
                Some(v) if before.meta.get(&k) != Some(v) => {
                    let indent = &code[..code.len() - code.trim_start().len()];
                    let comment = &lines[i][code.len()..];
                    let sep = if comment.is_empty() { "" } else { " " };
                    lines[i] = format!("{indent}{k}: {}{sep}{comment}", quote(v));
                }
                _ => {}
            }
            last = i;
        }
        i += 1;
    }
    let new = after
        .meta
        .iter()
        .filter(|(k, _)| !before.meta.contains_key(*k))
        .map(|(k, v)| format!("  {k}: {}", quote(v)));
    lines.splice(last + 1..last + 1, new);
    let mut out = lines.join(nl);
    if block.ends_with('\n') {
        out.push_str(nl);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names() {
        for ok in [
            "Assets:Bank",
            "Expenses:Food:2026",
            "Liabilities:Visa-Card",
            "Income:Salaire-Été",
        ] {
            assert!(valid_account(ok), "{ok}");
        }
        for bad in [
            "Assets",
            "Foo:Bar",
            "Assets:bank",
            "Assets::X",
            "Assets:A B",
            "Assets:X\n2026",
        ] {
            assert!(!valid_account(bad), "{bad}");
        }
    }

    fn open(date: &str, currencies: &[&str], meta: &[(&str, &str)]) -> Open {
        Open {
            date: date.parse().unwrap(),
            account: "Assets:Bank".into(),
            currencies: currencies.iter().map(|c| c.to_string()).collect(),
            meta: meta
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn merge_keeps_unchanged_lines_raw() {
        let block = "2026-01-01 open Assets:Bank  CAD ; main\r\n  importer: scotia-chequing ; raw\r\n  account-last4: \"1234\"\r\n  ; note\r\n  custom-key: 'x'\r\n";
        let before = open(
            "2026-01-01",
            &["CAD"],
            &[
                ("importer", "scotia-chequing"),
                ("account-last4", "1234"),
                ("custom-key", "'x'"),
            ],
        );
        // Nothing changed: same bytes.
        assert_eq!(merge(block, &before, &before), block);

        // New importer: its old field dropped, a new one added, description added,
        // date changed; the unknown key and the comments stay.
        let after = open(
            "2025-12-01",
            &["CAD"],
            &[
                ("importer", "wise"),
                ("description", "My \"bank\""),
                ("custom-key", "'x'"),
            ],
        );
        assert_eq!(
            merge(block, &before, &after),
            "2025-12-01 open Assets:Bank  CAD ; main\r\n  importer: \"wise\" ; raw\r\n  ; note\r\n  custom-key: 'x'\r\n  description: \"My \\\"bank\\\"\"\r\n"
        );

        // A header with no metadata gets the new key right below it.
        let bare = open("2026-01-01", &[], &[]);
        let with = open("2026-01-01", &[], &[("description", "d")]);
        assert_eq!(
            merge("2026-01-01 open Assets:Bank", &bare, &with),
            "2026-01-01 open Assets:Bank\n  description: \"d\""
        );
    }

    #[test]
    fn update_keeps_booking_and_spaced_currencies() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("ledger.beancount");
        std::fs::write(&main, "include \"accounts.beancount\"\n").unwrap();
        let file = dir.path().join("accounts.beancount");
        std::fs::write(
            &file,
            "2026-01-01 open Assets:Bank  CAD, USD \"FIFO\" ; c\n\n  description: \"x\"\n",
        )
        .unwrap();
        let before = open("2026-01-01", &["CAD", "USD"], &[]);
        // The indented line after the blank one isn't the open's metadata.
        assert_eq!(ledger::load(&main).opens, std::slice::from_ref(&before));
        update(&main, &before, &open("2025-01-01", &["CAD", "USD"], &[])).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "2025-01-01 open Assets:Bank  CAD,USD \"FIFO\" ; c\n\n  description: \"x\"\n"
        );
    }

    #[test]
    fn update_skips_currency_check_unless_narrowed() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("ledger.beancount");
        std::fs::write(&main, "include \"accounts.beancount\"\n2026-01-03 * \"Buy\"\n  Assets:Inv  10 VTI {100 CAD}\n  Assets:Bank\n").unwrap();
        std::fs::write(
            dir.path().join("accounts.beancount"),
            "2026-01-01 open Assets:Bank  CAD\n2026-01-01 open Assets:Inv\n",
        )
        .unwrap();
        // The elided leg's currency can't be inferred (cost on the other leg).
        let before = open("2026-01-01", &["CAD"], &[]);
        let described = open("2026-01-01", &["CAD"], &[("description", "d")]);
        update(&main, &before, &described).unwrap();
        assert!(
            update(
                &main,
                &described,
                &open("2026-01-01", &["USD"], &[("description", "d")])
            )
            .unwrap_err()
            .contains("can't be inferred")
        );
    }

    /// A project with Assets:Bank opened on 2026-01-01 in CAD,USD and used on
    /// 2026-01-03 (CAD posting) and 2026-01-31 (USD balance).
    fn project(dir: &Path) -> std::path::PathBuf {
        let main = dir.join("ledger.beancount");
        std::fs::write(
            &main,
            "option \"operating_currency\" \"CAD\"\ninclude \"accounts.beancount\"\ninclude \"journal.beancount\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("accounts.beancount"),
            "; accounts\n2026-01-01 open Assets:Bank  CAD,USD\n  importer: \"scotia-chequing\"\n\n2026-01-01 open Expenses:Food\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("journal.beancount"),
            "2026-01-03 * \"Shop\"\n  Expenses:Food  5 CAD\n  Assets:Bank\n\n2026-01-31 balance Assets:Bank  0 USD\n",
        )
        .unwrap();
        main
    }

    #[test]
    fn update_rewrites_only_the_open_block() {
        let dir = tempfile::tempdir().unwrap();
        let main = project(dir.path());
        let before = open(
            "2026-01-01",
            &["CAD", "USD"],
            &[("importer", "scotia-chequing")],
        );
        let after = open("2026-01-02", &[], &[("importer", "scotia-chequing")]);
        update(&main, &before, &after).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("accounts.beancount")).unwrap(),
            "; accounts\n2026-01-02 open Assets:Bank\n  importer: \"scotia-chequing\"\n\n2026-01-01 open Expenses:Food\n"
        );
        assert_eq!(ledger::load(&main).opens[0], after);
    }

    #[test]
    fn update_rejections() {
        let dir = tempfile::tempdir().unwrap();
        let main = project(dir.path());
        let accounts = std::fs::read_to_string(dir.path().join("accounts.beancount")).unwrap();
        let before = open(
            "2026-01-01",
            &["CAD", "USD"],
            &[("importer", "scotia-chequing")],
        );
        let meta = &[("importer", "scotia-chequing")];
        let err = |after: Open| update(&main, &before, &after).unwrap_err();

        assert_eq!(
            err(open("2026-01-04", &["CAD", "USD"], meta)),
            "Assets:Bank has a posting on 2026-01-03, before 2026-01-04"
        );
        assert_eq!(
            err(open("2026-01-01", &["CAD"], meta)),
            "Assets:Bank already uses USD"
        );
        // The elided leg is inferred as CAD from the other posting.
        assert_eq!(
            err(open("2026-01-01", &["USD"], meta)),
            "Assets:Bank already uses CAD"
        );
        let mut renamed = before.clone();
        renamed.account = "Assets:Other".into();
        assert_eq!(err(renamed), "an account can't be renamed");
        let stale = open("2026-01-01", &["CAD"], meta);
        assert_eq!(
            update(&main, &stale, &before).unwrap_err(),
            "Assets:Bank changed on disk; reload the project"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("accounts.beancount")).unwrap(),
            accounts
        );

        // An open outside accounts.beancount blocks every write.
        std::fs::write(
            dir.path().join("journal.beancount"),
            "2026-01-01 open Assets:Cash\n",
        )
        .unwrap();
        assert!(err(before.clone()).contains(ledger::MISPLACED_OPEN));
        assert!(writable(&ledger::load(&main)).is_err());

        // Opened twice.
        std::fs::write(dir.path().join("journal.beancount"), "").unwrap();
        std::fs::write(
            dir.path().join("accounts.beancount"),
            format!("{accounts}2026-01-01 open Assets:Bank\n"),
        )
        .unwrap();
        assert_eq!(err(before.clone()), "Assets:Bank is opened more than once");
    }

    /// Edits an open in a scaffolded project, then runs the real bean-check.
    /// Skipped when bean-check isn't installed (CI).
    #[test]
    fn update_passes_bean_check() {
        if std::process::Command::new("bean-check")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let visa = Open {
            account: "Liabilities:Visa".into(),
            ..open(
                "2026-01-01",
                &["CAD"],
                &[("importer", "scotia-visa"), ("card-last4", "1234")],
            )
        };
        let file = crate::scaffold::create_project(
            dir.path().to_string_lossy().into(),
            "T".into(),
            "CAD".into(),
            "2026-01-01".parse().unwrap(),
            vec![visa.clone()],
            vec![],
            vec![],
        )
        .unwrap();
        let main = project::load(Path::new(&file)).unwrap().ledger_path();
        let opened = ledger::load(&main)
            .opens
            .into_iter()
            .find(|o| o.account == visa.account)
            .unwrap();
        let mut after = opened.clone();
        after.date = "2025-06-01".parse().unwrap();
        after.currencies = vec!["CAD".into(), "USD".into()];
        after.meta.insert("description".into(), "Card \"x\"".into());
        after.meta.remove("card-last4");
        update(&main, &opened, &after).unwrap();
        let check = std::process::Command::new("bean-check")
            .arg(&main)
            .output()
            .unwrap();
        assert!(
            check.status.success(),
            "{}",
            String::from_utf8_lossy(&check.stderr)
        );
        assert_eq!(
            ledger::load(&main)
                .opens
                .into_iter()
                .find(|o| o.account == visa.account),
            Some(after)
        );
    }
}
