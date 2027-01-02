//! Project view commands: the parsed ledger, "Add account" and "Edit account".

use crate::import::OPENING_BALANCES;
use crate::ledger::{self, Ledger, Opening, Place};
use crate::model::{Balance, Open, quote};
use crate::project;
use crate::scaffold::{check_balances, opening_transaction};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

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

/// Add `open` to `accounts.beancount` with its opening balance, then return the re-parsed ledger.
#[tauri::command]
pub fn add_account(
    project: String,
    open: Open,
    opening: Option<Balance>,
) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    validate_open(&open)?;
    let l = ledger::load(&p.ledger_path());
    writable(&l)?;
    if l.opens.iter().any(|o| o.account == open.account) {
        return Err(format!("{} is already open", open.account));
    }
    check_opening(&open, opening.as_ref())?;
    write(&p.ledger_path(), &l, &[open], opening.as_slice())?;
    Ok(ledger::load(&p.ledger_path()))
}

/// Replace the `open` `before` with `after` in `accounts.beancount`, touching
/// only its block, and set the opening balance: None keeps it, zero removes it.
/// Then return the re-parsed ledger.
#[tauri::command]
pub fn update_account(
    project: String,
    before: Open,
    after: Open,
    opening: Option<Balance>,
) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    update(&p.ledger_path(), &before, &after, opening.as_ref())?;
    Ok(ledger::load(&p.ledger_path()))
}

fn check_opening(open: &Open, opening: Option<&Balance>) -> Result<(), String> {
    let Some(opening) = opening else {
        return Ok(());
    };
    check_balances(std::slice::from_ref(opening), std::slice::from_ref(open))?;
    if opening.date < open.date && !opening.amount.number.is_zero() {
        return Err(format!(
            "{} has an opening balance on {}, before {}",
            open.account, opening.date, open.date
        ));
    }
    Ok(())
}

fn update(
    main: &Path,
    before: &Open,
    after: &Open,
    opening: Option<&Balance>,
) -> Result<(), String> {
    let l = ledger::load(main);
    writable(&l)?;
    validate_open(after)?;
    let a = &before.account;
    if after.account != *a {
        return Err("an account can't be renamed".into());
    }
    let mut found = l.opens.iter().filter(|o| o.account == *a);
    match (found.next(), found.next()) {
        (_, Some(_)) => return Err(format!("{a} is opened more than once")),
        (Some(o), None) if o == before => {}
        _ => return Err(format!("{a} changed on disk; reload the project")),
    }
    // Currencies are checked only when narrowed: keeping them can't add a violation.
    let narrowed = !after.currencies.is_empty()
        && (before.currencies.is_empty()
            || before
                .currencies
                .iter()
                .any(|c| !after.currencies.contains(c)));
    check_opening(after, opening)?;
    let replaced = opening.and_then(|_| Some(&l.opening(a)?.place));
    check_usage(&l, after, narrowed, replaced)?;
    write(
        main,
        &l,
        std::slice::from_ref(after),
        opening.cloned().as_slice(),
    )?;
    Ok(())
}

/// Files as they were before a change. None: there was no file.
pub struct Undo(Vec<(PathBuf, Option<String>)>);

impl Undo {
    pub fn restore(&self) -> Result<(), String> {
        let restored = self.0.iter().map(|(file, text)| {
            match text {
                Some(text) => ledger::write_atomic(file, text),
                None if file.exists() => std::fs::remove_file(file),
                None => Ok(()),
            }
            .map_err(|e| format!("{}: {e}", file.display()))
        });
        // Every file, even after an error.
        let errors: Vec<String> = restored.filter_map(Result::err).collect();
        match errors[..] {
            [] => Ok(()),
            _ => Err(errors.join("; ")),
        }
    }
}

/// The one way to change accounts and their opening balances: all of it is written, or nothing.
/// Each of `opens` replaces the `open` of its account, or is added. Each of `openings` replaces
/// the account's opening balance, wherever it is, and a zero one only removes it.
pub fn write(
    main: &Path,
    l: &Ledger,
    opens: &[Open],
    openings: &[Balance],
) -> Result<Undo, String> {
    let is_zero = |b: &Balance| b.amount.number.is_zero();
    let openings: Vec<&Balance> = openings
        .iter()
        .filter(|new| match l.opening(&new.account) {
            Some(old) => old.amount.as_ref() != Some(&new.amount) || old.date != new.date,
            None => !is_zero(new),
        })
        .collect();
    let old: Vec<&Opening> = openings
        .iter()
        .filter_map(|b| l.opening(&b.account))
        .collect();
    if let Some(problem) = old.iter().find_map(|o| o.problem.clone()) {
        return Err(problem);
    }
    let added: Vec<&Balance> = openings.iter().copied().filter(|b| !is_zero(b)).collect();

    let opened = |account: &str| l.opens.iter().find(|o| o.account == account);
    // The other side of the opening balances must be open too.
    let equity = added.iter().map(|b| b.date).min().and_then(|date| {
        let known = opens.iter().find(|o| o.account == OPENING_BALANCES);
        match known.or(opened(OPENING_BALANCES)) {
            Some(open) => (open.date > date).then(|| Open {
                date,
                ..open.clone()
            }),
            None => Some(Open {
                date,
                account: OPENING_BALANCES.into(),
                currencies: vec![],
                meta: Default::default(),
            }),
        }
    });
    let opens: Vec<&Open> = opens
        .iter()
        .filter(|o| equity.as_ref().is_none_or(|e| e.account != o.account))
        .chain(&equity)
        .filter(|o| opened(&o.account) != Some(*o))
        .collect();
    if opens.is_empty() && openings.is_empty() {
        return Ok(Undo(vec![]));
    }

    let dir = main.parent().unwrap_or(Path::new("."));
    let dir = dir.canonicalize().unwrap_or(dir.to_path_buf());
    let accounts = dir.join("accounts.beancount");
    let read = |file: &Path| match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    };
    let without_old = |file: &Path, text: &str| {
        let mut lines: Vec<usize> = old
            .iter()
            .filter(|o| o.place.0 == file)
            .map(|o| o.place.1)
            .collect();
        // From the end, so the lines before keep their number.
        lines.sort_by(|a, b| b.cmp(a));
        lines
            .into_iter()
            .fold(text.to_string(), |text, line| without_entry(&text, line))
    };

    // `accounts.beancount` last: stopped in between, an opening balance is missing, which the
    // import notices, and not there twice.
    let journals: BTreeSet<&PathBuf> = old
        .iter()
        .map(|o| &o.place.0)
        .filter(|file| **file != accounts)
        .collect();
    let mut changes: Vec<(PathBuf, Option<String>, String)> = vec![];
    for file in journals {
        let before = read(file)?;
        let after = without_old(file, before.as_deref().unwrap_or(""));
        changes.push((file.clone(), before, after));
    }
    let before = read(&accounts)?;
    let mut text = without_old(&accounts, before.as_deref().unwrap_or(""));
    for open in &opens {
        text = match opened(&open.account) {
            Some(old) => {
                let range = open_block(&text, &open.account)?;
                let merged = merge(&text[range.clone()], old, open);
                replaced(&text, range, &merged)
            }
            None => appended(&text, &open.to_beancount()),
        };
    }
    for opening in added {
        let range = open_block(&text, &opening.account)?;
        let entry = opening_transaction(opening.date, opening.clone()).to_beancount();
        text = with_entry_at(&text, range.end, &entry);
    }
    changes.push((accounts, before, text));

    let undo = Undo(
        changes
            .iter()
            .map(|(file, before, _)| (file.clone(), before.clone()))
            .collect(),
    );
    let undone = |why: String| match undo.restore() {
        Ok(()) => Err(format!("{why}; nothing was changed")),
        Err(e) => Err(format!("{why}; undoing the change failed: {e}")),
    };
    for (file, _, text) in &changes {
        if let Err(e) = ledger::write_atomic(file, text) {
            return undone(format!("{}: {e}", file.display()));
        }
    }
    // Safety net: the parser must read back exactly this change.
    let now = ledger::load(main);
    let are_open = opens
        .iter()
        .all(|open| now.opens.iter().find(|o| o.account == open.account) == Some(open));
    let are_set = openings.iter().all(|new| match now.opening(&new.account) {
        Some(o) => {
            o.problem.is_none() && o.date == new.date && o.amount.as_ref() == Some(&new.amount)
        }
        None => is_zero(new),
    });
    let kept = now.txns.len() + old.len()
        == l.txns.len() + openings.iter().filter(|b| !is_zero(b)).count();
    if !(are_open && are_set && kept) {
        return undone("the edit didn't read back as saved".into());
    }
    Ok(undo)
}

/// The lines of the `open` of `account`.
fn open_block(text: &str, account: &str) -> Result<Range<usize>, String> {
    ledger::blocks(text)
        .into_iter()
        .find(|r| {
            let w: Vec<&str> = ledger::strip_comment(&text[r.clone()])
                .split_whitespace()
                .take(3)
                .collect();
            w.get(1..) == Some(&["open", account][..])
        })
        .ok_or(format!("{account} changed on disk; reload the project"))
}

fn replaced(text: &str, range: Range<usize>, by: &str) -> String {
    [&text[..range.start], by, &text[range.end..]].concat()
}

/// `text` with `entry` at its end, after a blank line, as `ledger::append` does.
fn appended(text: &str, entry: &str) -> String {
    let separator = match text {
        "" => "",
        _ if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    [text, separator, entry].concat()
}

/// `text` with `entry` at the byte `at`, between blank lines.
fn with_entry_at(text: &str, at: usize, entry: &str) -> String {
    let (head, tail) = text.split_at(at);
    let is_apart = tail.lines().next().is_none_or(|l| l.trim().is_empty());
    let entry = [
        if head.ends_with('\n') { "\n" } else { "\n\n" },
        entry,
        if is_apart { "" } else { "\n" },
    ]
    .concat();
    let entry = match text.contains("\r\n") {
        true => entry.replace('\n', "\r\n"),
        false => entry,
    };
    [head, &entry, tail].concat()
}

/// `text` without the entry that starts at `line`, nor the blank line that kept it apart.
fn without_entry(text: &str, line: usize) -> String {
    let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let blocks = ledger::blocks(text);
    let Some(index) = blocks.iter().position(|r| r.start == start) else {
        return text.to_string();
    };
    let is_blank = |r: &Range<usize>| text[r.clone()].trim().is_empty();
    let entry = &blocks[index];
    let before = index.checked_sub(1).map(|i| &blocks[i]);
    let after = blocks.get(index + 1);
    let range = match (before, after) {
        (Some(before), None) if is_blank(before) => before.start..entry.end,
        (_, Some(after)) if before.is_none_or(is_blank) && is_blank(after) => {
            entry.start..after.end
        }
        _ => entry.clone(),
    };
    replaced(text, range, "")
}

/// The new date and currencies must still cover the account's postings and balances, except the
/// transaction at `replaced`.
fn check_usage(
    l: &Ledger,
    open: &Open,
    currencies: bool,
    replaced: Option<&Place>,
) -> Result<(), String> {
    let a = &open.account;
    let txns = l.txns.iter().zip(&l.txn_places);
    let kept = txns.filter(|(_, place)| replaced != Some(*place));
    let postings = kept.flat_map(|(t, _)| {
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
        update(
            &main,
            &before,
            &open("2025-01-01", &["CAD", "USD"], &[]),
            None,
        )
        .unwrap();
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
        update(&main, &before, &described, None).unwrap();
        assert!(
            update(
                &main,
                &described,
                &open("2026-01-01", &["USD"], &[("description", "d")]),
                None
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
        update(&main, &before, &after, None).unwrap();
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
        let err = |after: Open| update(&main, &before, &after, None).unwrap_err();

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
            update(&main, &stale, &before, None).unwrap_err(),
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
        update(&main, &opened, &after, None).unwrap();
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

    fn cents(date: &str, cents: i64) -> Balance {
        Balance {
            date: date.parse().unwrap(),
            account: "Assets:Bank".into(),
            amount: crate::model::Amount::new(rust_decimal::Decimal::new(cents, 2), "CAD"),
        }
    }

    const OPENS: &str = "; accounts\n2026-01-01 open Assets:Bank  CAD ; main\n  importer: \"wise\"\n2026-02-01 open Equity:Opening-Balances\n";
    /// Its opening balance, between two other entries.
    const JOURNAL: &str = "; January\n2026-01-01 * \"Starting balance\"\n  Assets:Bank  5 CAD\n  Equity:Opening-Balances  -5 CAD\n\n2026-01-03 * \"Shop\"\n  Assets:Bank  -1 CAD\n  Equity:Other\n";

    fn books(accounts: &str, journal: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let main = project(dir.path());
        std::fs::write(dir.path().join("accounts.beancount"), accounts).unwrap();
        std::fs::write(dir.path().join("journal.beancount"), journal).unwrap();
        (dir, main)
    }

    fn texts(dir: &Path) -> [String; 2] {
        ["accounts.beancount", "journal.beancount"]
            .map(|name| std::fs::read_to_string(dir.join(name)).unwrap())
    }

    #[test]
    fn an_opening_balance_is_set_changed_and_removed() {
        for nl in ["\n", "\r\n"] {
            let opens = OPENS.replace("2026-02-01", "2026-01-01").replace('\n', nl);
            let (dir, main) = books(&opens, "");
            let set = |opening| {
                write(&main, &ledger::load(&main), &[], &[opening]).unwrap();
                texts(dir.path())[0].replace(nl, "\n")
            };
            let text = |number: &str, date: &str| {
                format!(
                    "; accounts\n2026-01-01 open Assets:Bank  CAD ; main\n  importer: \"wise\"\n\n{date} * \"Starting balance\"\n  Assets:Bank  {number} CAD\n  Equity:Opening-Balances  -{number} CAD\n\n2026-01-01 open Equity:Opening-Balances\n"
                )
            };
            assert_eq!(set(cents("2026-01-01", 1_250)), text("12.5", "2026-01-01"));
            assert_eq!(set(cents("2026-01-02", 700)), text("7", "2026-01-02"));
            // Only the blank line that set it apart from the next `open` stays.
            let removed = set(cents("2026-01-02", 0));
            assert_eq!(removed.replace("\n\n", "\n"), opens.replace(nl, "\n"));
            assert_eq!(set(cents("2026-01-02", 0)), removed);
            assert!(ledger::load(&main).openings.is_empty());
        }
    }

    #[test]
    fn an_opening_balance_leaves_its_journal_when_it_changes() {
        let (dir, main) = books(OPENS, JOURNAL);
        let set = |opening| write(&main, &ledger::load(&main), &[], &[opening]).map(|_| ());
        set(cents("2026-01-01", 500)).unwrap();
        assert_eq!(texts(dir.path()), [OPENS, JOURNAL], "unchanged");
        set(cents("2026-01-01", 600)).unwrap();
        let [accounts, journal] = texts(dir.path());
        assert!(accounts.contains("  Assets:Bank  6 CAD\n"));
        // It opens as early as needed.
        assert!(accounts.contains("2026-01-01 open Equity:Opening-Balances\n"));
        assert_eq!(
            journal,
            "; January\n\n2026-01-03 * \"Shop\"\n  Assets:Bank  -1 CAD\n  Equity:Other\n"
        );
    }

    #[test]
    fn a_failed_change_puts_every_file_back() {
        let (dir, main) = books(OPENS, JOURNAL);
        // A folder where the temp file goes: the journal is written, then not the accounts.
        std::fs::create_dir(dir.path().join("accounts.beancount.tmp")).unwrap();
        let ledger = ledger::load(&main);
        let error = write(&main, &ledger, &[], &[cents("2026-01-01", 600)]);
        assert!(error.is_err());
        assert_eq!(texts(dir.path()), [OPENS, JOURNAL]);
    }

    #[test]
    fn opening_balances_written_by_hand_are_not_edited() {
        let twice = format!("{JOURNAL}\n{}", JOURNAL.replace("01-01", "01-02"));
        let with_cost = JOURNAL.replace("5 CAD", "5 VTI {1 CAD}");
        let three = JOURNAL.replace("-5 CAD", "-4 CAD\n  Assets:Cash  -1 CAD");
        for journal in [twice, with_cost, three] {
            let (dir, main) = books(OPENS, &journal);
            let ledger = ledger::load(&main);
            let error = write(&main, &ledger, &[], &[cents("2026-01-01", 0)]);
            assert_eq!(
                error.err().unwrap(),
                "The opening balance of January 1, 2026 was written by hand. Change it in journal.beancount."
            );
            assert_eq!(texts(dir.path())[1], journal);
        }
    }

    #[test]
    fn an_account_and_its_opening_balance_are_saved_together() {
        let (dir, main) = books(OPENS, JOURNAL);
        let before = open("2026-01-01", &["CAD"], &[("importer", "wise")]);
        let mut after = before.clone();
        after.meta.insert("description".into(), "d".into());
        // Before the account opens, or in another currency: nothing is written.
        let mut dollars = cents("2026-01-01", 100);
        dollars.amount.currency = "USD".into();
        for opening in [cents("2025-12-31", 100), dollars] {
            assert!(update(&main, &before, &after, Some(&opening)).is_err());
            assert_eq!(texts(dir.path()), [OPENS, JOURNAL]);
        }
        update(&main, &before, &after, Some(&cents("2026-01-01", 100))).unwrap();
        let ledger = ledger::load(&main);
        assert_eq!(ledger.opens[0], after);
        let opening = ledger.opening("Assets:Bank").unwrap();
        assert_eq!(opening.amount, Some(cents("2026-01-01", 100).amount));
        // Without its opening balance, it can open later.
        let later = Open {
            date: "2026-01-03".parse().unwrap(),
            ..after.clone()
        };
        update(&main, &after, &later, Some(&cents("2026-01-01", 0))).unwrap();
        assert!(ledger::load(&main).openings.is_empty());
    }
}
