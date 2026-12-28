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
        Amount {
            number,
            currency: currency.to_string(),
        }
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
    pub cost: Option<Cost>,
    /// Per-unit price: `@ price`.
    pub price: Option<Amount>,
    /// `price` is for all the units: `@@ price`.
    #[serde(default)]
    pub price_total: bool,
}

impl Posting {
    pub fn new(account: &str, amount: Option<Amount>) -> Self {
        Posting {
            account: account.to_string(),
            amount,
            cost: None,
            price: None,
            price_total: false,
        }
    }
}

/// `{per-unit}`, `{{total}}`, or `{}` (amount None: beancount picks the lot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub amount: Option<Amount>,
    pub total: bool,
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

/// A `price` directive: what one `currency` is worth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub date: NaiveDate,
    pub currency: String,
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
    /// The first line, without its newline.
    pub fn header(&self) -> String {
        let mut out = format!("{} open {}", self.date, self.account);
        if !self.currencies.is_empty() {
            let _ = write!(out, "  {}", self.currencies.join(","));
        }
        out
    }

    pub fn to_beancount(&self) -> String {
        let mut out = self.header();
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

impl Price {
    pub fn to_beancount(&self) -> String {
        format!("{} price {}  {}\n", self.date, self.currency, self.amount)
    }
}

/// A total cost or price, with the sign of the units.
fn signed(total: Decimal, units: Decimal) -> Decimal {
    if units.is_sign_negative() {
        -total
    } else {
        total
    }
}

impl Txn {
    /// True when beancount can balance it: an elided amount or cost lets it
    /// infer the rest; otherwise the weights must sum to zero per currency.
    /// False means a counter-account is still to be picked.
    pub fn is_balanced(&self) -> bool {
        let mut sums: BTreeMap<&str, Decimal> = BTreeMap::new();
        for p in &self.postings {
            let Some(a) = &p.amount else { return true };
            let (n, cur) = match (&p.cost, &p.price) {
                (Some(Cost { amount: None, .. }), _) => return true,
                (
                    Some(Cost {
                        amount: Some(c),
                        total,
                    }),
                    _,
                ) => (
                    if *total {
                        signed(c.number, a.number)
                    } else {
                        c.number * a.number
                    },
                    &c.currency,
                ),
                (None, Some(pr)) if p.price_total => (signed(pr.number, a.number), &pr.currency),
                (None, Some(pr)) => (pr.number * a.number, &pr.currency),
                (None, None) => (a.number, &a.currency),
            };
            *sums.entry(cur).or_default() += n;
        }
        // Beancount's default tolerance is half the last digit; a cent is enough here.
        sums.values().all(|s| s.abs() < Decimal::new(1, 2))
    }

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
                let a = c.amount.as_ref().map(|a| a.to_string()).unwrap_or_default();
                let _ = if c.total {
                    write!(out, " {{{{{a}}}}}")
                } else {
                    write!(out, " {{{a}}}")
                };
            }
            if let Some(pr) = &p.price {
                let _ = write!(out, " {} {pr}", if p.price_total { "@@" } else { "@" });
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
                    cost: Some(Cost {
                        amount: Some(Amount::new(Decimal::new(20100, 2), "CAD")),
                        total: true,
                    }),
                    price: None,
                    price_total: false,
                },
                Posting::new("Assets:Broker:Cash", None),
            ],
        };
        assert_eq!(
            t.to_beancount(),
            "2026-03-04 ! \"Shop \\\"A\\\"\" \"thing\"\n  location: \"Town\"\n  Assets:Broker:VFV  2 VFV {{201 CAD}}\n  Assets:Broker:Cash\n"
        );
        assert!(t.is_balanced(), "elided leg");
    }

    #[test]
    fn balance_check() {
        let cad = |n: i64| Some(Amount::new(Decimal::new(n, 2), "CAD"));
        let txn = |postings| Txn {
            date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            flag: '*',
            payee: None,
            narration: String::new(),
            meta: BTreeMap::new(),
            postings,
        };
        // Single leg, and a top-up with its fee: the funding side is missing.
        assert!(!txn(vec![Posting::new("Assets:A", cad(500))]).is_balanced());
        assert!(
            !txn(vec![
                Posting::new("Assets:A", cad(500)),
                Posting::new("Expenses:Fees", cad(5))
            ])
            .is_balanced()
        );
        assert!(
            txn(vec![
                Posting::new("Assets:A", cad(500)),
                Posting::new("Income:B", cad(-500))
            ])
            .is_balanced()
        );
        // Buy at total cost.
        let mut buy = Posting::new("Assets:VFV", Some(Amount::new(Decimal::new(3, 0), "VFV")));
        buy.cost = Some(Cost {
            amount: cad(1000),
            total: true,
        });
        assert!(txn(vec![Posting::new("Assets:Cash", cad(-1000)), buy]).is_balanced());
        // Total prices take the sign of the units; per unit, 10.00 / 3 would be rounded.
        let units = |n: i64, total: i64| Posting {
            price: cad(total),
            price_total: true,
            ..Posting::new("Assets:Fund", Some(Amount::new(Decimal::new(n, 0), "FUND")))
        };
        let mut t = txn(vec![
            units(3, 1000),
            units(-1, 350),
            Posting::new("Expenses:Fees", cad(350)),
            Posting::new("Assets:Cash", cad(-1000)),
        ]);
        assert!(t.is_balanced());
        assert!(t.to_beancount().contains("Assets:Fund  3 FUND @@ 10 CAD\n"));
        assert!(
            t.to_beancount()
                .contains("Assets:Fund  -1 FUND @@ 3.5 CAD\n")
        );
        t.postings[0].price_total = false;
        assert!(!t.is_balanced());
    }

    #[test]
    fn formats_price() {
        let price = Price {
            date: NaiveDate::from_ymd_opt(2026, 3, 31).unwrap(),
            currency: "DSF-BR".into(),
            amount: Amount::new(Decimal::new(140000, 4), "CAD"),
        };
        assert_eq!(price.to_beancount(), "2026-03-31 price DSF-BR  14 CAD\n");
    }
}
