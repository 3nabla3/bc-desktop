//! Types shared by the ledger parser, the importers and the writers.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Amount {
    pub number: Decimal,
    pub currency: String,
}

impl Amount {
    pub fn new(number: Decimal, currency: &str) -> Self {
        Amount { number, currency: currency.to_string() }
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.number.normalize(), self.currency)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Posting {
    pub account: String,
    /// None: beancount infers it (the balancing leg).
    pub amount: Option<Amount>,
    /// Per-unit cost: `{cost}`.
    pub cost: Option<Amount>,
    /// Per-unit price: `@ price`.
    pub price: Option<Amount>,
}

impl Posting {
    pub fn new(account: &str, amount: Option<Amount>) -> Self {
        Posting { account: account.to_string(), amount, cost: None, price: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Txn {
    pub date: NaiveDate,
    /// '*' or '!'.
    pub flag: char,
    pub payee: Option<String>,
    pub narration: String,
    /// String-valued metadata, written quoted.
    pub meta: BTreeMap<String, String>,
    pub postings: Vec<Posting>,
}

/// An `open` directive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Open {
    pub date: NaiveDate,
    pub account: String,
    pub currencies: Vec<String>,
    /// String-valued metadata (e.g. `importer: "scotia-visa"`, `card-last4: "1234"`).
    pub meta: BTreeMap<String, String>,
}

/// A `balance` assertion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Balance {
    pub date: NaiveDate,
    pub account: String,
    pub amount: Amount,
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn write_meta(out: &mut String, meta: &BTreeMap<String, String>, indent: &str) {
    for (k, v) in meta {
        let _ = writeln!(out, "{indent}{k}: {}", quote(v));
    }
}

impl Open {
    pub fn to_beancount(&self) -> String {
        let mut out = format!("{} open {}", self.date, self.account);
        if !self.currencies.is_empty() {
            let _ = write!(out, "  {}", self.currencies.join(","));
        }
        out.push('\n');
        write_meta(&mut out, &self.meta, "  ");
        out
    }
}

impl Balance {
    pub fn to_beancount(&self) -> String {
        format!("{} balance {}  {}\n", self.date, self.account, self.amount)
    }
}

impl Txn {
    pub fn to_beancount(&self) -> String {
        let mut out = format!("{} {}", self.date, self.flag);
        if let Some(p) = &self.payee {
            let _ = write!(out, " {}", quote(p));
        }
        let _ = writeln!(out, " {}", quote(&self.narration));
        write_meta(&mut out, &self.meta, "  ");
        for p in &self.postings {
            let _ = write!(out, "  {}", p.account);
            if let Some(a) = &p.amount {
                let _ = write!(out, "  {a}");
            }
            if let Some(c) = &p.cost {
                let _ = write!(out, " {{{c}}}");
            }
            if let Some(pr) = &p.price {
                let _ = write!(out, " @ {pr}");
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_txn() {
        let t = Txn {
            date: NaiveDate::from_ymd_opt(2026, 3, 4).unwrap(),
            flag: '!',
            payee: Some("Shop \"A\"".into()),
            narration: "thing".into(),
            meta: BTreeMap::from([("location".into(), "Town".into())]),
            postings: vec![
                Posting {
                    account: "Assets:Broker:VFV".into(),
                    amount: Some(Amount::new(Decimal::new(2, 0), "VFV")),
                    cost: Some(Amount::new(Decimal::new(10050, 2), "CAD")),
                    price: None,
                },
                Posting::new("Assets:Broker:Cash", None),
            ],
        };
        assert_eq!(
            t.to_beancount(),
            "2026-03-04 ! \"Shop \\\"A\\\"\" \"thing\"\n  location: \"Town\"\n  Assets:Broker:VFV  2 VFV {100.5 CAD}\n  Assets:Broker:Cash\n"
        );
    }
}
