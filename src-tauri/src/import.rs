//! Import flow: prepare (identify, extract, dedup) and commit (journals,
//! includes, archived copies).

use crate::ledger::Ledger;
use crate::model::{Amount, Balance, Open, Posting, Txn};
use crate::{importers, ledger, project};
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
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
    pub latest: NaiveDate,
}

#[derive(Debug, Serialize)]
pub struct Prepared {
    pub files: Vec<ImportFile>,
    pub unrecognized: Vec<String>,
    pub errors: Vec<String>,
    /// Open account names, for the category dropdown.
    pub accounts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Committed {
    /// The ledger re-parsed after the write; its errors included.
    pub ledger: Ledger,
    pub notes: Vec<String>,
}

const UNCATEGORIZED: &str = "Expenses:Uncategorized";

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

/// How many postings with each (account, date, amount) the ledger has.
/// An elided leg counts with its inferred amount, so a transfer whose other
/// side was picked in the review table dedups that side's statement.
fn counts(txns: &[Txn]) -> HashMap<Key, usize> {
    let mut c = HashMap::new();
    for t in txns {
        for p in &t.postings {
            if let Some(k) = key(p, t.date).or_else(|| key(&inferred(t, p)?, t.date)) {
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

/// Appends the `.csv` files under `dir` to `out`, subfolders included, in
/// name order. Symlinks (no loops) and anything under `skip` are left out.
fn csv_files(dir: &Path, skip: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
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
            csv_files(&p, skip, out)?;
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            out.push(p);
        }
    }
    Ok(())
}

/// Dropped or picked paths. A folder is expanded to its `.csv` files outside
/// the documents folder (archived copies); a file given by itself is always
/// kept. Each file appears once, at its first position.
#[tauri::command]
pub fn prepare_import(project: String, paths: Vec<String>) -> Result<Prepared, String> {
    let project = project::load(Path::new(&project))?;
    let main = project.ledger_path();
    let ledger = ledger::load(&main);
    let mut seen = counts(&ledger.txns);
    let mut out = Prepared {
        files: vec![],
        unrecognized: vec![],
        errors: vec![],
        accounts: ledger.opens.iter().map(|o| o.account.clone()).collect(),
    };
    let docs = docs_dir(&main, &ledger);
    let docs = std::fs::canonicalize(&docs).unwrap_or(docs);
    let mut files = vec![];
    for path in paths {
        let p = PathBuf::from(&path);
        if !p.is_dir() {
            files.push(p);
            continue;
        }
        // Canonical, so its entries compare with the canonical `docs`.
        let found = std::fs::canonicalize(&p).and_then(|dir| csv_files(&dir, &docs, &mut files));
        if let Err(e) = found {
            out.errors.push(format!("{path}: {e}"));
        }
    }
    let mut given = HashSet::new();
    files.retain(|p| given.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    for path in files {
        let path = path.to_string_lossy().into_owned();
        let name = Path::new(&path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                out.errors.push(format!("{path}: {e}"));
                continue;
            }
        };
        let Some(open) = importers::identify(&name, &content, &ledger.opens) else {
            out.unrecognized.push(path);
            continue;
        };
        match importers::extract(&name, &content, open, &ledger.opens) {
            Ok(ex) => {
                let (txns, duplicates) = dedup(&mut seen, ex.txns);
                out.files.push(ImportFile {
                    path,
                    account: ex.account,
                    importer: ex.importer,
                    needs_account: txns.iter().map(|t| !t.is_balanced()).collect(),
                    txns,
                    duplicates,
                    balances: ex
                        .balances
                        .into_iter()
                        .filter(|b| !ledger.balances.contains(b))
                        .collect(),
                    latest: ex.latest,
                });
            }
            Err(e) => out.errors.push(format!("{path}: {e}")),
        }
    }
    Ok(out)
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
        notes.push(format!(
            "{}: {} transactions, {} balances",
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
        let f = file(&src, vec![categorized, txn(d(1, 5), -500, 2)]);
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
        assert!(feb.ends_with("2026-02-11 balance Assets:Bank  12.34 CAD\n"));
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
    fn import_csv_files_walks_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for f in ["b.csv", "notes.txt", "sub/a.CSV", "documents/old.csv"] {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), "x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("sub/loop")).unwrap();
        let mut out = vec![];
        csv_files(root, &root.join("documents"), &mut out).unwrap();
        assert_eq!(out, vec![root.join("b.csv"), root.join("sub/a.CSV")]);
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
        let total = overlap.len();
        let (kept, hidden) = dedup(&mut seen, overlap);
        assert!(hidden > 0 && !kept.is_empty() && kept.len() + hidden == total);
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
}
