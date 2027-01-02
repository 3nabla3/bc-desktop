//! Import flow: prepare (identify, extract, dedup) and commit (journals,
//! includes, archived copies).

use crate::importers::{Extracted, Kind};
use crate::ledger::Ledger;
use crate::model::{Amount, Balance, Open, Posting, Price, Txn};
use crate::openings::{self, OpeningCheck};
use crate::project::{ImportRecord, Imports, Rule};
use crate::{accounts, importers, ledger, pdf, project};
use chrono::{Datelike, Months, NaiveDate, TimeDelta};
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
    /// Per txn: the counter-accounts to pick from, none when it needs none (output only).
    #[serde(default)]
    pub accounts: Vec<Vec<String>>,
    pub balances: Vec<Balance>,
    #[serde(default)]
    pub prices: Vec<Price>,
    pub latest: NaiveDate,
}

#[derive(Debug, Serialize)]
pub struct Prepared {
    pub files: Vec<ImportFile>,
    pub unrecognized: Vec<String>,
    /// Files of other months only.
    pub skipped: Vec<StatementFile>,
    pub errors: Vec<String>,
    /// Transfers whose two sides were joined into one transaction.
    pub transfers: Vec<Transfer>,
    pub checklist: Vec<ChecklistItem>,
    /// The project's saved rules.
    pub rules: Vec<Rule>,
}

/// A transfer between two of the user's accounts, seen in both statements.
#[derive(Debug, PartialEq, Serialize)]
pub struct Transfer {
    pub date: NaiveDate,
    /// The other statement's date.
    pub later_date: NaiveDate,
    pub from: String,
    pub to: String,
    pub amount: Amount,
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
    pub opening: Option<OpeningCheck>,
}

#[derive(Debug, Serialize)]
pub struct Committed {
    /// The ledger re-parsed after the write; its errors included.
    pub ledger: Ledger,
    pub notes: Vec<String>,
}

pub(crate) const UNCATEGORIZED: &str = "Expenses:Uncategorized";
/// The other side of the starting balances, which are no statement's row.
pub(crate) const OPENING_BALANCES: &str = "Equity:Opening-Balances";
/// The importer whose transactions replace the bank's row for the deposit.
const PAY_STUBS: &str = "adp-paystub";
/// How many days apart two statements can date the same transfer.
const TRANSFER_DAYS: i64 = 3;
/// Metadata of a joined transfer: the date of its later side.
const TRANSFER_DATE: &str = "transfer-date";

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
/// statement. In a joined transfer, every posting but the first has the date
/// of the later side.
pub(crate) fn posting_key(t: &Txn, p: &Posting) -> Option<Key> {
    let is_first = t.postings.first().is_some_and(|f| std::ptr::eq(f, p));
    let later_date = t
        .meta
        .get(TRANSFER_DATE)
        .filter(|_| !is_first)
        .and_then(|d| d.parse().ok());
    let date = later_date.unwrap_or(t.date);
    key(p, date).or_else(|| key(&inferred(t, p)?, date))
}

pub(crate) fn is_opening_balance(t: &Txn) -> bool {
    t.postings.iter().any(|p| p.account == OPENING_BALANCES)
}

/// How many postings with each (account, date, amount) the ledger has.
fn counts(txns: &[Txn]) -> HashMap<Key, usize> {
    let mut c = HashMap::new();
    for t in txns.iter().filter(|t| !is_opening_balance(t)) {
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
fn statement_files(dir: &Path, skip: Option<&Path>, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();
    for p in entries {
        let meta = std::fs::symlink_metadata(&p)?;
        if meta.is_symlink() || skip.is_some_and(|skip| p.starts_with(skip)) {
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

/// A path that can't be read, and why.
#[derive(Debug, PartialEq, Serialize)]
pub struct PathError {
    pub path: String,
    pub message: String,
}

/// `paths` with each folder replaced by its statement files outside `skip`; a file given by
/// itself is always kept. Each file appears once, at its first position.
fn expand_folders(paths: Vec<String>, skip: Option<&Path>) -> (Vec<PathBuf>, Vec<PathError>) {
    let mut found = vec![];
    let mut errors = vec![];
    for path in paths {
        let p = PathBuf::from(&path);
        if !p.is_dir() {
            found.push(p);
            continue;
        }
        // Canonical, so its entries compare with a canonical `skip`.
        let read =
            std::fs::canonicalize(&p).and_then(|dir| statement_files(&dir, skip, &mut found));
        if let Err(e) = read {
            errors.push(PathError {
                path,
                message: e.to_string(),
            });
        }
    }
    let mut given = HashSet::new();
    found.retain(|p| given.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    (found, errors)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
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

/// Beancount checks a balance at the start of its day: it closes the day before.
fn closed_day(balance: &Balance) -> NaiveDate {
    balance.date - TimeDelta::days(1)
}

pub(crate) fn first_of_month(date: NaiveDate) -> NaiveDate {
    date - TimeDelta::days(date.day0().into())
}

/// The months (`YYYY-MM`) a file has rows in.
fn months(ex: &Extracted) -> BTreeSet<String> {
    let dates = ex.txns.iter().map(|t| t.date).chain([ex.latest]);
    // Of rows that move nothing.
    let dates = dates.chain(ex.balances.iter().map(closed_day));
    dates.map(|d| d.format("%Y-%m").to_string()).collect()
}

/// What `ex` has for the month that starts on `first`.
fn month_of(ex: Extracted, first: NaiveDate) -> Extracted {
    let is_in = |date| first_of_month(date) == first;
    Extracted {
        txns: ex.txns.into_iter().filter(|t| is_in(t.date)).collect(),
        balances: ex
            .balances
            .into_iter()
            .filter(|b| is_in(closed_day(b)))
            .collect(),
        prices: ex.prices.into_iter().filter(|p| is_in(p.date)).collect(),
        ..ex
    }
}

/// How many of `txns` have each dedup key.
fn deposit_counts<'a>(txns: impl Iterator<Item = &'a Txn>) -> BTreeMap<Key, usize> {
    let mut found = BTreeMap::new();
    for k in txns.filter_map(|t| key(t.postings.first()?, t.date)) {
        *found.entry(k).or_default() += 1;
    }
    found
}

/// For each key, the most any one file has: overlapping files repeat the same rows.
fn most_in_one_file(files: impl Iterator<Item = BTreeMap<Key, usize>>) -> BTreeMap<Key, usize> {
    let mut found = BTreeMap::new();
    for (k, n) in files.flatten() {
        let most = found.entry(k).or_default();
        *most = n.max(*most);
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
    let deposits = most_in_one_file(
        banks
            .iter()
            .map(|bank| deposit_counts(bank.txns.iter().filter(is_salary))),
    );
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
            !is_opening_balance(t)
                && t.postings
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

/// An account found in the files dropped in the setup.
#[derive(Debug, Serialize)]
pub struct Statement {
    /// The importer and what tells its accounts apart: the same in every call.
    pub id: String,
    pub files: Vec<StatementFile>,
    /// Suggested, and dated by the first transaction.
    pub open: Open,
    /// Before the oldest file, if the files tell.
    pub starting_balance: Option<Amount>,
    /// Transactions that need a category.
    pub txns: Vec<Txn>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct StatementFile {
    pub path: String,
    /// `YYYY-MM`, oldest first.
    pub months: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Inspected {
    pub statements: Vec<Statement>,
    pub unrecognized: Vec<String>,
    pub errors: Vec<PathError>,
}

/// The digits that end an account or card number read from the file.
fn last_digits(open: &Open) -> Option<String> {
    let mut fields = importers::of(open)?.fields.iter();
    let read = fields.find(|f| f.kind == Kind::File)?;
    let digits = open.meta.get(read.key)?.chars();
    let digits: Vec<char> = digits.filter(char::is_ascii_digit).collect();
    Some(digits[digits.len().saturating_sub(4)..].iter().collect())
}

/// `open`, with its last digits in its name when one of `others` has that name.
fn with_free_name(mut open: Open, others: &[Open]) -> Open {
    if others.iter().any(|o| o.account == open.account)
        && let Some(digits) = last_digits(&open)
    {
        // Securities are opened next to a cash account, so its parent must differ.
        open.account = match open.account.strip_suffix(":Cash") {
            Some(parent) => format!("{parent}-{digits}:Cash"),
            None => format!("{}-{digits}", open.account),
        };
    }
    open
}

fn first_date(ex: &Extracted) -> NaiveDate {
    let dates = ex.txns.iter().map(|t| t.date);
    dates.min().unwrap_or(ex.latest)
}

/// What `open` had before its oldest file: its first balance minus the rows up to it.
fn starting_balance(open: &Open, files: &[&Extracted]) -> Option<Amount> {
    let oldest = files.iter().min_by_key(|ex| (first_date(ex), ex.latest))?;
    // Fund units need a purchase cost, so their balance can't be used.
    let closing = oldest
        .balances
        .iter()
        .filter(|b| b.account == open.account && open.currencies.contains(&b.amount.currency))
        .min_by_key(|b| b.date)?;
    let rows = oldest.txns.iter().filter(|t| t.date < closing.date);
    let postings = rows.flat_map(|t| &t.postings);
    let moved: Decimal = postings
        .filter(|p| p.account == open.account)
        .filter_map(|p| Some(p.amount.as_ref()?.number))
        .sum();
    let number = closing.amount.number - moved;
    Some(Amount::new(number, &closing.amount.currency))
}

/// The bank's row for one of the pay `stubs`: (account, name of the employer).
fn pay_deposit(stubs: &[&Extracted], banks: &[&Extracted]) -> Option<(String, String)> {
    let net_pays = stubs.iter().flat_map(|ex| &ex.txns);
    let net_pays: Vec<(NaiveDate, &Posting)> = net_pays
        .filter_map(|t| Some((t.date, t.postings.first()?)))
        .collect();
    banks
        .iter()
        .flat_map(|ex| &ex.txns)
        .filter(|t| !t.is_balanced())
        .filter_map(|t| {
            let deposit = t.postings.first()?;
            let days = net_pays
                .iter()
                .filter(|(_, pay)| pay.amount == deposit.amount)
                .filter_map(|(date, _)| transfer_days(*date, t.date))
                .min()?;
            Some((days, deposit, t.payee.as_deref().unwrap_or("").trim()))
        })
        .min_by_key(|(days, ..)| *days)
        .map(|(_, deposit, payee)| (deposit.account.clone(), payee.into()))
}

/// The accounts that the files dropped in the setup belong to. Writes nothing.
#[tauri::command(async)]
pub fn inspect_statements(paths: Vec<String>) -> Inspected {
    let (paths, mut errors) = expand_folders(paths, None);
    let mut unrecognized = vec![];
    let mut opens: Vec<Open> = vec![];
    let mut files: Vec<(String, Extracted)> = vec![];
    for path in paths {
        let name = name_of(&path);
        let found = read_statement(&path).and_then(|content| {
            let open = match importers::identify(&name, &content, &opens) {
                Some(open) => open.clone(),
                None => match importers::detect(&name, &content) {
                    Some(open) => with_free_name(open?, &opens),
                    None => return Ok(None),
                },
            };
            let ex = importers::extract(&name, &content, &open, &opens)?;
            Ok(Some((open, ex)))
        });
        let path = path.to_string_lossy().into_owned();
        match found {
            Ok(Some((open, ex))) => {
                if !opens.contains(&open) {
                    opens.push(open);
                }
                files.push((path, ex));
            }
            Ok(None) => unrecognized.push(path),
            Err(message) => errors.push(PathError { path, message }),
        }
    }

    let (stubs, banks): (Vec<&Extracted>, Vec<&Extracted>) = files
        .iter()
        .map(|(_, ex)| ex)
        .partition(|ex| ex.importer == PAY_STUBS);
    let chequing = || banks.iter().find(|ex| ex.importer == "scotia-chequing");
    let (deposit_account, payee) = match pay_deposit(&stubs, &banks) {
        Some((account, payee)) => (Some(account), payee),
        None => (chequing().map(|ex| ex.account.clone()), String::new()),
    };
    for open in opens.iter_mut().filter(|o| o.meta["importer"] == PAY_STUBS) {
        open.meta.insert("bank-payee".into(), payee.clone());
        if let Some(account) = &deposit_account {
            open.meta.insert("deposit-account".into(), account.clone());
        }
    }
    // The stubs were read before their bank account was known.
    for (_, ex) in files.iter_mut().filter(|(_, ex)| ex.importer == PAY_STUBS) {
        for deposit in ex.txns.iter_mut().filter_map(|t| t.postings.first_mut()) {
            deposit.account = deposit_account.clone().unwrap_or(deposit.account.clone());
        }
    }

    let (rows, _) = new_rows(files.clone(), &Ledger::default());
    let statements = opens
        .into_iter()
        .map(|mut open| {
            let own = || files.iter().filter(|(_, ex)| ex.account == open.account);
            let extracted: Vec<&Extracted> = own().map(|(_, ex)| ex).collect();
            let starting_balance = starting_balance(&open, &extracted);
            let first = extracted.iter().map(|ex| first_date(ex)).min();
            let read = importers::of(&open).into_iter().flat_map(|i| i.fields);
            let read = read.filter(|f| f.kind == Kind::File);
            let id = [&open.meta["importer"]]
                .into_iter()
                .chain(read.map(|f| &open.meta[f.key]))
                .chain(&open.currencies)
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            let statement_files = own()
                .map(|(path, ex)| StatementFile {
                    path: path.clone(),
                    months: months(ex).into_iter().collect(),
                })
                .collect();
            let txns = rows
                .iter()
                .filter(|f| f.account == open.account)
                .flat_map(|f| f.txns.iter().zip(&f.needs_account))
                .filter(|(_, needs)| **needs)
                .map(|(t, _)| t.clone())
                .collect();
            open.date = first.unwrap_or(open.date);
            Statement {
                id,
                files: statement_files,
                open,
                starting_balance,
                txns,
            }
        })
        .collect();
    Inspected {
        statements,
        unrecognized,
        errors,
    }
}

/// Dropped or picked paths, to import for `month` (`YYYY-MM`). Folders are
/// expanded without the documents folder (archived copies).
#[tauri::command]
pub fn prepare_import(
    project: String,
    month: String,
    paths: Vec<String>,
) -> Result<Prepared, String> {
    let month_start = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
        .map_err(|_| format!("bad month {month}"))?;
    let month_end = month_start
        .checked_add_months(Months::new(1))
        .ok_or(format!("bad month {month}"))?;
    let project = project::load(Path::new(&project))?;
    let main = project.ledger_path();
    let ledger = ledger::load(&main);
    let mut unrecognized = vec![];
    let docs = docs_dir(&main, &ledger);
    let docs = std::fs::canonicalize(&docs).unwrap_or(docs);
    let (paths, errors) = expand_folders(paths, Some(&docs));
    let mut errors: Vec<String> = errors
        .into_iter()
        .map(|e| format!("{}: {}", e.path, e.message))
        .collect();

    let mut files: Vec<(String, Extracted)> = vec![];
    // Those `files` don't have the whole of: (account, months).
    let mut covered: Vec<(String, BTreeSet<String>)> = vec![];
    let mut skipped = vec![];
    // (account, message)
    let mut problems: Vec<(String, String)> = vec![];
    for path in paths {
        let name = name_of(&path);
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
        match importers::extract(&name, &content, open, &ledger.opens) {
            Ok(ex) => {
                let months = months(&ex);
                // A month without rows between two others has nothing new, but its file is there.
                if months.first() <= Some(&month) && Some(&month) <= months.last() {
                    files.push((path, month_of(ex, month_start)));
                } else {
                    let months = months.iter().cloned().collect();
                    skipped.push(StatementFile { path, months });
                }
                covered.push((open.account.clone(), months));
            }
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

    let left = unseen_rows(files.clone(), &ledger);
    let checks = with_importer().map(|(open, _)| {
        let earlier = covered
            .iter()
            .filter(|(account, _)| *account == open.account)
            .flat_map(|(_, months)| months)
            .filter(|other| **other < month)
            .min();
        let check = check_opening(open, month_start, earlier, &files, &left, &ledger);
        (open.account.clone(), check)
    });
    let mut openings: HashMap<String, OpeningCheck> = HashMap::new();
    for (account, check) in checks.collect::<Vec<_>>() {
        match check {
            Ok(Some(check)) => {
                openings.insert(account, check);
            }
            Ok(None) => {}
            Err(problem) => problems.push((account, problem)),
        }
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
                opening: openings.remove(&open.account),
            };
            (open.date < month_end, item)
        })
        .filter(|(opened, item)| *opened || item.files > 0 || !item.problems.is_empty())
        .map(|(_, item)| item)
        .collect();
    let (files, transfers) = joined(left, &ledger);
    Ok(Prepared {
        files,
        unrecognized,
        skipped,
        errors,
        transfers,
        checklist,
        rules: project.settings.rules,
    })
}

/// What the import has to settle about the opening balance of `open`. `files` are the month's,
/// and `left` has their new rows.
fn check_opening(
    open: &Open,
    first: NaiveDate,
    earlier_month: Option<&String>,
    files: &[(String, Extracted)],
    left: &[ImportFile],
    ledger: &Ledger,
) -> Result<Option<OpeningCheck>, String> {
    let account = &open.account;
    let own: Vec<&Extracted> = files
        .iter()
        .map(|(_, ex)| ex)
        .filter(|ex| ex.account == *account)
        .collect();
    // Fund units need a purchase cost, so they have no opening balance.
    let mut prices = own.iter().flat_map(|ex| &ex.prices);
    if prices.any(|p| open.currencies.contains(&p.currency)) {
        return Ok(None);
    }
    let rows: Vec<(NaiveDate, Decimal)> =
        most_in_one_file(own.iter().map(|ex| deposit_counts(ex.txns.iter())))
            .into_iter()
            .map(|((_, date, number, _), count)| (date, number * Decimal::from(count)))
            .collect();
    let new: Vec<(NaiveDate, Decimal)> = left
        .iter()
        .flat_map(|f| &f.txns)
        .flat_map(|t| t.postings.iter().map(|p| (t.date, p)))
        .filter(|(_, p)| p.account == *account)
        .filter_map(|(date, p)| Some((date, p.amount.as_ref()?.number)))
        .collect();
    let balances = own.iter().flat_map(|ex| &ex.balances);
    let month = openings::Month {
        first,
        rows: &rows,
        new: &new,
        closing: balances
            .filter(|b| b.account == *account)
            .max_by_key(|b| b.date),
        earlier_month: earlier_month.cloned(),
    };
    openings::check(open, month, ledger)
}

/// The files in the same order, with only their new rows, transfers joined,
/// and the accounts to pick from for the rows still incomplete.
fn new_rows(files: Vec<(String, Extracted)>, ledger: &Ledger) -> (Vec<ImportFile>, Vec<Transfer>) {
    joined(unseen_rows(files, ledger), ledger)
}

/// The files in the same order, with only the rows the ledger doesn't have.
fn unseen_rows(files: Vec<(String, Extracted)>, ledger: &Ledger) -> Vec<ImportFile> {
    let used = most_in_one_file(files.iter().map(|(_, ex)| deposit_counts(ex.txns.iter())));
    let files = without_duplicates(files, ledger);
    without_picked_transfers(files, &used, ledger)
}

fn joined(files: Vec<ImportFile>, ledger: &Ledger) -> (Vec<ImportFile>, Vec<Transfer>) {
    let (files, transfers) = join_pairs(files);
    (with_accounts(files, ledger), transfers)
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
                needs_account: vec![],
                accounts: vec![],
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

/// A row that can be one side of a transfer: incomplete, in one currency, on
/// an asset or liability account.
struct Side {
    /// (file, row)
    position: (usize, usize),
    date: NaiveDate,
    account: String,
    /// What its postings add up to, fees included: what the other side is missing.
    moved: Amount,
    /// The counter-account picked by hand.
    picked: Option<String>,
}

/// Assets and liabilities: accounts money is transferred between.
pub(crate) fn holds_money(account: &str) -> bool {
    account.starts_with("Assets:") || account.starts_with("Liabilities:")
}

/// `t` without the elided leg that picking a counter-account adds, and that account.
fn split_picked(t: &Txn) -> (Txn, Option<String>) {
    match t.postings.split_last() {
        Some((last, others)) if last.amount.is_none() => (
            Txn {
                postings: others.to_vec(),
                ..t.clone()
            },
            Some(last.account.clone()),
        ),
        _ => (t.clone(), None),
    }
}

/// In file then row order.
fn sides(files: &[ImportFile]) -> Vec<Side> {
    let side = |file: usize, row: usize, account: &str, t: &Txn| {
        let (t, picked) = split_picked(t);
        let missing = inferred(&t, &Posting::new(account, None))?.amount?;
        (!t.is_balanced()).then(|| Side {
            position: (file, row),
            date: t.date,
            account: account.to_string(),
            moved: Amount::new(-missing.number, &missing.currency),
            picked,
        })
    };
    files
        .iter()
        .enumerate()
        .filter(|(_, f)| holds_money(&f.account))
        .flat_map(|(file, f)| {
            let rows = f.txns.iter().enumerate();
            rows.filter_map(move |(row, t)| side(file, row, &f.account, t))
        })
        .collect()
}

/// How many days apart two dates of one transfer are; None when too far.
fn transfer_days(a: NaiveDate, b: NaiveDate) -> Option<i64> {
    Some((a - b).num_days().abs()).filter(|days| *days <= TRANSFER_DAYS)
}

/// How many days apart, when they can be the two sides of one transfer.
fn pair_days(a: &Side, b: &Side) -> Option<i64> {
    let matches = a.account != b.account
        && a.moved.currency == b.moved.currency
        && a.moved.number == -b.moved.number;
    transfer_days(a.date, b.date).filter(|_| matches)
}

/// Two indexes that can go together, after how many days apart they are.
type Candidate = (i64, usize, usize);

/// One to one, closest dates first, then in index order. `is_clear` sees the
/// candidates still free and can refuse one.
fn closest_first(
    mut candidates: Vec<Candidate>,
    is_clear: impl Fn(&Candidate, &[Candidate]) -> bool,
) -> Vec<(usize, usize)> {
    candidates.sort();
    let mut free = candidates.clone();
    let mut pairs = vec![];
    for candidate @ (_, a, b) in &candidates {
        if free.contains(candidate) && is_clear(candidate, &free) {
            free.retain(|(_, c, d)| ![a, b].contains(&c) && ![a, b].contains(&d));
            pairs.push((*a, *b));
        }
    }
    pairs
}

/// Every two sides that match and are `allowed` to be joined.
fn candidates(sides: &[Side], allowed: impl Fn(&Side, &Side) -> bool) -> Vec<Candidate> {
    let allowed = &allowed;
    sides
        .iter()
        .enumerate()
        .flat_map(|(a, first)| {
            let others = sides.iter().enumerate().skip(a + 1);
            others
                .filter(move |(_, second)| allowed(first, second))
                .filter_map(move |(b, second)| Some((pair_days(first, second)?, a, b)))
        })
        .collect()
}

/// `change` applied to every row, by (file, row); None removes it.
fn change_rows(
    files: Vec<ImportFile>,
    change: impl Fn((usize, usize), Txn) -> Option<Txn>,
) -> Vec<ImportFile> {
    files
        .into_iter()
        .enumerate()
        .map(|(file, f)| ImportFile {
            txns: f
                .txns
                .into_iter()
                .enumerate()
                .filter_map(|(row, t)| change((file, row), t))
                .collect(),
            ..f
        })
        .collect()
}

/// Without the rows that are the other side of a transfer whose account was
/// picked by hand in an earlier import. `used`: the rows of the files, which
/// exact dedup matched with the ledger first.
fn without_picked_transfers(
    files: Vec<ImportFile>,
    used: &BTreeMap<Key, usize>,
    ledger: &Ledger,
) -> Vec<ImportFile> {
    let has_importer = |account: &str| {
        let mut opens = ledger.opens.iter();
        opens.any(|o| o.account == account && o.meta.contains_key("importer"))
    };
    let mut free = counts(&ledger.txns);
    for (k, n) in used {
        if let Some(left) = free.get_mut(k) {
            *left = left.saturating_sub(*n);
        }
    }
    let legs: Vec<Key> = ledger
        .txns
        .iter()
        .filter(|t| !t.meta.contains_key(TRANSFER_DATE))
        .filter_map(|t| Some((t, t.postings.split_first()?)))
        .filter(|(_, (first, _))| holds_money(&first.account) && has_importer(&first.account))
        .flat_map(|(t, (first, others))| {
            let others = others.iter().filter(|p| p.account != first.account);
            others.filter_map(|p| posting_key(t, p))
        })
        .filter(|k| match free.get_mut(k) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        })
        .collect();

    let sides = sides(&files);
    let (legs, side_count) = (&legs, sides.len());
    let candidates = sides
        .iter()
        .enumerate()
        .filter(|(_, side)| side.picked.is_none())
        .filter_map(|(index, side)| {
            let (file, row) = side.position;
            Some((
                index,
                key(files[file].txns[row].postings.first()?, side.date)?,
            ))
        })
        .flat_map(|(index, (account, date, number, currency))| {
            legs.iter().enumerate().filter_map(move |(leg, k)| {
                let same = (&k.0, &k.2, &k.3) == (&account, &number, &currency);
                let days = transfer_days(date, k.1).filter(|_| same)?;
                // Legs are numbered after the sides, so the two never mix.
                Some((days, index, side_count + leg))
            })
        })
        .collect();
    let hidden: HashSet<(usize, usize)> = closest_first(candidates, |_, _| true)
        .into_iter()
        .map(|(index, _)| sides[index].position)
        .collect();
    change_rows(files, |position, t| {
        (!hidden.contains(&position)).then_some(t)
    })
    .into_iter()
    .enumerate()
    .map(|(file, f)| ImportFile {
        duplicates: f.duplicates + hidden.iter().filter(|(of, _)| *of == file).count(),
        ..f
    })
    .collect()
}

/// One transaction from the two sides of a transfer. It keeps the earlier
/// date: the later one could fall after the earlier account's closing balance.
fn merge(earlier: &Txn, later: &Txn) -> Txn {
    let (earlier, _) = split_picked(earlier);
    let (later, _) = split_picked(later);
    let transfer_date = (TRANSFER_DATE.to_string(), later.date.to_string());
    Txn {
        // The last value of a key wins.
        meta: later
            .meta
            .into_iter()
            .chain(earlier.meta)
            .chain([transfer_date])
            .collect(),
        postings: [earlier.postings, later.postings].concat(),
        ..earlier
    }
}

/// The sides of each pair, the earlier one first.
fn earlier_first(sides: &[Side], pairs: Vec<(usize, usize)>) -> Vec<(&Side, &Side)> {
    pairs
        .into_iter()
        .map(|(a, b)| (&sides[a], &sides[b]))
        .map(|(a, b)| if b.date < a.date { (b, a) } else { (a, b) })
        .collect()
}

/// Joins each pair of `sides` into the earlier row, and removes the later one.
fn join(
    files: Vec<ImportFile>,
    sides: &[Side],
    pairs: Vec<(usize, usize)>,
) -> (Vec<ImportFile>, Vec<Transfer>) {
    let pairs = earlier_first(sides, pairs);
    let row = |side: &Side| &files[side.position.0].txns[side.position.1];
    let changed: HashMap<(usize, usize), Option<Txn>> = pairs
        .iter()
        .flat_map(|(earlier, later)| {
            let merged = merge(row(earlier), row(later));
            [(earlier.position, Some(merged)), (later.position, None)]
        })
        .collect();
    let transfers = pairs
        .iter()
        .map(|(earlier, later)| {
            let (from, to) = match earlier.moved.number.is_sign_negative() {
                true => (earlier, later),
                false => (later, earlier),
            };
            Transfer {
                date: earlier.date,
                later_date: later.date,
                from: from.account.clone(),
                to: to.account.clone(),
                amount: to.moved.clone(),
            }
        })
        .collect();
    let files = change_rows(files, |position, t| match changed.get(&position) {
        Some(change) => change.clone(),
        None => Some(t),
    });
    (files, transfers)
}

/// Joins the transfers seen in two files. A row whose closest candidates are
/// on different accounts is left for the user to settle.
fn join_pairs(files: Vec<ImportFile>) -> (Vec<ImportFile>, Vec<Transfer>) {
    let sides = sides(&files);
    let unpicked = |a: &Side, b: &Side| a.picked.is_none() && b.picked.is_none();
    let is_clear = |&(days, a, b): &Candidate, free: &[Candidate]| {
        [(a, b), (b, a)].into_iter().all(|(side, other)| {
            free.iter()
                .filter_map(|&(d, c, e)| match side {
                    _ if side == c => Some((d, e)),
                    _ if side == e => Some((d, c)),
                    _ => None,
                })
                .all(|(d, rival)| {
                    d > days || (d == days && sides[rival].account == sides[other].account)
                })
        })
    };
    let pairs = closest_first(candidates(&sides, unpicked), is_clear);
    join(files, &sides, pairs)
}

/// The transfers left to the user, when both sides are in the import: first
/// those picked on both rows, then on one with the other uncategorized.
fn picked_pairs(sides: &[Side]) -> Vec<(usize, usize)> {
    let picked = |a: &Side, b: &Side| a.picked.as_ref() == Some(&b.account);
    let both = |a: &Side, b: &Side| picked(a, b) && picked(b, a);
    let one = |a: &Side, b: &Side| {
        (picked(a, b) && b.picked.is_none()) || (picked(b, a) && a.picked.is_none())
    };
    let mut pairs = closest_first(candidates(sides, both), |_, _| true);
    let taken: HashSet<usize> = pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let mut left = candidates(sides, one);
    left.retain(|(_, a, b)| !taken.contains(a) && !taken.contains(b));
    pairs.extend(closest_first(left, |_, _| true));
    pairs
}

fn join_picked(files: Vec<ImportFile>) -> Vec<ImportFile> {
    let sides = sides(&files);
    let pairs = picked_pairs(&sides);
    join(files, &sides, pairs).0
}

/// The (file, row) of the earlier then the later side of each transfer that
/// `commit_import` will join. Writes nothing.
#[tauri::command]
pub fn picked_transfers(files: Vec<ImportFile>) -> Vec<[(usize, usize); 2]> {
    let sides = sides(&files);
    earlier_first(&sides, picked_pairs(&sides))
        .into_iter()
        .map(|(earlier, later)| [earlier.position, later.position])
        .collect()
}

/// Sets `needs_account` and `accounts`. An account with an importer is only
/// offered when a statement can't settle the row.
fn with_accounts(files: Vec<ImportFile>, ledger: &Ledger) -> Vec<ImportFile> {
    let sides = sides(&files);
    let with_file: HashSet<String> = files.iter().map(|f| f.account.clone()).collect();
    // Accounts named in an importer's fields: that importer posts to them.
    let in_fields: HashSet<&str> = ledger
        .opens
        .iter()
        .filter(|o| o.meta.contains_key("importer"))
        .flat_map(|o| o.meta.values().map(|value| value.trim()))
        .collect();
    let choices = |position: (usize, usize), own: &str, t: &Txn| -> Vec<String> {
        let currency = t
            .postings
            .first()
            .and_then(|p| Some(&p.amount.as_ref()?.currency));
        // Its other side can be in the statement of another month.
        let near_month_end = [-TRANSFER_DAYS, TRANSFER_DAYS]
            .into_iter()
            .any(|days| (t.date + TimeDelta::days(days)).month() != t.date.month());
        let rivals: Vec<&str> = sides
            .iter()
            .find(|side| side.position == position)
            .into_iter()
            .flat_map(|side| {
                sides
                    .iter()
                    .filter(|other| pair_days(side, other).is_some())
            })
            .map(|other| other.account.as_str())
            .collect();
        let is_offered = |o: &&Open| {
            let account = o.account.as_str();
            if account == own {
                return false;
            }
            if !holds_money(account) {
                return !account.starts_with("Equity:");
            }
            let takes_currency =
                o.currencies.is_empty() || currency.is_some_and(|c| o.currencies.contains(c));
            takes_currency
                && match o.meta.contains_key("importer") {
                    true => {
                        near_month_end || !with_file.contains(account) || rivals.contains(&account)
                    }
                    false => !in_fields.contains(account),
                }
        };
        let offered = ledger.opens.iter().filter(is_offered);
        offered.map(|o| o.account.clone()).collect()
    };
    files
        .into_iter()
        .enumerate()
        .map(|(file, f)| {
            let needs_account: Vec<bool> = f.txns.iter().map(|t| !t.is_balanced()).collect();
            let rows = f.txns.iter().zip(&needs_account).enumerate();
            let accounts = rows
                .map(|(row, (t, needs))| match needs {
                    true => choices((file, row), &f.account, t),
                    false => vec![],
                })
                .collect();
            ImportFile {
                needs_account,
                accounts,
                ..f
            }
        })
        .collect()
}

/// `imports` with what `month` used on `day`, added to what it has: `files`, and the accounts of
/// `no_file`, ticked "No file this month".
fn with_import(
    imports: Imports,
    month: &str,
    day: NaiveDate,
    files: &[ImportFile],
    no_file: &[String],
) -> Imports {
    let used = files
        .iter()
        .map(|f| (&f.account, Some(name_of(Path::new(&f.path)))));
    let ticked = no_file.iter().map(|account| (account, None));
    used.chain(ticked)
        .fold(imports, |mut imports, (account, name)| {
            let accounts = imports.entry(month.into()).or_default();
            let record = accounts
                .entry(account.clone())
                .or_insert(ImportRecord { day, files: vec![] });
            record.day = day;
            record
                .files
                .extend(name.filter(|name| !record.files.contains(name)));
            imports
        })
}

/// Also records the import of `month` (`YYYY-MM`), with the accounts of `no_file` ticked "No file
/// this month". `openings` are the opening balances to set, zero to remove one. `rules` replace
/// the project's saved ones, None keeps them.
#[tauri::command]
pub fn commit_import(
    project: String,
    month: String,
    files: Vec<ImportFile>,
    no_file: Vec<String>,
    openings: Vec<Balance>,
    rules: Option<Vec<Rule>>,
) -> Result<Committed, String> {
    let mut project = project::load(Path::new(&project))?;
    let main = project.ledger_path();
    let ledger = ledger::load(&main);
    accounts::writable(&ledger)?;
    let today = chrono::Local::now().date_naive();
    let settings = &mut project.settings;
    settings.imports = with_import(
        std::mem::take(&mut settings.imports),
        &month,
        today,
        &files,
        &no_file,
    );
    settings.rules = rules.unwrap_or(std::mem::take(&mut settings.rules));
    let mut notes = commit(&main, &ledger, &join_picked(files), &openings)?;
    // Not an error: the transactions are written, and a retry would import them twice.
    if let Err(e) = project::save(&project) {
        notes.push(format!("rules and imported month not saved: {e}"));
    }
    Ok(Committed {
        ledger: ledger::load(&main),
        notes,
    })
}

/// The ledger's accounts that an import opens earlier, on the first of its month: beancount
/// refuses entries before an account's `open`.
fn opened_earlier(ledger: &Ledger, files: &[ImportFile], openings: &[Balance]) -> Vec<Open> {
    let rows = files.iter().flat_map(|f| &f.txns).flat_map(|t| {
        let skipped = (!t.is_balanced()).then_some(UNCATEGORIZED);
        let accounts = t.postings.iter().map(|p| p.account.as_str()).chain(skipped);
        accounts.map(|account| (account, t.date))
    });
    let balances = files.iter().flat_map(|f| &f.balances);
    let balances = balances.map(|b| (b.account.as_str(), closed_day(b)));
    let openings = openings.iter().filter(|b| !b.amount.number.is_zero());
    let openings =
        openings.flat_map(|b| [(b.account.as_str(), b.date), (OPENING_BALANCES, b.date)]);
    let mut used: HashMap<&str, NaiveDate> = HashMap::new();
    for (account, date) in rows.chain(balances).chain(openings) {
        let first = used.entry(account).or_insert(date);
        *first = date.min(*first);
    }
    ledger
        .opens
        .iter()
        .filter_map(|open| {
            let date = first_of_month(*used.get(open.account.as_str())?);
            (open.date > date).then(|| Open {
                date,
                ..open.clone()
            })
        })
        .collect()
}

fn commit(
    main: &Path,
    ledger: &Ledger,
    files: &[ImportFile],
    openings: &[Balance],
) -> Result<Vec<String>, String> {
    let mut notes = archive(main, ledger, files).map_err(|e| e.to_string())?;

    // Before the journals: after a failure, a retry finds them and doesn't ask again.
    let moved = opened_earlier(ledger, files, openings);
    let undo = accounts::write(main, ledger, &moved, openings)?;
    notes.extend(
        moved
            .iter()
            .map(|o| format!("{} now opens on {}", o.account, o.date)),
    );
    notes.extend(openings.iter().map(|b| {
        let Balance {
            date,
            account,
            amount,
        } = b;
        match amount.number.is_zero() {
            true => format!("{account} starts from zero on {date}"),
            false => format!("{account} starts with {amount} on {date}"),
        }
    }));
    match write_entries(main, ledger, files) {
        Ok(written) => Ok([notes, written].concat()),
        Err(e) => Err(match undo.restore() {
            Ok(()) => e.to_string(),
            Err(undoing) => format!("{e}; undoing the change failed: {undoing}"),
        }),
    }
}

/// Copies the files to the documents folder.
fn archive(main: &Path, ledger: &Ledger, files: &[ImportFile]) -> std::io::Result<Vec<String>> {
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
    Ok(notes)
}

fn write_entries(
    main: &Path,
    ledger: &Ledger,
    files: &[ImportFile],
) -> std::io::Result<Vec<String>> {
    let mut notes = vec![];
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
            entries.push((t.date, t.date, t.to_beancount()));
        }
        entries.extend(
            f.balances
                .iter()
                .map(|b| (b.date, closed_day(b), b.to_beancount())),
        );
        entries.extend(f.prices.iter().map(|p| (p.date, p.date, p.to_beancount())));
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

/// Append entries (date, day whose month file they go in, text) to
/// `journals/YYYY/YYYY-MM.beancount` (next to the main ledger), sorted by
/// date, one append per month. A new month file gets its
/// `include` appended to the main ledger unless it already has it (checked
/// on the text, so a month file whose include failed gets it next time).
fn write_journals(
    main: &Path,
    mut entries: Vec<(NaiveDate, NaiveDate, String)>,
) -> std::io::Result<()> {
    entries.sort_by_key(|e| e.0);
    let mut months: BTreeMap<String, String> = BTreeMap::new();
    for (_, d, text) in entries {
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
            accounts: vec![],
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
        commit(&main, &known, std::slice::from_ref(&f), &[]).unwrap();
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
            &[],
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
    fn closing_balance_goes_in_the_month_it_closes() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("ledger.beancount");
        std::fs::write(&main, "").unwrap();
        let src = dir.path().join("in.csv");
        std::fs::write(&src, "a,b\n").unwrap();
        let date = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).unwrap();
        for (last_day, closing, month) in [
            (date(2026, 10, 31), date(2026, 11, 1), "2026-10"),
            (date(2026, 12, 31), date(2027, 1, 1), "2026-12"),
        ] {
            let mut f = file(&src, vec![txn(last_day, -500, 2)]);
            f.balances[0].date = closing;
            commit(&main, &Ledger::default(), &[f], &[]).unwrap();
            let journal = dir.path().join(format!("journals/2026/{month}.beancount"));
            assert_eq!(
                std::fs::read_to_string(journal).unwrap(),
                format!(
                    "{last_day} ! \"row -500\"\n  Assets:Bank  -5 CAD\n  Expenses:Uncategorized\n\n\
                     {closing} balance Assets:Bank  12.34 CAD\n"
                )
            );
        }
        assert_eq!(
            std::fs::read_to_string(&main).unwrap(),
            "include \"journals/2026/2026-10.beancount\"\n\ninclude \"journals/2026/2026-12.beancount\"\n"
        );
        assert!(!dir.path().join("journals/2026/2026-11.beancount").exists());
        assert!(!dir.path().join("journals/2027").exists());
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
        statement_files(root, Some(&root.join("documents")), &mut out).unwrap();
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
    const MONTH: &str = "2026-03";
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
        // Its 300 deposit is joined with the chequing withdrawal.
        ("statement_12345678_CAD_2026-03-01_2026-03-31.csv", 3, 0),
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
        prepare_import(project.into(), MONTH.into(), paths).unwrap()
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
        let joined = Transfer {
            date: d(3, 2),
            later_date: d(3, 2),
            from: CHEQUING.into(),
            to: WISE.into(),
            amount: cad(30000),
        };
        assert_eq!(prepared.transfers, [joined]);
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

        let ledger = commit_import(
            project.clone(),
            MONTH.into(),
            prepared.files,
            vec![],
            vec![],
            None,
        )
        .unwrap()
        .ledger;
        assert!(ledger.errors.is_empty(), "{:?}", ledger.errors);
        assert_eq!((ledger.txns.len(), ledger.prices.len()), (26, 1));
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
    fn commit_saves_the_rules() {
        let (dir, project) = march_project();
        let rule = |description: &str| Rule {
            payee: String::new(),
            description: description.into(),
            account: "Expenses:Fees".into(),
        };
        let commit = |name, rules| {
            let prepared = drop_files(&project, [name]);
            let committed = commit_import(
                project.clone(),
                MONTH.into(),
                prepared.files,
                vec![],
                vec![],
                rules,
            )
            .unwrap();
            (committed.ledger.txns.len(), committed.notes)
        };
        let saved = || drop_files(&project, []).rules;
        assert_eq!(saved(), []);
        commit(MARCH[0].0, Some(vec![rule("a")]));
        assert_eq!(saved(), [rule("a")]);
        let (before, _) = commit(MARCH[4].0, None);
        assert_eq!(saved(), [rule("a")]);

        // A folder where the temp file goes makes the save fail.
        std::fs::create_dir(dir.path().join("t.beancount.tmp")).unwrap();
        let (after, notes) = commit(MARCH[5].0, Some(vec![rule("b")]));
        assert!(after > before);
        let note = notes.last().unwrap();
        assert!(
            note.starts_with("rules and imported month not saved: "),
            "{note}"
        );
        assert_eq!(saved(), [rule("a")]);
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
        commit_import(
            project.clone(),
            MONTH.into(),
            prepared.files,
            vec![],
            vec![],
            None,
        )
        .unwrap();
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
    fn a_starting_balance_is_not_a_deposit() {
        let (dir, project) = march_project();
        let opening = "2026-03-02 * \"Starting balance\"\n  Assets:Scotia:Chequing  1850 CAD\n  Equity:Opening-Balances  -1850 CAD\n";
        ledger::append(&dir.path().join("ledger.beancount"), opening).unwrap();
        let prepared = drop_files(&project, MARCH.map(|(name, ..)| name));
        assert!(prepared.checklist.iter().all(|c| c.problems.is_empty()));
        assert_eq!(rows(&prepared), MARCH);
    }

    #[test]
    fn prepare_keeps_the_month_and_reports_unreadable_files() {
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
        assert_eq!(
            rows(&prepared),
            [
                ("statement_12345678_CAD_2026-03-15_2026-04-15.csv", 2, 0),
                (
                    "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-15-overlap.csv",
                    2,
                    0
                ),
                ("scotia-visa.csv", 5, 0)
            ]
        );
        let balances = prepared.files.iter().flat_map(|f| &f.balances);
        let dates: Vec<NaiveDate> = balances.map(|b| b.date).collect();
        assert_eq!(dates, [d(3, 29), d(3, 21)]);
        assert_eq!(prepared.unrecognized.len(), 1);
        assert!(prepared.unrecognized[0].ends_with("unknown.csv"));
        assert_eq!(prepared.errors.len(), 1);
        assert!(prepared.errors[0].contains("truncated.pdf: unreadable PDF"));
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

    const CHEQUING: &str = "Assets:Scotia:Chequing";
    const VISA: &str = "Liabilities:Scotia:Visa";
    const WISE: &str = "Assets:Wise:CAD";
    const TFSA: &str = "Assets:WS:TFSA:Cash";

    fn cad(cents: i64) -> Amount {
        Amount::new(Decimal::new(cents, 2), "CAD")
    }

    /// A temporary project whose files are given as rows.
    struct Books {
        dir: tempfile::TempDir,
        project: String,
    }

    impl Books {
        fn new() -> Self {
            let (dir, project) = march_project();
            Books { dir, project }
        }

        fn ledger(&self) -> Ledger {
            ledger::load(&self.dir.path().join("ledger.beancount"))
        }

        /// One file per account, with its (date, cents) rows.
        fn prepare(&self, files: &[(&str, &[(NaiveDate, i64)])]) -> (Vec<ImportFile>, usize) {
            let row = |account: &str, date, cents| Txn {
                postings: vec![Posting::new(account, Some(cad(cents)))],
                ..txn(date, cents, 2)
            };
            let extracted = files.iter().map(|(account, rows)| {
                let rows = rows.iter().map(|(date, cents)| row(account, *date, *cents));
                (*account, rows.collect())
            });
            self.prepare_txns(extracted.collect())
        }

        fn prepare_txns(&self, files: Vec<(&str, Vec<Txn>)>) -> (Vec<ImportFile>, usize) {
            let extracted = files.into_iter().map(|(account, txns)| {
                let path = self.dir.path().join(account.replace(':', "-"));
                std::fs::write(&path, "x").unwrap();
                let extracted = Extracted {
                    account: account.into(),
                    importer: "test".into(),
                    txns,
                    balances: vec![],
                    prices: vec![],
                    latest: d(3, 31),
                };
                (path.to_string_lossy().into(), extracted)
            });
            let (files, transfers) = new_rows(extracted.collect(), &self.ledger());
            (files, transfers.len())
        }

        fn commit(&self, files: Vec<ImportFile>) -> Ledger {
            let ledger = commit_import(
                self.project.clone(),
                MONTH.into(),
                files,
                vec![],
                vec![],
                None,
            )
            .unwrap()
            .ledger;
            assert!(ledger.errors.is_empty(), "{:?}", ledger.errors);
            ledger
        }
    }

    /// New rows of each file.
    fn left(files: &[ImportFile]) -> Vec<usize> {
        files.iter().map(|f| f.txns.len()).collect()
    }

    /// The row with `account` picked, as the categorize page does it.
    fn pick(files: &mut [ImportFile], file: usize, row: usize, account: &str) {
        let choices = &files[file].accounts[row];
        assert!(choices.iter().any(|a| a == account), "{choices:?}");
        let postings = &mut files[file].txns[row].postings;
        postings.push(Posting::new(account, None));
    }

    #[test]
    fn transfers_pair_within_three_days() {
        let books = Books::new();
        let pairs = |visa_day, cents| {
            let visa = [(d(3, visa_day), cents)];
            let files = [(CHEQUING, &[(d(3, 10), -5000)][..]), (VISA, &visa[..])];
            books.prepare(&files).1
        };
        assert_eq!(
            [10, 13, 7, 14, 6].map(|day| pairs(day, 5000)),
            [1, 1, 1, 0, 0]
        );
        assert_eq!((pairs(10, 5001), pairs(10, -5000)), (0, 0));
        let zero = [(d(3, 10), 0)];
        assert_eq!(books.prepare(&[(CHEQUING, &zero), (VISA, &zero)]).1, 0);
        let same_account = [(d(3, 10), 100), (d(3, 10), -100)];
        assert_eq!(books.prepare(&[(CHEQUING, &same_account)]).1, 0);

        let mut dollars = txn(d(3, 10), 5000, 2);
        dollars.postings = vec![Posting::new(
            VISA,
            Some(Amount::new(Decimal::new(5000, 2), "USD")),
        )];
        let mut withdrawal = txn(d(3, 10), -5000, 2);
        withdrawal.postings[0].account = CHEQUING.into();
        let files = vec![(CHEQUING, vec![withdrawal]), (VISA, vec![dollars])];
        assert_eq!(books.prepare_txns(files).1, 0);
    }

    #[test]
    fn transfer_is_written_once_from_its_earlier_row() {
        let books = Books::new();
        let mut top_up = txn(d(3, 10), 20000, 2);
        top_up.meta = BTreeMap::from([("wise-id".into(), "1".into())]);
        top_up.postings = vec![
            Posting::new(WISE, Some(cad(20000))),
            Posting::new("Expenses:Fees", Some(cad(62))),
        ];
        let mut withdrawal = txn(d(3, 12), -20062, 2);
        withdrawal.meta = BTreeMap::from([("wise-id".into(), "taken".into())]);
        withdrawal.postings[0] = Posting::new(CHEQUING, Some(cad(-20062)));
        let files = vec![(CHEQUING, vec![withdrawal]), (WISE, vec![top_up.clone()])];
        let (prepared, transfers) = books.prepare_txns(files.clone());
        assert_eq!((left(&prepared), transfers), (vec![0, 1], 1));
        assert_eq!(prepared[1].needs_account, [false]);
        assert_eq!(prepared[1].accounts, [Vec::<String>::new()]);
        let merged = &prepared[1].txns[0];
        assert_eq!(
            (merged.date, &merged.narration),
            (d(3, 10), &top_up.narration)
        );
        assert_eq!(merged.meta["wise-id"], "1");
        assert_eq!(merged.meta[TRANSFER_DATE], "2026-03-12");
        assert_eq!(merged.postings.len(), 3);
        assert_eq!(books.commit(prepared).txns.len(), 1);
        // Both sides are found again, each on its own date.
        let (again, transfers) = books.prepare_txns(files);
        assert_eq!((left(&again), transfers), (vec![0, 0], 0));

        // It is settled: an equal payment two days later is another one.
        let (later, _) = books.prepare(&[(CHEQUING, &[(d(3, 12), -20062), (d(3, 14), -20062)])]);
        assert_eq!(left(&later), [1]);
        // Also in a file without the settled row.
        let (later, _) = books.prepare(&[(CHEQUING, &[(d(3, 14), -20062)])]);
        assert_eq!(left(&later), [1]);
    }

    #[test]
    fn transfers_pair_one_to_one() {
        let books = Books::new();
        let twice = |cents| [(d(3, 10), cents), (d(3, 10), cents)];
        let (files, transfers) = books.prepare(&[(CHEQUING, &twice(-700)), (VISA, &twice(700))]);
        assert_eq!((left(&files), transfers), (vec![2, 0], 2));
        // The closest withdrawal wins, whatever its place.
        let withdrawals = [(d(3, 9), -700), (d(3, 10), -700)];
        let (files, transfers) =
            books.prepare(&[(CHEQUING, &withdrawals), (VISA, &[(d(3, 11), 700)])]);
        assert_eq!((left(&files), transfers), (vec![2, 0], 1));
        assert_eq!(files[0].needs_account, [true, false]);
        // Visa has a file, and no row left to match.
        assert!(!files[0].accounts[0].contains(&VISA.to_string()));
    }

    #[test]
    fn ambiguous_transfer_is_joined_once_picked() {
        let rows: [(&str, &[(NaiveDate, i64)]); 3] = [
            (CHEQUING, &[(d(3, 10), -700)]),
            (VISA, &[(d(3, 11), 700)]),
            (WISE, &[(d(3, 11), 700)]),
        ];
        // The (file, account) picks of the user.
        let picks: [&[(usize, &str)]; 3] =
            [&[(0, VISA)], &[(1, CHEQUING)], &[(0, VISA), (1, CHEQUING)]];
        for picked in picks {
            let books = Books::new();
            let (mut files, transfers) = books.prepare(&rows);
            assert_eq!((left(&files), transfers), (vec![1, 1, 1], 0));
            assert!(files[0].accounts[0].contains(&WISE.to_string()));
            assert!(!files[1].accounts[0].contains(&WISE.to_string()));
            for (file, account) in picked {
                pick(&mut files, *file, 0, account);
            }
            assert_eq!(picked_transfers(files.clone()), [[(0, 0), (1, 0)]]);
            let ledger = books.commit(files);
            assert_eq!(ledger.txns.len(), 2, "{picked:?}");
            assert_eq!(ledger.txns[0].meta[TRANSFER_DATE], "2026-03-11");
            assert_eq!(left(&books.prepare(&rows).0), [0, 0, 0]);
        }
        // Picks on both rows win over an uncategorized row before them.
        let books = Books::new();
        let withdrawals = [(d(3, 10), -700), (d(3, 10), -700)];
        let (mut files, _) = books.prepare(&[(CHEQUING, &withdrawals), rows[1], rows[2]]);
        pick(&mut files, 0, 1, VISA);
        pick(&mut files, 1, 0, CHEQUING);
        assert_eq!(picked_transfers(files.clone()), [[(0, 1), (1, 0)]]);
        let ledger = books.commit(files);
        let on_visa = |t: &&Txn| t.postings.iter().any(|p| p.account == VISA);
        assert_eq!(ledger.txns.iter().filter(on_visa).count(), 1);
        // Given another category, the Visa row is no longer the other side.
        let books = Books::new();
        let (mut files, _) = books.prepare(&rows);
        pick(&mut files, 0, 0, VISA);
        pick(&mut files, 1, 0, SALARY);
        assert!(picked_transfers(files.clone()).is_empty());
        assert_eq!(books.commit(files).txns.len(), 3);
    }

    #[test]
    fn picked_transfer_hides_its_row_in_the_next_month() {
        let books = Books::new();
        let (mut files, _) = books.prepare(&[(CHEQUING, &[(d(3, 31), -700)]), (VISA, &[])]);
        pick(&mut files, 0, 0, VISA);
        books.commit(files);
        let april: [(&str, &[(NaiveDate, i64)]); 1] = [(VISA, &[(d(4, 3), 700), (d(4, 2), 700)])];
        let (files, _) = books.prepare(&april[..]);
        assert_eq!((left(&files), files[0].duplicates), (vec![1], 1));
        assert_eq!(files[0].txns[0].date, d(4, 3), "the closest is hidden");
        books.commit(files);
        let (files, _) = books.prepare(&april[..]);
        assert_eq!((left(&files), files[0].duplicates), (vec![0], 2));

        // A leg that a file already has exactly is not used a second time.
        let march: [(&str, &[(NaiveDate, i64)]); 1] = [(VISA, &[(d(3, 31), 700), (d(3, 30), 700)])];
        assert_eq!(left(&books.prepare(&march).0), [1]);
        // An ordinary purchase never hides a later one.
        let purchase = |day| [(d(4, day), -900)];
        books.commit(books.prepare(&[(VISA, &purchase(10))]).0);
        assert_eq!(left(&books.prepare(&[(VISA, &purchase(12))]).0), [1]);
    }

    #[test]
    fn salary_deposit_is_not_a_transfer() {
        let (_dir, project) = march_project();
        let deposit = "Pay Date 2026-03-02.pdf";
        let prepared = drop_files(&project, [deposit]);
        let stub = prepared.files[0].txns[0].clone();
        let books = Books::new();
        let other = Txn {
            postings: vec![Posting::new(VISA, Some(cad(-185000)))],
            ..stub.clone()
        };
        let files = vec![(SALARY, vec![stub.clone()]), (VISA, vec![other])];
        let (files, transfers) = books.prepare_txns(files);
        assert_eq!(transfers, 0);
        assert_eq!(files[0].txns, [stub]);
    }

    #[test]
    fn dropdown_offers_what_statements_cannot_settle() {
        let books = Books::new();
        let more = "\n2026-01-01 open Assets:Cash\n\
                    2026-01-01 open Assets:Dollars  USD\n\
                    2026-01-01 open Assets:Desjardins:GRSP:Cash  CAD\n\
                    2026-01-01 open Equity:Opening\n\
                    2026-01-01 open Expenses:Food\n";
        ledger::append(&books.dir.path().join("accounts.beancount"), more).unwrap();
        let days = [3, 4, 28, 29].map(|day| (d(3, day), -900));
        let (files, _) = books.prepare(&[(CHEQUING, &days), (VISA, &[])]);
        let always = [SALARY, "Assets:Cash", "Expenses:Food"];
        let sorted = |accounts: &[&str]| {
            let mut accounts: Vec<String> = accounts.iter().map(|a| a.to_string()).collect();
            accounts.sort();
            accounts
        };
        let offered = |row: usize| {
            let accounts: Vec<&str> = files[0].accounts[row].iter().map(|a| a.as_str()).collect();
            sorted(&accounts)
        };
        // Accounts with an importer but no file in this import.
        let no_file = [WISE, TFSA, "Assets:Later"];
        let inside = sorted(&[&always[..], &no_file].concat());
        let near_end = sorted(&[&always[..], &no_file, &[VISA]].concat());
        assert_eq!((offered(1), offered(2)), (inside.clone(), inside));
        assert_eq!((offered(0), offered(3)), (near_end.clone(), near_end));
    }

    fn inspect(dir: &Path, files: &[(&str, &str)]) -> Inspected {
        for (fixture, name) in files {
            std::fs::copy(format!("tests/fixtures/{fixture}"), dir.join(name)).unwrap();
        }
        inspect_statements(vec![dir.to_string_lossy().into()])
    }

    fn inspect_fixtures(names: &[&str]) -> Inspected {
        inspect_statements(
            names
                .iter()
                .map(|n| format!("tests/fixtures/{n}"))
                .collect(),
        )
    }

    const MARCH_CHEQUING: &str = "scotia-chequing_7350_031426.csv";

    #[test]
    fn inspect_groups_files_by_account() {
        let dir = tempfile::tempdir().unwrap();
        let other_card = std::fs::read_to_string("tests/fixtures/scotia-visa.csv").unwrap();
        let other_card = other_card.replace("4821", "1111");
        std::fs::write(dir.path().join("z-visa.csv"), other_card).unwrap();
        std::fs::write(dir.path().join("unknown.csv"), "a,b").unwrap();
        let found = inspect(
            dir.path(),
            &[
                (MARCH_CHEQUING, MARCH_CHEQUING),
                ("scotia-chequing_7350_032126-overlap.csv", "s_7350_2.csv"),
                (MARCH_CHEQUING, "renamed.csv"),
                ("scotia-visa.csv", "a-visa.csv"),
                (
                    "statement_12345678_CAD_2026-03-15_2026-04-15.csv",
                    "statement_12345678_CAD_2026-03-15_2026-04-15.csv",
                ),
            ],
        );
        let lines: Vec<(&str, &str, usize)> = found
            .statements
            .iter()
            .map(|s| (s.id.as_str(), s.open.account.as_str(), s.files.len()))
            .collect();
        assert_eq!(
            lines,
            [
                ("scotia-visa 4821 CAD", "Liabilities:Scotia:Visa", 1),
                ("scotia-chequing 7350 CAD", "Assets:Scotia:Chequing", 2),
                ("wise CAD", "Assets:Wise:CAD", 1),
                ("scotia-visa 1111 CAD", "Liabilities:Scotia:Visa-1111", 1),
            ]
        );
        let months = &found.statements[2].files[0].months;
        assert_eq!(*months, ["2026-03", "2026-04"]);
        // Rows that both files have are there once.
        assert_eq!(found.statements[1].txns.len(), 8);
        assert_eq!(found.statements[1].open.date, d(3, 2));
        assert!(found.unrecognized[0].ends_with("unknown.csv"));
        assert!(found.errors[0].path.ends_with("renamed.csv"));
        assert!(found.errors[0].message.contains("original name"));
        assert_eq!((found.unrecognized.len(), found.errors.len()), (1, 1));
    }

    #[test]
    fn inspect_matches_a_pay_stub_with_its_deposit() {
        let stub = "Pay Date 2026-03-16.pdf";
        let salary = |names: &[&str]| {
            let found = inspect_fixtures(names);
            let mut salary = found.statements.into_iter();
            let meta = salary
                .find(|s| s.id.starts_with(PAY_STUBS))
                .unwrap()
                .open
                .meta;
            (meta["deposit-account"].clone(), meta["bank-payee"].clone())
        };
        let pair = |account: &str, payee: &str| (account.to_string(), payee.to_string());
        assert_eq!(
            salary(&[stub, "scotia-chequing_7350_032126-overlap.csv"]),
            pair("Assets:Scotia:Chequing", "Northwind Corp")
        );
        // Its deposit is 2 weeks away.
        assert_eq!(
            salary(&[stub, MARCH_CHEQUING]),
            pair("Assets:Scotia:Chequing", "")
        );
        assert_eq!(salary(&[stub]), pair("Assets:Bank:Chequing", ""));
        // A deposit with its stub needs no category.
        let found = inspect_fixtures(&["Pay Date 2026-03-02.pdf", MARCH_CHEQUING]);
        assert!(found.statements[0].txns.is_empty());
        assert_eq!(found.statements[1].txns.len(), 5);
    }

    #[test]
    fn inspect_calculates_starting_balances() {
        let balances = |names: &[&str]| -> Vec<Option<String>> {
            let found = inspect_fixtures(names);
            let balances = found.statements.into_iter().map(|s| s.starting_balance);
            balances.map(|b| b.map(|b| b.to_string())).collect()
        };
        assert_eq!(
            balances(&[
                "scotia-chequing_7350_032126-overlap.csv",
                MARCH_CHEQUING,
                "statement_12345678_CAD_2026-03-01_2026-03-31.csv",
                "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-15-overlap.csv",
                "scotia-visa.csv",
                "desjardins-2026-03.pdf",
            ]),
            [
                Some("1200 CAD"),
                Some("0 CAD"),
                Some("759.04 CAD"),
                None,
                None
            ]
            .map(|b| b.map(String::from))
        );
    }

    #[test]
    fn other_months_are_skipped() {
        let (_dir, project) = march_project();
        let april = |names: &[&str]| {
            let paths = names
                .iter()
                .map(|n| format!("tests/fixtures/{n}"))
                .collect();
            prepare_import(project.clone(), "2026-04".into(), paths).unwrap()
        };
        let prepared = april(&[MARCH[0].0, STUBS[0]]);
        assert!(prepared.files.is_empty());
        let months: Vec<&[String]> = prepared.skipped.iter().map(|f| &f.months[..]).collect();
        assert_eq!(months, [["2026-03"], ["2026-03"]]);
        for account in [CHEQUING, SALARY] {
            let item = item(&prepared, account);
            assert_eq!((item.files, item.problems.len()), (0, 0));
        }
    }

    /// A Scotia chequing file with these (date, cents) rows, oldest first, from `start` cents.
    fn chequing_file(dir: &Path, name: &str, start: i64, rows: &[(NaiveDate, i64)]) -> String {
        let mut balance = start;
        let mut lines: Vec<String> = vec![];
        for (date, cents) in rows {
            balance += cents;
            let [amount, total] = [*cents, balance].map(|n| Decimal::new(n, 2));
            lines.insert(0, format!(",{date},row,,,{amount},{total}\n"));
        }
        let header = "Filter,Date,Description,Sub-description,Type of Transaction,Amount,Balance\n";
        write(
            dir,
            &format!("{name}_7350_1.csv"),
            &(header.to_string() + &lines.concat()),
        )
    }

    fn visa_file(dir: &Path, name: &str, rows: &[(NaiveDate, i64)]) -> String {
        let header = std::fs::read_to_string("tests/fixtures/scotia-visa.csv").unwrap();
        let header = header.lines().next().unwrap().to_string() + "\n";
        let rows = rows.iter().map(|(date, cents)| {
            let amount = Decimal::new(-cents, 2);
            format!(",{date},row,,posted,Debit,{amount},\"************4821\"\n")
        });
        write(dir, name, &(header + &rows.collect::<String>()))
    }

    fn write(dir: &Path, name: &str, text: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_string_lossy().into_owned()
    }

    impl Books {
        fn prepare_month(&self, month: &str, paths: &[&String]) -> Prepared {
            let paths = paths.iter().map(|p| p.to_string()).collect();
            prepare_import(self.project.clone(), month.into(), paths).unwrap()
        }

        /// Imports the month with the opening balances that were offered.
        fn import_month(&self, month: &str, paths: &[&String]) -> Ledger {
            let prepared = self.prepare_month(month, paths);
            let openings = prepared.checklist.iter().filter_map(|c| match &c.opening {
                Some(OpeningCheck::Move { opening } | OpeningCheck::Start { opening, .. }) => {
                    Some(opening.clone())
                }
                _ => None,
            });
            self.import_with(month, paths, openings.collect())
        }

        fn import_with(&self, month: &str, paths: &[&String], openings: Vec<Balance>) -> Ledger {
            let prepared = self.prepare_month(month, paths);
            for c in &prepared.checklist {
                assert!(c.problems.is_empty(), "{month}: {c:?}");
            }
            let project = self.project.clone();
            let ledger = commit_import(
                project,
                month.into(),
                prepared.files,
                vec![],
                openings,
                None,
            )
            .unwrap()
            .ledger;
            assert!(ledger.errors.is_empty(), "{:?}", ledger.errors);
            ledger
        }

        fn append(&self, file: &str, text: &str) {
            ledger::append(&self.dir.path().join(file), text).unwrap();
        }
    }

    /// (date, cents) of an opening balance.
    fn opening_of(ledger: &Ledger, account: &str) -> Option<(NaiveDate, Decimal)> {
        let opening = ledger.opening(account)?;
        assert_eq!(opening.problem, None);
        Some((opening.date, opening.amount.as_ref()?.number))
    }

    fn balance_of(account: &str, date: NaiveDate, cents: i64) -> Balance {
        Balance {
            date,
            account: account.into(),
            amount: cad(cents),
        }
    }

    /// As beancount checks them.
    fn assert_balanced(ledger: &Ledger) {
        for b in &ledger.balances {
            let before = ledger.txns.iter().filter(|t| t.date < b.date);
            let total: Decimal = before
                .flat_map(|t| t.postings.iter().map(move |p| (t, p)))
                .filter(|(_, p)| p.account == b.account)
                .map(|(t, p)| p.amount.clone().or_else(|| inferred(t, p)?.amount).unwrap())
                .map(|a| a.number)
                .sum();
            assert_eq!(total, b.amount.number, "{b:?}");
        }
    }

    /// Skipped when bean-check isn't installed (CI).
    fn bean_check(main: &Path) {
        if let Ok(check) = std::process::Command::new("bean-check").arg(main).output() {
            let errors = String::from_utf8_lossy(&check.stderr);
            assert!(check.status.success(), "{errors}");
        }
    }

    /// July to December, from 0, without rows in September.
    const HALF_YEAR: [(u32, i64); 7] = [
        (7, 100_000),
        (8, -20_000),
        (10, 50_000),
        (11, -30_000),
        (11, 5_000),
        (12, -10_000),
        (12, 4_000),
    ];

    #[test]
    fn a_six_month_file_from_december_back_to_july() {
        let books = Books::new();
        // As a new project: everything opens in December.
        let accounts = ACCOUNTS.replace("2026-01-01", "2026-12-01")
            + "2026-12-01 open Expenses:Uncategorized\n2026-12-01 open Expenses:Unused\n";
        write(books.dir.path(), "accounts.beancount", &accounts);
        let rows = HALF_YEAR.map(|(month, cents)| (d(month, 5), cents));
        let file = &chequing_file(books.dir.path(), "half", 0, &rows);

        let prepared = books.prepare_month("2026-12", &[file]);
        assert_eq!(rows_of(&prepared), [2]);
        assert_eq!(
            item(&prepared, CHEQUING).opening,
            Some(OpeningCheck::Start {
                opening: balance_of(CHEQUING, d(12, 1), 105_000),
                current: cad(0),
                earlier_month: Some("2026-07".into()),
            })
        );
        let ledger = books.import_month("2026-12", &[file]);
        assert_balanced(&ledger);
        assert!(ledger.opens.iter().any(|o| o.account == OPENING_BALANCES));
        // October needs November first.
        let october = books.prepare_month("2026-10", &[file]);
        assert_eq!(
            item(&october, CHEQUING).problems,
            ["import November 2026 first"]
        );

        for (month, number, opening) in [
            ("2026-11", 11, Some(130_000)),
            ("2026-10", 10, Some(80_000)),
        ] {
            let ledger = books.import_month(month, &[file]);
            let opening = opening.map(|cents| (d(number, 1), Decimal::new(cents, 2)));
            assert_eq!(opening_of(&ledger, CHEQUING), opening);
            assert_balanced(&ledger);
            let open = |account: &str| {
                let mut opens = ledger.opens.iter();
                opens.find(|o| o.account == account).unwrap().date
            };
            for account in [CHEQUING, OPENING_BALANCES, UNCATEGORIZED] {
                assert_eq!(open(account), d(number, 1), "{account}");
            }
            for account in [VISA, "Expenses:Unused"] {
                assert_eq!(open(account), d(12, 1), "{account}");
            }
        }
        bean_check(&books.dir.path().join("ledger.beancount"));

        // Nothing in September, so its file is there and August is next.
        let september = books.prepare_month("2026-09", &[file]);
        let chequing = item(&september, CHEQUING);
        assert_eq!((chequing.files, chequing.problems.len()), (1, 0));
        assert_eq!(chequing.opening, None);
        assert_eq!(rows_of(&september), [0]);
        books.import_month("2026-08", &[file]);
        let ledger = books.import_month("2026-07", &[file]);
        assert_eq!(opening_of(&ledger, CHEQUING), None);
        assert_balanced(&ledger);
        bean_check(&books.dir.path().join("ledger.beancount"));

        // All of it again: nothing new and nothing to say.
        for month in 7..=12 {
            let again = books.prepare_month(&format!("2026-{month:02}"), &[file]);
            assert_eq!(rows_of(&again), [0]);
            assert_eq!(item(&again, CHEQUING).opening, None);
        }
    }

    fn rows_of(prepared: &Prepared) -> Vec<usize> {
        prepared.files.iter().map(|f| f.txns.len()).collect()
    }

    #[test]
    fn a_first_import_from_zero_says_nothing() {
        let books = Books::new();
        let file = &chequing_file(books.dir.path(), "a", 0, &[(d(7, 5), 1_000)]);
        let prepared = books.prepare_month("2026-07", &[file]);
        assert_eq!(item(&prepared, CHEQUING).opening, None);
    }

    #[test]
    fn overlapping_files_need_one_opening_balance() {
        let books = Books::new();
        let dir = books.dir.path();
        let rows = [(d(7, 5), 1_000), (d(7, 15), 2_000), (d(7, 25), 4_000)];
        let first = &chequing_file(dir, "a", 500, &rows[..2]);
        let second = &chequing_file(dir, "b", 1_500, &rows[1..]);
        let prepared = books.prepare_month("2026-07", &[first, second]);
        assert_eq!(
            item(&prepared, CHEQUING).opening,
            Some(OpeningCheck::Start {
                opening: balance_of(CHEQUING, d(7, 1), 500),
                current: cad(0),
                earlier_month: None,
            })
        );
        assert_balanced(&books.import_month("2026-07", &[first, second]));
    }

    #[test]
    fn a_missing_month_in_between_is_a_warning() {
        let books = Books::new();
        let rows = [(d(7, 5), 1_000), (d(8, 5), 2_000), (d(9, 5), 4_000)];
        let file = &chequing_file(books.dir.path(), "a", 0, &rows);
        books.import_month("2026-07", &[file]);
        let september = books.prepare_month("2026-09", &[file]);
        let chequing = item(&september, CHEQUING);
        assert!(chequing.problems.is_empty());
        assert_eq!(
            chequing.opening,
            Some(OpeningCheck::Differs {
                difference: cad(2_000),
                last: Some(d(7, 5)),
            })
        );
    }

    #[test]
    fn the_month_before_must_end_as_the_ledger_starts() {
        let books = Books::new();
        let rows = [(d(7, 5), 1_000), (d(8, 5), 2_000)];
        let file = &chequing_file(books.dir.path(), "a", 500, &rows);
        let wrong = vec![balance_of(CHEQUING, d(8, 1), 1_400)];
        books.import_with("2026-08", &[file], wrong);
        let july = books.prepare_month("2026-07", &[file]);
        assert_eq!(
            item(&july, CHEQUING).problems,
            [
                "the closing balance of July 2026 is 15 CAD, but the next month starts with 14 CAD: correct the opening balance in Edit account"
            ]
        );
    }

    #[test]
    fn an_opening_balance_of_the_setup_moves_to_its_month() {
        // The setup dates it by the oldest file of any account, here in June.
        let books = Books::new();
        let rows = [(d(6, 5), 1_000), (d(7, 5), 2_000)];
        let file = &chequing_file(books.dir.path(), "a", 500, &rows);
        let setup = vec![balance_of(CHEQUING, d(6, 1), 1_500)];
        assert_balanced(&books.import_with("2026-07", &[file], setup));
        let ledger = books.import_month("2026-06", &[file]);
        assert_eq!(
            opening_of(&ledger, CHEQUING),
            Some((d(6, 1), Decimal::new(500, 2)))
        );
        assert_balanced(&ledger);
    }

    #[test]
    fn a_later_opening_balance_without_transactions_is_replaced() {
        let opening = "2026-09-01 * \"Starting balance\"\n  Assets:Scotia:Chequing  77 CAD\n  Equity:Opening-Balances\n";
        for start in [0, 500] {
            let books = Books::new();
            books.append(
                "accounts.beancount",
                "2026-01-01 open Equity:Opening-Balances\n",
            );
            books.append("ledger.beancount", opening);
            let file = &chequing_file(books.dir.path(), "a", start, &[(d(7, 5), 1_000)]);
            let ledger = books.import_month("2026-07", &[file]);
            let expected = (start > 0).then(|| (d(7, 1), Decimal::new(start, 2)));
            assert_eq!(opening_of(&ledger, CHEQUING), expected);
            assert_balanced(&ledger);
        }
    }

    #[test]
    fn an_opening_balance_written_by_hand_blocks() {
        let books = Books::new();
        let both = "2026-08-01 * \"All\"\n  Assets:Scotia:Chequing  15 CAD\n  Liabilities:Scotia:Visa  -5 CAD\n  Equity:Opening-Balances\n";
        books.append("ledger.beancount", both);
        let rows = [(d(7, 5), 1_000), (d(8, 5), 2_000)];
        let file = &chequing_file(books.dir.path(), "a", 500, &rows);
        // It is right for August.
        let august = books.prepare_month("2026-08", &[file]);
        let chequing = item(&august, CHEQUING);
        assert_eq!((chequing.problems.len(), &chequing.opening), (0, &None));
        books.import_month("2026-08", &[file]);
        let july = books.prepare_month("2026-07", &[file]);
        assert_eq!(
            item(&july, CHEQUING).problems,
            [
                "The opening balance of August 1, 2026 was written by hand. Change it in ledger.beancount."
            ]
        );
    }

    #[test]
    fn a_file_without_balances_asks_then_follows_the_month_after() {
        let books = Books::new();
        let rows = [
            (d(6, 5), -100),
            (d(7, 5), -1_000),
            (d(8, 5), -2_000),
            (d(8, 9), 500),
        ];
        let file = &visa_file(books.dir.path(), "visa.csv", &rows);
        let august = books.prepare_month("2026-08", &[file]);
        assert_eq!(
            item(&august, VISA).opening,
            Some(OpeningCheck::Ask {
                date: d(8, 1),
                currency: "CAD".into(),
            })
        );
        let owed = vec![balance_of(VISA, d(8, 1), -5_000)];
        books.import_with("2026-08", &[file], owed);
        let again = books.prepare_month("2026-08", &[file]);
        assert_eq!(item(&again, VISA).opening, None);
        let june = books.prepare_month("2026-06", &[file]);
        assert_eq!(item(&june, VISA).problems, ["import July 2026 first"]);
        let ledger = books.import_month("2026-07", &[file]);
        assert_eq!(
            opening_of(&ledger, VISA),
            Some((d(7, 1), Decimal::new(-4_000, 2)))
        );
    }

    #[test]
    fn a_failed_import_keeps_the_opening_balances() {
        let books = Books::new();
        let rows = [(d(7, 5), 1_000), (d(8, 5), 2_000)];
        let file = &chequing_file(books.dir.path(), "a", 500, &rows);
        books.import_month("2026-08", &[file]);
        let accounts = || std::fs::read_to_string(books.dir.path().join("accounts.beancount"));
        let before = accounts().unwrap();
        // A folder where the journal goes.
        let journal = books.dir.path().join("journals/2026/2026-07.beancount");
        std::fs::create_dir(&journal).unwrap();
        let july = books.prepare_month("2026-07", &[file]);
        let openings = vec![balance_of(CHEQUING, d(7, 1), 500)];
        assert!(
            commit_import(
                books.project.clone(),
                "2026-07".into(),
                july.files,
                vec![],
                openings,
                None
            )
            .is_err()
        );
        assert_eq!(accounts().unwrap(), before);
        std::fs::remove_dir(&journal).unwrap();
        assert_balanced(&books.import_month("2026-07", &[file]));
    }

    #[test]
    fn importing_a_month_again_merges_its_record() {
        let books = Books::new();
        let (files, _) = books.prepare(&[(CHEQUING, &[(d(3, 5), 100)])]);
        let named = |path: &str| ImportFile {
            path: path.into(),
            ..files[0].clone()
        };
        let record = |day, files: &[&str]| ImportRecord {
            day,
            files: files.iter().map(|name| name.to_string()).collect(),
        };
        let none = [VISA.to_string(), WISE.to_string()];
        let first = with_import(Imports::new(), MONTH, d(3, 20), &[named("/x/a.csv")], &none);
        let again = [named("/y/a.csv"), named("/y/b.csv")];
        let merged = with_import(first.clone(), MONTH, d(4, 2), &again, &none[..1]);
        let accounts = BTreeMap::from([
            (CHEQUING.into(), record(d(4, 2), &["a.csv", "b.csv"])),
            (VISA.into(), record(d(4, 2), &[])),
            (WISE.into(), record(d(3, 20), &[])),
        ]);
        assert_eq!(merged, Imports::from([(MONTH.into(), accounts)]));

        // Another month keeps this one. A tick keeps the files.
        let other = with_import(merged.clone(), "2026-04", d(5, 1), &[], &none);
        assert_eq!((other.len(), &other[MONTH]), (2, &merged[MONTH]));
        let ticked = with_import(merged, MONTH, d(5, 1), &[], &[CHEQUING.into()]);
        assert_eq!(
            ticked[MONTH][CHEQUING],
            record(d(5, 1), &["a.csv", "b.csv"])
        );
    }

    #[test]
    fn an_old_month_is_recorded_by_dropping_its_files_again() {
        let books = Books::new();
        let dir = books.dir.path();
        let bank = &chequing_file(dir, "bank", 500, &[(d(7, 5), 1_000), (d(8, 5), 2_000)]);
        let visa = &visa_file(dir, "visa.csv", &[(d(7, 6), -300), (d(8, 6), -400)]);
        let owed = balance_of(VISA, d(7, 1), -5_000);
        let start = balance_of(CHEQUING, d(7, 1), 500);
        books.import_with("2026-07", &[bank, visa], vec![start, owed]);
        books.import_with("2026-08", &[bank, visa], vec![]);

        // As if imported before months were recorded.
        let mut project = project::load(Path::new(&books.project)).unwrap();
        assert_eq!(project.settings.imports.len(), 2);
        project.settings.imports.clear();
        project::save(&project).unwrap();
        let written = || {
            [
                "ledger.beancount",
                "accounts.beancount",
                "journals/2026/2026-07.beancount",
                "journals/2026/2026-08.beancount",
            ]
            .map(|file| std::fs::read_to_string(dir.join(file)).unwrap())
        };
        let before = written();

        for month in ["2026-07", "2026-08"] {
            let prepared = books.prepare_month(month, &[bank, visa]);
            assert_eq!(rows_of(&prepared), [0, 0]);
            for account in [CHEQUING, VISA] {
                let item = item(&prepared, account);
                assert!(
                    item.problems.is_empty() && item.opening.is_none(),
                    "{item:?}"
                );
            }
            commit_import(
                books.project.clone(),
                month.into(),
                prepared.files,
                vec![WISE.into()],
                vec![],
                None,
            )
            .unwrap();
            let imports = project::load_imports(books.project.clone()).unwrap();
            let files: Vec<_> = imports[month]
                .iter()
                .map(|(account, record)| (account.as_str(), record.files.join(" ")))
                .collect();
            let expected = [
                (CHEQUING, "bank_7350_1.csv".into()),
                (WISE, String::new()),
                (VISA, "visa.csv".into()),
            ];
            assert_eq!(files, expected);
        }
        assert_eq!(written(), before);
    }

    #[test]
    fn the_starting_balance_is_before_the_first_month() {
        let dir = tempfile::tempdir().unwrap();
        let rows = [(d(7, 5), 1_000), (d(8, 5), 2_000)];
        let file = chequing_file(dir.path(), "a", 500, &rows);
        let found = inspect_statements(vec![file]);
        assert_eq!(found.statements[0].starting_balance, Some(cad(500)));
        assert_eq!(found.statements[0].files[0].months, ["2026-07", "2026-08"]);
    }
}
