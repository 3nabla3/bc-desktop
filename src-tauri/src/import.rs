//! Import flow: prepare (identify, extract, dedup) and commit (journals,
//! includes, archived copies).

use crate::importers::Extracted;
use crate::ledger::Ledger;
use crate::model::{Amount, Balance, Open, Posting, Price, Txn};
use crate::{importers, ledger, pdf, project};
use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One recognized source file. Sent to the review table and back to commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportFile {
    pub path: String,
    pub account: String,
    pub importer: String,
    /// New rows only (duplicates removed).
    pub txns: Vec<Txn>,
    /// Rows hidden because the ledger already has them.
    #[serde(default)]
    pub duplicates: usize,
    /// Per txn: true when a counter-account is still to be picked (output only).
    #[serde(default)]
    pub needs_account: Vec<bool>,
    pub balances: Vec<Balance>,
    #[serde(default)]
    pub prices: Vec<Price>,
    pub latest: NaiveDate,
}

#[derive(Debug, Serialize)]
pub struct Prepared {
    pub files: Vec<ImportFile>,
    pub unrecognized: Vec<String>,
    pub errors: Vec<String>,
    /// Open account names, for the category dropdown.
    pub accounts: Vec<String>,
    pub checklist: Vec<ChecklistItem>,
}

/// An account whose file is expected every month.
#[derive(Debug, Serialize)]
pub struct ChecklistItem {
    pub account: String,
    pub importer: String,
    /// Files that can be imported.
    pub files: usize,
    /// Why the month can't be imported yet.
    pub problems: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Committed {
    /// The ledger re-parsed after the write; its errors included.
    pub ledger: Ledger,
    pub notes: Vec<String>,
}

const UNCATEGORIZED: &str = "Expenses:Uncategorized";
/// The importer whose transactions replace the bank's row for the deposit.
const PAY_STUBS: &str = "adp-paystub";

type Key = (String, NaiveDate, Decimal, String);

fn key(p: &Posting, date: NaiveDate) -> Option<Key> {
    let a = p.amount.as_ref()?;
    Some((
        p.account.clone(),
        date,
        a.number.normalize(),
        a.currency.clone(),
    ))
}

/// The key of posting `p` of `t`. An elided leg has its inferred amount, so a
/// transfer whose other side was picked in the review table dedups that side's
/// statement.
fn posting_key(t: &Txn, p: &Posting) -> Option<Key> {
    key(p, t.date).or_else(|| key(&inferred(t, p)?, t.date))
}

/// How many postings with each (account, date, amount) the ledger has.
fn counts(txns: &[Txn]) -> HashMap<Key, usize> {
    let mut c = HashMap::new();
    for t in txns {
        for p in &t.postings {
            if let Some(k) = posting_key(t, p) {
                *c.entry(k).or_default() += 1;
            }
        }
    }
    c
}

/// The amount beancount infers for elided posting `p`, in the simple case:
/// the only elided leg, every other leg in one currency without cost or price.
pub(crate) fn inferred(t: &Txn, p: &Posting) -> Option<Posting> {
    let others: Vec<&Amount> = t
        .postings
        .iter()
        .filter(|o| !std::ptr::eq(*o, p))
        .map(|o| {
            o.amount
                .as_ref()
                .filter(|_| o.cost.is_none() && o.price.is_none())
        })
        .collect::<Option<_>>()?;
    let currency = &others.first()?.currency;
    if others.iter().any(|a| &a.currency != currency) {
        return None;
    }
    let sum: Decimal = others.iter().map(|a| a.number).sum();
    Some(Posting::new(&p.account, Some(Amount::new(-sum, currency))))
}

/// Multiset dedup on `postings[0]`: for each key, the first n rows (file
/// order) are taken as the n already in `seen`; the rest are new. Kept rows
/// are then added to `seen`, so overlapping files in one drop import once.
fn dedup(seen: &mut HashMap<Key, usize>, new: Vec<Txn>) -> (Vec<Txn>, usize) {
    let mut left = seen.clone();
    let mut hidden = 0;
    let mut kept = vec![];
    for t in new {
        let k = t.postings.first().and_then(|p| key(p, t.date));
        match k.and_then(|k| left.get_mut(&k)).filter(|n| **n > 0) {
            Some(n) => {
                *n -= 1;
                hidden += 1;
            }
            None => kept.push(t),
        }
    }
    for k in kept.iter().filter_map(|t| key(t.postings.first()?, t.date)) {
        *seen.entry(k).or_default() += 1;
    }
    (kept, hidden)
}

/// Appends the `.csv` and `.pdf` files under `dir` to `out`, subfolders
/// included, in name order. Symlinks (no loops) and anything under `skip` are
/// left out.
fn statement_files(dir: &Path, skip: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();
    for p in entries {
        let meta = std::fs::symlink_metadata(&p)?;
        if meta.is_symlink() || p.starts_with(skip) {
            continue;
        }
        if meta.is_dir() {
            statement_files(&p, skip, out)?;
        } else if p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("pdf"))
        {
            out.push(p);
        }
    }
    Ok(())
}

/// What importers read: the text of a PDF, or the file itself.
fn read_statement(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.starts_with(b"%PDF-") {
        pdf::text(&bytes)
    } else {
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}

/// Refuses a file with rows outside `month` (`YYYY-MM`): without them its
/// closing balance would be wrong.
fn check_month(ex: &Extracted, month: &str) -> Result<(), String> {
    let others: BTreeSet<String> = ex
        .txns
        .iter()
        .map(|t| t.date)
        .chain([ex.latest])
        .map(|d| d.format("%Y-%m").to_string())
        .filter(|m| m != month)
        .collect();
    if others.is_empty() {
        return Ok(());
    }
    let others = others.into_iter().collect::<Vec<_>>().join(", ");
    Err(format!("has rows from {others}: export {month} only"))
}

/// How many of `txns` have each dedup key.
fn deposit_counts<'a>(txns: impl Iterator<Item = &'a Txn>) -> BTreeMap<Key, usize> {
    let mut found = BTreeMap::new();
    for k in txns.filter_map(|t| key(t.postings.first()?, t.date)) {
        *found.entry(k).or_default() += 1;
    }
    found
}

/// Why the pay stubs of the salary account `open` can't be imported with the
/// other files: a deposit without its stub or the reverse, or a deposit that
/// an older import wrote without its split.
fn stub_problems(
    open: &Open,
    files: &[(String, Extracted)],
    ledger: &Ledger,
) -> Result<Vec<String>, String> {
    let deposit_account = importers::field(open, "deposit-account")?;
    let payee = importers::field(open, "bank-payee")?.to_lowercase();
    let taxes = importers::field(open, "taxes")?;
    let of = |account: &str| -> Vec<&Extracted> {
        files
            .iter()
            .map(|(_, ex)| ex)
            .filter(|ex| ex.account == account)
            .collect()
    };
    let stubs = deposit_counts(of(&open.account).into_iter().flat_map(|ex| &ex.txns));

    let is_salary = |t: &&Txn| {
        let is_payee = |p: &String| p.trim().to_lowercase() == payee;
        let amount = t.postings.first().and_then(|p| p.amount.as_ref());
        t.payee.as_ref().is_some_and(is_payee) && amount.is_some_and(|a| a.number > Decimal::ZERO)
    };
    let banks = of(deposit_account);
    // Overlapping files repeat the same deposits: the most any one file has.
    let mut deposits: BTreeMap<Key, usize> = BTreeMap::new();
    for bank in &banks {
        for (k, n) in deposit_counts(bank.txns.iter().filter(is_salary)) {
            let most = deposits.entry(k).or_default();
            *most = n.max(*most);
        }
    }
    // Every key of `left`, as often as `right` lacks it.
    let unmatched = |left: &BTreeMap<Key, usize>, right: &BTreeMap<Key, usize>| -> Vec<Key> {
        left.iter()
            .flat_map(|(k, n)| {
                let missing = n.saturating_sub(right.get(k).copied().unwrap_or(0));
                std::iter::repeat_n(k.clone(), missing)
            })
            .collect()
    };
    let describe = |(_, date, number, currency): &Key, what: &str, problem: &str| {
        let amount = Amount::new(*number, currency);
        (*date, format!("{date}: {what} of {amount} {problem}"))
    };
    let without_stub = unmatched(&deposits, &stubs);
    let without_deposit = match banks[..] {
        [] => vec![],
        _ => unmatched(&stubs, &deposits),
    };
    let unsplit = stubs.keys().filter(|stub| {
        ledger.txns.iter().any(|t| {
            t.postings
                .iter()
                .any(|p| posting_key(t, p).as_ref() == Some(*stub))
                && t.postings.iter().all(|p| p.account != taxes)
        })
    });
    let mut problems: Vec<(NaiveDate, String)> = without_stub
        .iter()
        .map(|k| describe(k, "deposit", "has no pay stub"))
        .chain(
            without_deposit
                .iter()
                .map(|k| describe(k, "pay stub", "has no bank deposit")),
        )
        .chain(unsplit.map(|k| {
            describe(
                k,
                "deposit",
                "is already in the ledger without its split: delete that transaction, then drop the files again",
            )
        }))
        .collect();
    problems.sort();
    Ok(problems.into_iter().map(|(_, text)| text).collect())
}

/// Dropped or picked paths, to import for `month` (`YYYY-MM`). A folder is
/// expanded to its statement files outside the documents folder (archived
/// copies); a file given by itself is always kept. Each file appears once, at
/// its first position.
#[tauri::command]
pub fn prepare_import(
    project: String,
    month: String,
    paths: Vec<String>,
) -> Result<Prepared, String> {
    let month_end = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
        .ok()
        .and_then(|first| first.checked_add_months(Months::new(1)))
        .ok_or(format!("bad month {month}"))?;
    let project = project::load(Path::new(&project))?;
    let main = project.ledger_path();
    let ledger = ledger::load(&main);
    let mut unrecognized = vec![];
    let mut errors = vec![];
    let docs = docs_dir(&main, &ledger);
    let docs = std::fs::canonicalize(&docs).unwrap_or(docs);
    let mut paths_found = vec![];
    for path in paths {
        let p = PathBuf::from(&path);
        if !p.is_dir() {
            paths_found.push(p);
            continue;
        }
        // Canonical, so its entries compare with the canonical `docs`.
        let found = std::fs::canonicalize(&p)
            .and_then(|dir| statement_files(&dir, &docs, &mut paths_found));
        if let Err(e) = found {
            errors.push(format!("{path}: {e}"));
        }
    }
    let mut given = HashSet::new();
    paths_found.retain(|p| given.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));

    let mut files: Vec<(String, Extracted)> = vec![];
    // (account, message)
    let mut problems: Vec<(String, String)> = vec![];
    for path in paths_found {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let content = read_statement(&path);
        let path = path.to_string_lossy().into_owned();
        let content = match content {
            Ok(c) => c,
            Err(e) => {
                errors.push(format!("{path}: {e}"));
                continue;
            }
        };
        let Some(open) = importers::identify(&name, &content, &ledger.opens) else {
            unrecognized.push(path);
            continue;
        };
        let extracted = importers::extract(&name, &content, open, &ledger.opens)
            .and_then(|ex| check_month(&ex, &month).map(|()| ex));
        match extracted {
            Ok(ex) => files.push((path, ex)),
            Err(e) => problems.push((open.account.clone(), format!("{name}: {e}"))),
        }
    }
    let with_importer = || {
        ledger
            .opens
            .iter()
            .filter_map(|o| Some((o, o.meta.get("importer")?)))
    };
    for (open, _) in with_importer().filter(|(_, importer)| *importer == PAY_STUBS) {
        // A missing field is a problem too: the deposits can't be checked without it.
        let found = stub_problems(open, &files, &ledger).unwrap_or_else(|e| vec![e]);
        problems.extend(found.into_iter().map(|p| (open.account.clone(), p)));
    }

    let checklist = with_importer()
        .map(|(open, importer)| {
            let item = ChecklistItem {
                account: open.account.clone(),
                importer: importer.clone(),
                files: files
                    .iter()
                    .filter(|(_, ex)| ex.account == open.account)
                    .count(),
                problems: problems
                    .iter()
                    .filter(|(account, _)| *account == open.account)
                    .map(|(_, message)| message.clone())
                    .collect(),
            };
            (open.date < month_end, item)
        })
        .filter(|(opened, item)| *opened || item.files > 0 || !item.problems.is_empty())
        .map(|(_, item)| item)
        .collect();
    Ok(Prepared {
        files: without_duplicates(files, &ledger),
        unrecognized,
        errors,
        accounts: ledger.opens.iter().map(|o| o.account.clone()).collect(),
        checklist,
    })
}

/// The files in the same order, with only what the ledger and the files before
/// them don't have. Pay stubs go first: they hide the bank's row for the
/// deposit, which has no split.
fn without_duplicates(files: Vec<(String, Extracted)>, ledger: &Ledger) -> Vec<ImportFile> {
    let mut seen = counts(&ledger.txns);
    let mut balances = ledger.balances.clone();
    let mut prices: HashSet<(NaiveDate, String)> = ledger
        .prices
        .iter()
        .map(|p| (p.date, p.currency.clone()))
        .collect();
    // Stubs never overlap: two alike are two pays, so they only use up the
    // ledger's rows. `stub_problems` reports a stub dropped twice.
    let mut left_for_stubs = seen.clone();
    let mut ordered: Vec<_> = files.into_iter().enumerate().collect();
    ordered.sort_by_key(|(_, (_, ex))| ex.importer != PAY_STUBS);
    let mut out: Vec<(usize, ImportFile)> = ordered
        .into_iter()
        .map(|(position, (path, ex))| {
            let (txns, duplicates) = if ex.importer == PAY_STUBS {
                let (kept, hidden): (Vec<Txn>, Vec<Txn>) = ex.txns.into_iter().partition(|t| {
                    let k = t.postings.first().and_then(|p| key(p, t.date));
                    match k.and_then(|k| left_for_stubs.get_mut(&k)) {
                        Some(n) if *n > 0 => {
                            *n -= 1;
                            false
                        }
                        _ => true,
                    }
                });
                for (k, n) in deposit_counts(kept.iter()) {
                    *seen.entry(k).or_default() += n;
                }
                (kept, hidden.len())
            } else {
                dedup(&mut seen, ex.txns)
            };
            let file = ImportFile {
                path,
                account: ex.account,
                importer: ex.importer,
                needs_account: txns.iter().map(|t| !t.is_balanced()).collect(),
                txns,
                duplicates,
                balances: ex
                    .balances
                    .into_iter()
                    .filter(|b| {
                        let new = !balances.contains(b);
                        balances.push(b.clone());
                        new
                    })
                    .collect(),
                prices: ex
                    .prices
                    .into_iter()
                    .filter(|p| prices.insert((p.date, p.currency.clone())))
                    .collect(),
                latest: ex.latest,
            };
            (position, file)
        })
        .collect();
    out.sort_by_key(|(position, _)| *position);
    out.into_iter().map(|(_, file)| file).collect()
}

#[tauri::command]
pub fn commit_import(project: String, files: Vec<ImportFile>) -> Result<Committed, String> {
    let project = project::load(Path::new(&project))?;
    let main = project.ledger_path();
    let ledger = ledger::load(&main);
    crate::accounts::writable(&ledger)?;
    let notes = commit(&main, &ledger, &files).map_err(|e| e.to_string())?;
    Ok(Committed {
        ledger: ledger::load(&main),
        notes,
    })
}

fn commit(main: &Path, ledger: &Ledger, files: &[ImportFile]) -> std::io::Result<Vec<String>> {
    let mut notes = vec![];
    // Archive first: a failure here leaves the journals untouched, and a
    // retry skips the copies already made.
    let docs = docs_dir(main, ledger);
    for f in files {
        let dest = archive_path(&docs, f);
        // Never overwrite: a re-dropped file is already archived.
        if dest.exists() {
            notes.push(format!("already archived, skipped: {}", dest.display()));
            continue;
        }
        std::fs::create_dir_all(dest.parent().unwrap_or(&docs))?;
        std::fs::copy(&f.path, &dest)?;
        notes.push(format!("archived: {}", dest.display()));
    }

    // Open the accounts the importers post to that the ledger lacks (e.g. a
    // newly bought security), dated by their first use.
    let mut missing: BTreeMap<&str, Open> = BTreeMap::new();
    for t in files.iter().flat_map(|f| &f.txns) {
        for p in &t.postings {
            if ledger.opens.iter().any(|o| o.account == p.account) {
                continue;
            }
            let o = missing.entry(&p.account).or_insert_with(|| Open {
                date: t.date,
                account: p.account.clone(),
                currencies: p.amount.iter().map(|a| a.currency.clone()).collect(),
                meta: BTreeMap::new(),
            });
            o.date = o.date.min(t.date);
        }
    }
    if !missing.is_empty() {
        let text: String = missing.values().map(Open::to_beancount).collect();
        ledger::append(&ledger_dir(main).join("accounts.beancount"), &text)?;
        notes.extend(missing.keys().map(|a| format!("opened {a}")));
    }

    let mut entries = vec![];
    for f in files {
        for t in &f.txns {
            let mut t = t.clone();
            if !t.is_balanced() {
                t.postings.push(Posting::new(UNCATEGORIZED, None));
                t.flag = '!';
            }
            entries.push((t.date, t.to_beancount()));
        }
        entries.extend(f.balances.iter().map(|b| (b.date, b.to_beancount())));
        entries.extend(f.prices.iter().map(|p| (p.date, p.to_beancount())));
        let prices = match f.prices.len() {
            0 => String::new(),
            n => format!(", {n} prices"),
        };
        notes.push(format!(
            "{}: {} transactions, {} balances{prices}",
            f.account,
            f.txns.len(),
            f.balances.len()
        ));
    }
    write_journals(main, entries)?;
    Ok(notes)
}

fn ledger_dir(main: &Path) -> &Path {
    main.parent().unwrap_or(Path::new("."))
}

fn docs_dir(main: &Path, ledger: &Ledger) -> PathBuf {
    ledger_dir(main).join(ledger.documents.as_deref().unwrap_or("documents"))
}

/// Append entries to `journals/YYYY/YYYY-MM.beancount` (next to the main
/// ledger), sorted by date, one append per month. A new month file gets its
/// `include` appended to the main ledger unless it already has it (checked
/// on the text, so a month file whose include failed gets it next time).
fn write_journals(main: &Path, mut entries: Vec<(NaiveDate, String)>) -> std::io::Result<()> {
    entries.sort_by_key(|e| e.0);
    let mut months: BTreeMap<String, String> = BTreeMap::new();
    for (d, text) in entries {
        let body = months
            .entry(format!(
                "journals/{}/{}.beancount",
                d.year(),
                d.format("%Y-%m")
            ))
            .or_default();
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(&text);
    }
    for (rel, body) in months {
        ledger::append(&ledger_dir(main).join(&rel), &body)?;
        let include = format!("include \"{rel}\"");
        if !std::fs::read_to_string(main)?
            .lines()
            .any(|l| l.trim() == include)
        {
            ledger::append(main, &format!("{include}\n"))?;
        }
    }
    Ok(())
}

/// `<docs>/<Account/Path>/<latest>.<importer>.<original name>`.
fn archive_path(docs: &Path, f: &ImportFile) -> PathBuf {
    let name = Path::new(&f.path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    docs.join(f.account.replace(':', "/"))
        .join(format!("{}.{}.{}", f.latest, f.importer, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn txn(date: NaiveDate, num: i64, scale: u32) -> Txn {
        Txn {
            date,
            flag: '*',
            payee: None,
            narration: format!("row {num}"),
            meta: Default::default(),
            postings: vec![Posting::new(
                "Assets:Bank",
                Some(Amount::new(Decimal::new(num, scale), "CAD")),
            )],
        }
    }

    #[test]
    fn import_dedup_same_rows_is_empty() {
        let rows = vec![
            txn(d(1, 1), -500, 2),
            txn(d(1, 1), -500, 2),
            txn(d(1, 2), 100, 0),
        ];
        let mut seen = counts(&rows);
        let (kept, hidden) = dedup(&mut seen, rows.clone());
        assert!(kept.is_empty());
        assert_eq!(hidden, 3);
    }

    #[test]
    fn import_dedup_overlap_keeps_only_extra() {
        // Ledger has one -5.00 on Jan 1 (written as -5.0, and narration differs).
        let mut existing = txn(d(1, 1), -50, 1);
        existing.narration = "edited by hand".into();
        let mut seen = counts(&[existing]);
        let new = vec![
            txn(d(1, 1), -500, 2),
            txn(d(1, 1), -500, 2),
            txn(d(1, 3), 700, 2),
        ];
        let (kept, hidden) = dedup(&mut seen, new.clone());
        assert_eq!(hidden, 1);
        assert_eq!(kept, vec![new[1].clone(), new[2].clone()]);
        // A second overlapping file in the same drop adds nothing.
        let (kept, hidden) = dedup(&mut seen, new);
        assert!(kept.is_empty());
        assert_eq!(hidden, 3);
    }

    fn file(path: &Path, txns: Vec<Txn>) -> ImportFile {
        ImportFile {
            path: path.to_string_lossy().into(),
            account: "Assets:Bank".into(),
            importer: "scotia-chequing".into(),
            txns,
            duplicates: 0,
            needs_account: vec![],
            balances: vec![Balance {
                date: d(2, 11),
                account: "Assets:Bank".into(),
                amount: Amount::new(Decimal::new(1234, 2), "CAD"),
            }],
            prices: vec![],
            latest: d(2, 10),
        }
    }

    #[test]
    fn import_commit_writes_journals_includes_and_archive() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("ledger.beancount");
        std::fs::write(&main, "option \"title\" \"T\"\n").unwrap();
        let src = dir.path().join("in.csv");
        std::fs::write(&src, "a,b\n").unwrap();

        let mut categorized = txn(d(2, 10), 300, 2);
        categorized
            .postings
            .push(Posting::new("Income:Salary", None));
        let mut f = file(&src, vec![categorized, txn(d(1, 5), -500, 2)]);
        f.prices = vec![Price {
            date: d(2, 28),
            currency: "FUND".into(),
            amount: Amount::new(Decimal::new(14, 0), "CAD"),
        }];
        let opened = |accounts: &[&str]| Ledger {
            opens: accounts
                .iter()
                .map(|a| Open {
                    date: d(1, 1),
                    account: a.to_string(),
                    currencies: vec![],
                    meta: BTreeMap::new(),
                })
                .collect(),
            ..Ledger::default()
        };
        let known = opened(&["Assets:Bank", "Income:Salary"]);
        commit(&main, &known, std::slice::from_ref(&f)).unwrap();
        assert!(!dir.path().join("accounts.beancount").exists());

        let jan =
            std::fs::read_to_string(dir.path().join("journals/2026/2026-01.beancount")).unwrap();
        assert_eq!(
            jan,
            "2026-01-05 ! \"row -500\"\n  Assets:Bank  -5 CAD\n  Expenses:Uncategorized\n"
        );
        let feb =
            std::fs::read_to_string(dir.path().join("journals/2026/2026-02.beancount")).unwrap();
        assert!(
            feb.starts_with("2026-02-10 * \"row 300\"\n  Assets:Bank  3 CAD\n  Income:Salary\n\n")
        );
        assert!(feb.ends_with(
            "2026-02-11 balance Assets:Bank  12.34 CAD\n\n2026-02-28 price FUND  14 CAD\n"
        ));
        let archived = dir
            .path()
            .join("documents/Assets/Bank/2026-02-10.scotia-chequing.in.csv");
        assert_eq!(archive_path(&dir.path().join("documents"), &f), archived);
        assert!(archived.exists());

        // Second commit: appends to existing month files, no new include, no overwrite.
        std::fs::write(&archived, "kept").unwrap();
        let mut to_new = txn(d(1, 7), 2, 0);
        to_new
            .postings
            .push(Posting::new("Assets:Broker:ABCD", None));
        let notes = commit(
            &main,
            &known,
            &[file(&src, vec![txn(d(1, 6), 1, 0), to_new])],
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("accounts.beancount")).unwrap(),
            "2026-01-07 open Assets:Broker:ABCD\n"
        );
        let jan =
            std::fs::read_to_string(dir.path().join("journals/2026/2026-01.beancount")).unwrap();
        assert!(jan.contains("Expenses:Uncategorized\n\n2026-01-06 ! \"row 1\"\n  Assets:Bank  1 CAD\n  Expenses:Uncategorized\n"));
        let ledger = std::fs::read_to_string(&main).unwrap();
        assert_eq!(
            ledger
                .matches("include \"journals/2026/2026-01.beancount\"")
                .count(),
            1
        );
        assert_eq!(
            ledger
                .matches("include \"journals/2026/2026-02.beancount\"")
                .count(),
            1
        );
        assert_eq!(std::fs::read_to_string(&archived).unwrap(), "kept");
        assert!(notes.iter().any(|n| n.starts_with("already archived")));
    }
    #[test]
    fn import_statement_files_walks_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for f in [
            "b.csv",
            "notes.txt",
            "sub/a.CSV",
            "sub/c.Pdf",
            "documents/old.csv",
        ] {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), "x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("sub/loop")).unwrap();
        let mut out = vec![];
        statement_files(root, &root.join("documents"), &mut out).unwrap();
        assert_eq!(
            out,
            ["b.csv", "sub/a.CSV", "sub/c.Pdf"].map(|f| root.join(f))
        );
    }

    #[test]
    fn import_counts_infer_elided_leg() {
        // A top-up whose funding side was picked in review: Chequing is elided.
        let mut t = txn(d(3, 1), 20000, 2);
        t.postings.push(Posting::new(
            "Expenses:Fees",
            Some(Amount::new(Decimal::new(105, 2), "CAD")),
        ));
        t.postings.push(Posting::new("Assets:Chequing", None));
        let c = counts(&[t]);
        assert_eq!(
            c.get(&(
                "Assets:Chequing".into(),
                d(3, 1),
                Decimal::new(-201050, 3).normalize(),
                "CAD".into()
            )),
            Some(&1)
        );
    }

    #[test]
    fn import_dedup_chequing_fixtures() {
        let open = crate::model::Open {
            date: d(1, 1),
            account: "Assets:Scotia:Chequing".into(),
            currencies: vec!["CAD".into()],
            meta: BTreeMap::from([
                ("importer".into(), "scotia-chequing".into()),
                ("account-last4".into(), "7350".into()),
            ]),
        };
        let fixture = |name: &str| {
            let text = std::fs::read_to_string(format!("tests/fixtures/{name}")).unwrap();
            importers::extract(name, &text, &open, std::slice::from_ref(&open))
                .unwrap()
                .txns
        };
        let base = fixture("scotia-chequing_7350_031426.csv");
        let overlap = fixture("scotia-chequing_7350_032126-overlap.csv");
        // Ledger already holds the base file.
        let mut seen = counts(&base);
        let (kept, hidden) = dedup(&mut seen, base.clone());
        assert_eq!((kept.len(), hidden), (0, base.len()));
        let (kept, hidden) = dedup(&mut seen, overlap);
        assert_eq!((kept.len(), hidden), (2, 4));
    }

    #[test]
    fn import_dedup_visa_fixtures() {
        let open = crate::model::Open {
            date: d(1, 1),
            account: "Liabilities:Scotia:Visa".into(),
            currencies: vec!["CAD".into()],
            meta: BTreeMap::from([
                ("importer".into(), "scotia-visa".into()),
                ("card-last4".into(), "4821".into()),
            ]),
        };
        let fixture = |name: &str| {
            let text = std::fs::read_to_string(format!("tests/fixtures/{name}")).unwrap();
            importers::extract(name, &text, &open, std::slice::from_ref(&open))
                .unwrap()
                .txns
        };
        let mut seen = counts(&fixture("scotia-visa.csv"));
        let (kept, hidden) = dedup(&mut seen, fixture("scotia-visa-overlap.csv"));
        assert_eq!(hidden, 3);
        // The diner was pending (31.00) in the base file, so its posted row is new.
        assert_eq!(
            kept.iter()
                .map(|t| (
                    t.narration.as_str(),
                    t.postings[0].amount.as_ref().unwrap().number
                ))
                .collect::<Vec<_>>(),
            [
                ("harbour pharmacy", Decimal::new(-1280, 2)),
                ("lantern cafe", Decimal::new(-675, 2)),
                ("pending diner", Decimal::new(-3410, 2)),
            ]
        );
    }

    const ACCOUNTS: &str = r#"
2026-01-01 open Assets:Scotia:Chequing  CAD
  importer: "scotia-chequing"
  account-last4: "7350"
2026-01-01 open Liabilities:Scotia:Visa  CAD
  importer: "scotia-visa"
  card-last4: "4821"
2026-01-01 open Assets:Wise:CAD  CAD
  importer: "wise"
  fees: "Expenses:Fees"
2026-01-01 open Assets:WS:TFSA:Cash  CAD
  importer: "wealthsimple"
  account-id: "ZZ1234567CAD"
  dividends: "Income:Dividends"
  stock-lending: "Income:StockLending"
  capital-gains: "Income:CapitalGains"
2026-01-01 open Income:Northwind:Salary  CAD
  importer: "adp-paystub"
  deposit-account: "Assets:Scotia:Chequing"
  bank-payee: "NORTHWIND CORP "
  taxes: "Expenses:Payroll:Taxes"
  other-deductions: "Expenses:Payroll:Other"
  retirement: "Assets:Desjardins:GRSP:Cash"
2026-01-01 open Assets:Desjardins:GRSP  DSF-BR
  importer: "desjardins"
  symbol: "DSF-BR"
  cash: "Assets:Desjardins:GRSP:Cash"
  dpsp: "Assets:Desjardins:DPSP"
  dpsp-income: "Income:Northwind:DPSP"
  fees: "Expenses:Fees"
2026-04-01 open Assets:Later  CAD
  importer: "wise"
"#;
    const SALARY: &str = "Income:Northwind:Salary";
    const STUBS: [&str; 2] = ["Pay Date 2026-03-02.pdf", "Pay Date 2026-03-16.pdf"];
    /// (file, new rows, duplicates) when all are dropped at once.
    const MARCH: [(&str, usize, usize); 9] = [
        ("scotia-chequing_7350_031426.csv", 5, 1),
        ("scotia-chequing_7350_032126-overlap.csv", 1, 5),
        ("Pay Date 2026-03-02.pdf", 1, 0),
        ("Pay Date 2026-03-16.pdf", 1, 0),
        ("desjardins-2026-03.pdf", 2, 0),
        ("scotia-visa.csv", 5, 0),
        ("scotia-visa-overlap.csv", 3, 3),
        ("statement_12345678_CAD_2026-03-01_2026-03-31.csv", 4, 0),
        (
            "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-01.csv",
            5,
            0,
        ),
    ];

    /// A temporary project with an account for each fixture.
    fn march_project() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.beanbook");
        std::fs::write(&file, r#"{"format":1,"ledger":"ledger.beancount"}"#).unwrap();
        std::fs::write(
            dir.path().join("ledger.beancount"),
            "include \"accounts.beancount\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("accounts.beancount"), ACCOUNTS).unwrap();
        (dir, file.to_string_lossy().into())
    }

    fn drop_files<'a>(project: &str, names: impl IntoIterator<Item = &'a str>) -> Prepared {
        let paths = names
            .into_iter()
            .map(|n| format!("tests/fixtures/{n}"))
            .collect();
        prepare_import(project.into(), "2026-03".into(), paths).unwrap()
    }

    /// (file, new rows, duplicates) for each prepared file.
    fn rows(prepared: &Prepared) -> Vec<(&str, usize, usize)> {
        prepared
            .files
            .iter()
            .map(|f| {
                let name = Path::new(&f.path).file_name().unwrap().to_str().unwrap();
                (name, f.txns.len(), f.duplicates)
            })
            .collect()
    }

    fn item<'a>(prepared: &'a Prepared, account: &str) -> &'a ChecklistItem {
        let mut items = prepared.checklist.iter();
        items.find(|c| c.account == account).unwrap()
    }

    #[test]
    fn prepare_march_then_again_after_commit() {
        let (_dir, project) = march_project();
        let prepared = drop_files(&project, MARCH.map(|(name, ..)| name));
        assert_eq!(rows(&prepared), MARCH);
        assert!(prepared.unrecognized.is_empty() && prepared.errors.is_empty());
        // Not the account opened in April.
        assert_eq!(prepared.checklist.len(), 6);
        assert!(
            prepared
                .checklist
                .iter()
                .all(|c| c.files > 0 && c.problems.is_empty()),
            "{:?}",
            prepared.checklist
        );

        // In the other order, stubs still win over the bank's rows.
        let reversed = drop_files(&project, STUBS.into_iter().rev());
        assert_eq!(rows(&reversed), [(STUBS[1], 1, 0), (STUBS[0], 1, 0)]);
        let is_stub = |name: &&str| STUBS.contains(name);
        let names = MARCH.map(|(name, ..)| name);
        let others = names.into_iter().filter(|n| !is_stub(n));
        let stubs_last = drop_files(&project, others.chain(STUBS));
        let sorted = |prepared: &Prepared| {
            let mut found: Vec<_> = rows(prepared)
                .into_iter()
                .map(|(name, new, hidden)| (name.to_string(), new, hidden))
                .collect();
            found.sort();
            found
        };
        assert_eq!(sorted(&stubs_last), sorted(&prepared));

        let ledger = commit_import(project.clone(), prepared.files)
            .unwrap()
            .ledger;
        assert!(ledger.errors.is_empty(), "{:?}", ledger.errors);
        assert_eq!((ledger.txns.len(), ledger.prices.len()), (27, 1));
        let again = drop_files(&project, names);
        assert!(
            again
                .files
                .iter()
                .all(|f| f.txns.is_empty() && f.balances.is_empty() && f.prices.is_empty())
        );
        assert!(again.checklist.iter().all(|c| c.problems.is_empty()));
    }

    #[test]
    fn prepare_writes_a_statement_dropped_twice_once() {
        let (dir, project) = march_project();
        let copy = dir.path().join("copy.pdf");
        std::fs::copy("tests/fixtures/desjardins-2026-03.pdf", &copy).unwrap();
        let paths = vec![
            "tests/fixtures/desjardins-2026-03.pdf".into(),
            copy.to_string_lossy().into(),
        ];
        let files = prepare_import(project, "2026-03".into(), paths)
            .unwrap()
            .files;
        let new = |f: &ImportFile| (f.txns.len(), f.balances.len(), f.prices.len());
        assert_eq!(
            files.iter().map(new).collect::<Vec<_>>(),
            [(2, 3, 1), (0, 0, 0)]
        );
    }

    #[test]
    fn prepare_keeps_two_identical_pays() {
        let (dir, project) = march_project();
        let copy = dir.path().join("bonus.pdf");
        std::fs::copy(format!("tests/fixtures/{}", STUBS[0]), &copy).unwrap();
        let bank = std::fs::read_to_string(format!("tests/fixtures/{}", MARCH[0].0)).unwrap();
        let deposit = bank.lines().last().unwrap().to_string();
        let bank_twice = dir.path().join(MARCH[0].0);
        std::fs::write(&bank_twice, format!("{}\n{deposit}\n", bank.trim_end())).unwrap();
        let prepare = |bank: String| {
            let stub = format!("tests/fixtures/{}", STUBS[0]);
            let paths = vec![stub, copy.to_string_lossy().into(), bank];
            prepare_import(project.clone(), "2026-03".into(), paths).unwrap()
        };
        let twice = || prepare(bank_twice.to_string_lossy().into());
        let prepared = twice();
        assert!(item(&prepared, SALARY).problems.is_empty());
        let new = |p: &Prepared| p.files.iter().map(|f| f.txns.len()).collect::<Vec<_>>();
        assert_eq!(new(&prepared), [1, 1, 5]);
        commit_import(project.clone(), prepared.files).unwrap();
        assert_eq!(new(&twice()), [0, 0, 0]);
        // With one deposit, the second stub is a copy.
        let copied = prepare(format!("tests/fixtures/{}", MARCH[0].0));
        assert_eq!(item(&copied, SALARY).problems.len(), 1);
    }

    #[test]
    fn prepare_matches_deposits_with_stubs() {
        let (_dir, project) = march_project();
        let without_stub = MARCH.map(|(name, ..)| name).into_iter();
        let prepared = drop_files(&project, without_stub.filter(|n| *n != STUBS[1]));
        assert_eq!(
            item(&prepared, SALARY).problems,
            ["2026-03-16: deposit of 1850 CAD has no pay stub"]
        );
        let prepared = drop_files(&project, [MARCH[0].0, STUBS[0], STUBS[1]]);
        assert_eq!(
            item(&prepared, SALARY).problems,
            ["2026-03-16: pay stub of 1850 CAD has no bank deposit"]
        );
        // Without a bank file there is nothing to compare: that account is missing.
        let prepared = drop_files(&project, STUBS);
        assert!(item(&prepared, SALARY).problems.is_empty());
        assert_eq!(item(&prepared, "Assets:Scotia:Chequing").files, 0);
    }

    #[test]
    fn prepare_reports_a_deposit_imported_without_its_split() {
        let (dir, project) = march_project();
        let journal = "2026-03-02 * \"Northwind Corp\" \"payroll deposit\"\n  \
                       Assets:Scotia:Chequing  1850 CAD\n  Income:Northwind:Salary\n";
        ledger::append(&dir.path().join("ledger.beancount"), journal).unwrap();
        let prepared = drop_files(&project, [MARCH[0].0, STUBS[0]]);
        let problems = &item(&prepared, SALARY).problems;
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with(
            "2026-03-02: deposit of 1850 CAD is already in the ledger without its split"
        ));
    }

    #[test]
    fn prepare_refuses_other_months_and_unreadable_files() {
        let (dir, project) = march_project();
        let bad = |name: &str, content: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).unwrap();
            path.to_string_lossy().into_owned()
        };
        let statement = std::fs::read("tests/fixtures/desjardins-2026-03.pdf").unwrap();
        let paths = vec![
            "tests/fixtures/statement_12345678_CAD_2026-03-15_2026-04-15.csv".into(),
            "tests/fixtures/TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-15-overlap.csv"
                .into(),
            bad("unknown.csv", b"a,b\n1,2\n"),
            bad("truncated.pdf", &statement[..statement.len() / 2]),
            // Recognized, but its date can't be read.
            "tests/fixtures/scotia-visa.csv".into(),
            bad(
                "visa.csv",
                &std::fs::read("tests/fixtures/scotia-visa.csv")
                    .map(|b| String::from_utf8(b).unwrap().replace("2026-03-02", "soon"))
                    .unwrap()
                    .into_bytes(),
            ),
        ];
        let prepared = prepare_import(project.clone(), "2026-03".into(), paths).unwrap();
        assert_eq!(rows(&prepared), [("scotia-visa.csv", 5, 0)]);
        assert_eq!(prepared.unrecognized.len(), 1);
        assert!(prepared.unrecognized[0].ends_with("unknown.csv"));
        assert_eq!(prepared.errors.len(), 1);
        assert!(prepared.errors[0].contains("truncated.pdf: unreadable PDF"));
        for account in ["Assets:Wise:CAD", "Assets:WS:TFSA:Cash"] {
            let item = item(&prepared, account);
            assert_eq!((item.files, item.problems.len()), (0, 1));
            assert!(
                item.problems[0].ends_with("has rows from 2026-04: export 2026-03 only"),
                "{}",
                item.problems[0]
            );
        }
        // A bad file is a problem even next to a good one.
        let visa = item(&prepared, "Liabilities:Scotia:Visa");
        assert_eq!((visa.files, visa.problems.len()), (1, 1));
        assert!(visa.problems[0].starts_with("visa.csv: line 7"));
        // Nothing dropped: missing, without a problem.
        let missing = item(&prepared, "Assets:Desjardins:GRSP");
        assert_eq!((missing.files, missing.problems.len()), (0, 0));
        assert!(prepare_import(project, "March".into(), vec![]).is_err());
    }

    #[test]
    fn import_dedup_wise_and_wealthsimple_fixtures() {
        let opens = {
            let (_dir, project) = march_project();
            let main = project::load(Path::new(&project)).unwrap().ledger_path();
            ledger::load(&main).opens
        };
        let fixture = |name: &str| {
            let text = std::fs::read_to_string(format!("tests/fixtures/{name}")).unwrap();
            let open = importers::identify(name, &text, &opens).unwrap();
            importers::extract(name, &text, open, &opens).unwrap().txns
        };
        for (base, overlap) in [
            (
                "statement_12345678_CAD_2026-03-01_2026-03-31.csv",
                "statement_12345678_CAD_2026-03-15_2026-04-15.csv",
            ),
            (
                "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-01.csv",
                "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-15-overlap.csv",
            ),
        ] {
            let mut seen = counts(&fixture(base));
            let (kept, hidden) = dedup(&mut seen, fixture(overlap));
            assert_eq!((kept.len(), hidden), (1, 2), "{overlap}");
        }
    }
}
