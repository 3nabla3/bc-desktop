//! Minimal beancount reader: options, includes, open + metadata,
//! transactions' date/postings, balance, price. Writers: append, and block splicing.

use crate::import::{OPENING_BALANCES, holds_money, inferred, is_opening_balance};
use crate::model::{Amount, Balance, Cost, Open, Posting, Price, Txn};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Ends the error raised for an `open` outside `accounts.beancount`; writes are refused while one exists.
pub const MISPLACED_OPEN: &str = "every open must be in accounts.beancount";

#[derive(Debug, Default, Clone, Serialize)]
pub struct Ledger {
    /// `option "title"`.
    pub title: Option<String>,
    /// `option "operating_currency"` (may repeat).
    pub operating_currencies: Vec<String>,
    /// `option "documents"`, as written (relative to the main ledger file).
    pub documents: Option<String>,
    pub opens: Vec<Open>,
    pub txns: Vec<Txn>,
    pub balances: Vec<Balance>,
    pub prices: Vec<Price>,
    /// Parse errors, "file:line: message".
    pub errors: Vec<String>,
    /// File of each `open`, canonical, parallel to `opens`.
    #[serde(skip)]
    pub open_files: Vec<PathBuf>,
    /// Where each transaction starts, parallel to `txns`.
    #[serde(skip)]
    pub txn_places: Vec<Place>,
    /// At most one per account.
    pub openings: Vec<Opening>,
}

/// A canonical file and a line in it, from 0.
pub type Place = (PathBuf, usize);

/// What an account had before its first statement, written against `Equity:Opening-Balances`.
#[derive(Debug, Clone, Serialize)]
pub struct Opening {
    pub account: String,
    pub date: NaiveDate,
    /// None when it can't be told.
    pub amount: Option<Amount>,
    /// Why Beanbook can't edit it.
    pub problem: Option<String>,
    #[serde(skip)]
    pub place: Place,
}

impl Ledger {
    pub fn opening(&self, account: &str) -> Option<&Opening> {
        self.openings.iter().find(|o| o.account == account)
    }

    fn read_openings(&self, dir: &Path) -> Vec<Opening> {
        let mut by_account: BTreeMap<&str, Vec<(&Txn, &Place)>> = BTreeMap::new();
        let txns = self.txns.iter().zip(&self.txn_places);
        for (t, place) in txns.filter(|(t, _)| is_opening_balance(t)) {
            let accounts: HashSet<&str> = t.postings.iter().map(|p| p.account.as_str()).collect();
            for account in accounts.into_iter().filter(|a| holds_money(a)) {
                by_account.entry(account).or_default().push((t, place));
            }
        }
        by_account
            .into_iter()
            .filter_map(|(account, found)| {
                let (first, place) = found.iter().min_by_key(|(t, _)| t.date)?;
                let amounts: Option<Vec<Amount>> = found
                    .iter()
                    .flat_map(|(t, _)| t.postings.iter().map(move |p| (*t, p)))
                    .filter(|(_, p)| p.account == account)
                    .map(|(t, p)| p.amount.clone().or_else(|| inferred(t, p)?.amount))
                    .collect();
                let amount = amounts.and_then(|amounts| {
                    let currency = &amounts.first()?.currency;
                    let is_one = amounts.iter().all(|a| a.currency == *currency);
                    is_one.then(|| Amount::new(amounts.iter().map(|a| a.number).sum(), currency))
                });
                let is_simple = found.len() == 1
                    && first.postings.len() == 2
                    && first.postings.iter().any(|p| p.account == OPENING_BALANCES)
                    && first.postings.iter().all(|p| {
                        let currency = p.amount.as_ref().map(|a| &a.currency);
                        p.cost.is_none()
                            && p.price.is_none()
                            && currency.is_none_or(|c| {
                                amount.as_ref().is_some_and(|amount| amount.currency == *c)
                            })
                    });
                let date = first.date;
                let problem = (!is_simple || amount.is_none()).then(|| {
                    let file = place.0.strip_prefix(dir).unwrap_or(&place.0).display();
                    let date = date.format("%B %-d, %Y");
                    format!(
                        "The opening balance of {date} was written by hand. Change it in {file}."
                    )
                });
                Some(Opening {
                    account: account.into(),
                    date,
                    amount,
                    problem,
                    place: (*place).clone(),
                })
            })
            .collect()
    }
}

/// Parse `main` and every file it includes (recursively, globs not needed).
// No crate: beancount-parser stops a whole file at its first syntax error;
// this one reports the bad line and goes on. Unknown directives are skipped.
pub fn load(main: &Path) -> Ledger {
    let mut ledger = Ledger::default();
    let mut seen = HashSet::new();
    if let Err(e) = load_file(main, &mut ledger, &mut seen) {
        ledger.errors.push(format!("{}: {e}", main.display()));
    }
    let dir = main.parent().unwrap_or(Path::new("."));
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    // shortcut: a symlinked accounts.beancount canonicalizes elsewhere and is reported as misplaced; compare file identity if someone symlinks it.
    let accounts = dir.join("accounts.beancount");
    for (o, f) in ledger.opens.iter().zip(&ledger.open_files) {
        if *f != accounts {
            let f = f.strip_prefix(&dir).unwrap_or(f).display();
            let a = &o.account;
            ledger
                .errors
                .push(format!("{a} is opened in {f}; {MISPLACED_OPEN}"));
        }
    }
    ledger.openings = ledger.read_openings(&dir);
    ledger
}

/// Line-aligned byte ranges of `text`: a line that isn't indented starts a
/// block, the indented lines below it belong to it. They cover all of `text`.
pub fn blocks(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let end = at + line.len();
        match out.last_mut() {
            Some(b) if line.starts_with([' ', '\t']) => b.end = end,
            _ => out.push(at..end),
        }
        at = end;
    }
    out
}

/// Replace `path` with `text` via a temp file and a rename, so a crash never
/// leaves it half-written.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("beancount.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    if let Ok(m) = std::fs::metadata(path) {
        f.set_permissions(m.permissions())?;
    }
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// What indented lines attach to.
enum Cur {
    None,
    Open,
    Txn,
}

fn load_file(path: &Path, l: &mut Ledger, seen: &mut HashSet<PathBuf>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    // Cycle guard: a file already read is skipped.
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !seen.insert(canonical.clone()) {
        return Ok(());
    }
    let mut cur = Cur::None;
    for (i, raw) in text.lines().enumerate() {
        let line = strip_comment(raw);
        // A blank line ends a directive, as in `blocks`.
        if raw.is_empty() {
            cur = Cur::None;
        }
        if line.trim().is_empty() {
            continue;
        }
        let res = if raw.starts_with([' ', '\t']) {
            indented(line.trim(), &cur, l)
        } else {
            cur = Cur::None;
            let found = top_level(line, path, &canonical, &mut cur, l, seen);
            if matches!(cur, Cur::Txn) {
                l.txn_places.push((canonical.clone(), i));
            }
            found
        };
        if let Err(e) = res {
            l.errors.push(format!("{}:{}: {e}", path.display(), i + 1));
        }
    }
    Ok(())
}

fn top_level(
    line: &str,
    path: &Path,
    canonical: &Path,
    cur: &mut Cur,
    l: &mut Ledger,
    seen: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    let toks = tokens(line)?;
    let word = |i: usize| match toks.get(i) {
        Some(Tok::Word(w)) => Some(w.as_str()),
        _ => None,
    };
    let strs: Vec<&str> = toks
        .iter()
        .filter_map(|t| match t {
            Tok::Str(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    match word(0) {
        Some("option") => match strs[..] {
            ["title", v] => l.title = Some(v.into()),
            ["operating_currency", v] => l.operating_currencies.push(v.into()),
            ["documents", v] => l.documents = Some(v.into()),
            _ => {}
        },
        Some("include") => {
            let [inc] = strs[..] else {
                return Err("include needs one quoted path".into());
            };
            let inc = path.parent().unwrap_or(Path::new(".")).join(inc);
            load_file(&inc, l, seen).map_err(|e| format!("include {}: {e}", inc.display()))?;
        }
        Some(w) if w.starts_with(|c: char| c.is_ascii_digit()) => {
            let date =
                NaiveDate::parse_from_str(w, "%Y-%m-%d").map_err(|_| format!("bad date {w}"))?;
            match word(1) {
                Some("open") => {
                    let account = word(2).ok_or("open needs an account")?.to_string();
                    // `CAD,USD` or `CAD, USD`: every word up to the booking string.
                    let currencies = (3..)
                        .map_while(word)
                        .collect::<String>()
                        .split(',')
                        .filter(|c| !c.is_empty())
                        .map(String::from)
                        .collect();
                    l.opens.push(Open {
                        date,
                        account,
                        currencies,
                        meta: BTreeMap::new(),
                    });
                    l.open_files.push(canonical.to_path_buf());
                    *cur = Cur::Open;
                }
                Some("balance") => {
                    let account = word(2).ok_or("balance needs an account")?.to_string();
                    let amount = parse_amount(&format!(
                        "{} {}",
                        word(3).unwrap_or(""),
                        word(4).unwrap_or("")
                    ))?;
                    l.balances.push(Balance {
                        date,
                        account,
                        amount,
                    });
                }
                Some("price") => {
                    let currency = word(2).ok_or("price needs a commodity")?.to_string();
                    let amount = parse_amount(&format!(
                        "{} {}",
                        word(3).unwrap_or(""),
                        word(4).unwrap_or("")
                    ))?;
                    l.prices.push(Price {
                        date,
                        currency,
                        amount,
                    });
                }
                Some(f @ ("*" | "!" | "txn")) => {
                    let (payee, narration) = match strs[..] {
                        [] => (None, ""),
                        [n] => (None, n),
                        [p, n, ..] => (Some(p.to_string()), n),
                    };
                    l.txns.push(Txn {
                        date,
                        flag: if f == "!" { '!' } else { '*' },
                        payee,
                        narration: narration.into(),
                        meta: BTreeMap::new(),
                        postings: vec![],
                    });
                    *cur = Cur::Txn;
                }
                // close, commodity, note, document, custom, other flags...
                _ => {}
            }
        }
        // plugin, pushtag, org-mode headings, other options...
        _ => {}
    }
    Ok(())
}

fn indented(line: &str, cur: &Cur, l: &mut Ledger) -> Result<(), String> {
    let meta = split_meta(line);
    match cur {
        Cur::None => {}
        Cur::Open => {
            if let Some((k, v)) = meta {
                l.opens.last_mut().unwrap().meta.insert(k, v);
            }
        }
        Cur::Txn => {
            let txn = l.txns.last_mut().unwrap();
            match meta {
                // Metadata after a posting belongs to the posting: not kept.
                Some((k, v)) if txn.postings.is_empty() => {
                    txn.meta.insert(k, v);
                }
                Some(_) => {}
                None => txn.postings.push(parse_posting(line)?),
            }
        }
    }
    Ok(())
}

/// `key: value` metadata line; quoted values are unquoted, others kept raw.
pub fn split_meta(line: &str) -> Option<(String, String)> {
    let (k, v) = line.split_once(':')?;
    if !is_meta_key(k) {
        return None;
    }
    let v = v.trim();
    let v = match tokens(v).ok().as_deref() {
        Some([Tok::Str(s)]) => s.clone(),
        _ => v.to_string(),
    };
    Some((k.to_string(), v))
}

pub fn is_meta_key(k: &str) -> bool {
    k.starts_with(|c: char| c.is_ascii_lowercase())
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `[flag] Account [amount] [{cost}] [@ price | @@ total]`.
fn parse_posting(line: &str) -> Result<Posting, String> {
    let line = line.strip_prefix(['!', '*']).unwrap_or(line).trim_start();
    let (account, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let opt = |s: &str| {
        let s = s.trim();
        if s.is_empty() {
            Ok(None)
        } else {
            parse_amount(s).map(Some)
        }
    };
    let (rest, price) = match rest.split_once('@') {
        Some((r, p)) => (r, Some(p)),
        None => (rest, None),
    };
    let (amount, cost) = match rest.split_once('{') {
        Some((a, c)) => {
            let c = c.trim_end().strip_suffix('}').ok_or("unclosed {")?;
            let (c, total) = match c.strip_prefix('{') {
                Some(t) => (t.strip_suffix('}').ok_or("unclosed {{")?, true),
                None => (c, false),
            };
            // Only the cost amount; a lot date/label after ',' is dropped.
            let amount = opt(c.split(',').next().unwrap_or(""))?;
            (a, Some(Cost { amount, total }))
        }
        None => (rest, None),
    };
    let amount = opt(amount)?;
    let price = match price {
        Some(p) => match p.strip_prefix('@') {
            Some(total) => {
                let total = parse_amount(total.trim())?;
                let units = amount.as_ref().ok_or("@@ needs an amount")?.number.abs();
                if units.is_zero() {
                    return Err("@@ on a zero amount".into());
                }
                Some(Amount {
                    number: total.number / units,
                    currency: total.currency,
                })
            }
            None => opt(p)?,
        },
        None => None,
    };
    Ok(Posting {
        account: account.to_string(),
        amount,
        cost,
        price,
        price_total: false,
    })
}

/// `number CURRENCY`, thousands separators allowed.
fn parse_amount(s: &str) -> Result<Amount, String> {
    let bad = || format!("bad amount '{s}'");
    let mut it = s.split_whitespace();
    let (Some(n), Some(c), None) = (it.next(), it.next(), it.next()) else {
        return Err(bad());
    };
    let number = Decimal::from_str(&n.replace(',', "")).map_err(|_| bad())?;
    Ok(Amount {
        number,
        currency: c.to_string(),
    })
}

/// The line up to a `;` that is outside quotes.
pub fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut esc = false;
    for (i, c) in line.char_indices() {
        match c {
            _ if esc => esc = false,
            '\\' if quoted => esc = true,
            '"' => quoted = !quoted,
            ';' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

enum Tok {
    Word(String),
    Str(String),
}

/// Whitespace-separated words and `"quoted strings"` (with `\` escapes).
fn tokens(line: &str) -> Result<Vec<Tok>, String> {
    let mut out = vec![];
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut s = String::new();
            loop {
                match chars.next() {
                    None => return Err("unclosed string".into()),
                    Some('"') => break,
                    Some('\\') => s.extend(chars.next()),
                    Some(c) => s.push(c),
                }
            }
            out.push(Tok::Str(s));
        } else {
            let mut w = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '"' {
                    break;
                }
                w.push(c);
                chars.next();
            }
            out.push(Tok::Word(w));
        }
    }
    Ok(out)
}

/// Append `text` to `path` (created if missing), after a blank line when the
/// file already has content. Never rewrites the file.
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let existing = std::fs::read(path).unwrap_or_default();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if !existing.is_empty() {
        if !existing.ends_with(b"\n") {
            f.write_all(b"\n")?;
        }
        f.write_all(b"\n")?;
    }
    f.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn parses_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("ledger.beancount");
        std::fs::write(
            &main,
            r#"; comment
option "title" "My \"Ledger\""
option "operating_currency" "CAD"
option "documents" "documents"
plugin "beancount.plugins.auto"
include "accounts.beancount"
include "journals/2026/2026-01.beancount"
include "missing.beancount"
2026-01-01 commodity CAD
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("accounts.beancount"),
            r#"include "ledger.beancount"
2026-01-01 open Assets:Bank:Chequing  CAD,USD ; trailing
  importer: "scotia-chequing"
  account-last4: "1234"
  limit: 100 CAD
2026-01-01 open Expenses:Food
"#,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("journals/2026")).unwrap();
        std::fs::write(
            dir.path().join("journals/2026/2026-01.beancount"),
            r#"2026-01-02 * "Shop" "Groceries; food" #tag
  source: "csv"
  Expenses:Food  1,234.50 CAD
    posting-meta: "x"
  Assets:Bank:Chequing

2026-01-03 ! "Buy"
  Assets:Broker:VFV  2 VFV {100.50 CAD, 2026-01-03} @ 101 CAD
  Assets:Broker:XEQT  4 XEQT @@ 100 CAD
  Assets:Broker:Cash

2026-01-31 balance Assets:Bank:Chequing  -1234.50 CAD
2026-01-31 price VFV  101.25 CAD
2026-02-01 * "Bad"
  Assets:Cash  abc CAD
2026-13-01 open Assets:Nope
"#,
        )
        .unwrap();

        let l = load(&main);
        assert_eq!(l.title.as_deref(), Some("My \"Ledger\""));
        assert_eq!(l.operating_currencies, ["CAD"]);
        assert_eq!(l.documents.as_deref(), Some("documents"));

        assert_eq!(l.opens.len(), 2);
        let o = &l.opens[0];
        assert_eq!(o.account, "Assets:Bank:Chequing");
        assert_eq!(o.currencies, ["CAD", "USD"]);
        assert_eq!(o.meta["importer"], "scotia-chequing");
        assert_eq!(o.meta["account-last4"], "1234");
        assert_eq!(o.meta["limit"], "100 CAD");
        assert!(l.opens[1].currencies.is_empty());

        assert_eq!(l.txns.len(), 3);
        let t = &l.txns[0];
        assert_eq!(
            (t.flag, t.payee.as_deref(), t.narration.as_str()),
            ('*', Some("Shop"), "Groceries; food")
        );
        assert_eq!(t.meta, BTreeMap::from([("source".into(), "csv".into())]));
        assert_eq!(t.postings[0].amount, Some(Amount::new(d("1234.50"), "CAD")));
        assert_eq!(t.postings[1], Posting::new("Assets:Bank:Chequing", None));

        let t = &l.txns[1];
        assert_eq!(
            (t.flag, t.payee.as_deref(), t.narration.as_str()),
            ('!', None, "Buy")
        );
        let p = &t.postings[0];
        assert_eq!(p.amount, Some(Amount::new(d("2"), "VFV")));
        assert_eq!(
            p.cost,
            Some(Cost {
                amount: Some(Amount::new(d("100.50"), "CAD")),
                total: false
            })
        );
        assert_eq!(p.price, Some(Amount::new(d("101"), "CAD")));
        assert_eq!(t.postings[1].price, Some(Amount::new(d("25"), "CAD")));
        assert_eq!(t.postings[2].amount, None);

        assert_eq!(l.txns[2].postings, []);
        assert_eq!(
            l.balances,
            [Balance {
                date: NaiveDate::from_ymd_opt(2026, 1, 31).unwrap(),
                account: "Assets:Bank:Chequing".into(),
                amount: Amount::new(d("-1234.50"), "CAD"),
            }]
        );

        assert_eq!(
            l.prices,
            [Price {
                date: NaiveDate::from_ymd_opt(2026, 1, 31).unwrap(),
                currency: "VFV".into(),
                amount: Amount::new(d("101.25"), "CAD"),
            }]
        );

        let j = dir
            .path()
            .join("journals/2026/2026-01.beancount")
            .display()
            .to_string();
        assert_eq!(l.errors.len(), 3, "{:?}", l.errors);
        assert_eq!(l.errors[0], format!("{j}:15: bad amount 'abc CAD'"));
        assert_eq!(l.errors[1], format!("{j}:16: bad date 2026-13-01"));
        assert!(
            l.errors[2].starts_with(&format!("{}:8: include ", main.display())),
            "{}",
            l.errors[2]
        );
    }

    #[test]
    fn blocks_round_trip() {
        let text = "; c\r\noption \"title\" \"T\"\r\n\r\n2026-01-01 open A:B  CAD ; x\r\n  k: \"v\"\r\n  ; indented comment\r\n2026-01-01 custom \"x\"\r\n\t2026-01-02 close A:B";
        let b = blocks(text);
        let spans: Vec<&str> = b.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(spans.concat(), text);
        assert_eq!(spans.len(), 5, "{spans:?}");
        assert!(spans[3].starts_with("2026-01-01 open") && spans[3].ends_with("comment\r\n"));
        assert!(blocks("").is_empty());
    }

    #[test]
    fn open_outside_accounts_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("ledger.beancount");
        std::fs::write(
            &main,
            "include \"accounts.beancount\"\ninclude \"j/x.beancount\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("accounts.beancount"),
            "2026-01-01 open Assets:A\n",
        )
        .unwrap();
        std::fs::create_dir(dir.path().join("j")).unwrap();
        std::fs::write(
            dir.path().join("j/x.beancount"),
            "2026-01-01 open Assets:B\n",
        )
        .unwrap();
        let l = load(&main);
        assert_eq!(
            l.errors,
            [format!(
                "Assets:B is opened in {}; {MISPLACED_OPEN}",
                Path::new("j").join("x.beancount").display()
            )]
        );
    }

    #[test]
    fn write_atomic_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.beancount");
        std::fs::write(&f, "old").unwrap();
        write_atomic(&f, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn missing_main_file() {
        let l = load(Path::new("/nonexistent/ledger.beancount"));
        assert_eq!(l.errors.len(), 1);
    }
}
