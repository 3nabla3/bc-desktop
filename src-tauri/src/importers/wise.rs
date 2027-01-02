use super::{Extracted, RENAMED, monthly_balances, suggest};
use crate::model::{Amount, Open, Posting, Txn};
use chrono::{NaiveDate, NaiveDateTime};
use rust_decimal::Decimal;
use std::collections::{BTreeMap, HashMap};

const HEADER: &str = "\"TransferWise ID\",Date,\"Date Time\",Amount,Currency,Description,\"Payment Reference\",\"Running Balance\"";

/// `statement_<id>_<CCY>_<start>_<end>.csv` -> (CCY, end).
fn parse_name(file_name: &str) -> Option<(&str, NaiveDate)> {
    let rest = file_name.strip_prefix("statement_")?.strip_suffix(".csv")?;
    let [id, ccy, start, end] = rest.split('_').collect::<Vec<_>>()[..] else {
        return None;
    };
    let date = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let ok = !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && ccy.len() == 3
        && ccy.bytes().all(|b| b.is_ascii_uppercase())
        && date(start).is_some();
    ok.then_some((ccy, date(end)?))
}

pub fn detect(file_name: &str, content: &str) -> Option<Result<Open, String>> {
    content.starts_with(HEADER).then(|| {
        let (currency, _) = parse_name(file_name).ok_or(RENAMED)?;
        let account = format!("Assets:Wise:{currency}");
        Ok(suggest("wise", &account, Some(currency), &[]))
    })
}

pub fn identify(file_name: &str, content: &str, open: &Open) -> bool {
    // Wise exports one file per currency balance; only the file name says which.
    content.starts_with(HEADER)
        && parse_name(file_name).is_some_and(|(ccy, _)| {
            open.currencies.iter().any(|c| c == ccy) || open.account.ends_with(&format!(":{ccy}"))
        })
}

pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    _opens: &[Open],
) -> Result<Extracted, String> {
    if !identify(file_name, content, open) {
        return Err("not a Wise statement for this account".into());
    }
    let (currency, end) = parse_name(file_name).ok_or("bad Wise file name")?;
    let fees_account = open.meta.get("fees");
    let mut txns = Vec::new();
    // (time, (date, balance after that row))
    let mut balances = Vec::new();
    for (i, row) in csv::Reader::from_reader(content.as_bytes())
        .deserialize::<HashMap<String, String>>()
        .enumerate()
    {
        let line = i + 2;
        let row = row.map_err(|e| format!("line {line}: {e}"))?;
        let col = |name: &str| row.get(name).map_or("", |s| s.trim());
        let num = |name: &str| -> Result<Decimal, String> {
            match col(name) {
                "" => Ok(Decimal::ZERO),
                s => s.parse().map_err(|e| format!("line {line}: {name}: {e}")),
            }
        };
        if col("Currency") != currency {
            return Err(format!(
                "line {line}: row in {} in a {currency} statement",
                col("Currency")
            ));
        }
        let date = NaiveDate::parse_from_str(col("Date"), "%d-%m-%Y")
            .map_err(|e| format!("line {line}: {e}"))?;
        let time = NaiveDateTime::parse_from_str(col("Date Time"), "%d-%m-%Y %H:%M:%S%.f")
            .map_err(|e| format!("line {line}: {e}"))?;
        let amount = num("Amount")?;
        let fees = num("Total fees")?;
        let balance = num("Running Balance")?;
        balances.push((time, (date, Amount::new(balance, currency))));

        let kind = col("Transaction Details Type");
        let top_up = kind == "MONEY_ADDED";
        let mut meta =
            BTreeMap::from([("wise-id".to_string(), col("TransferWise ID").to_string())]);
        if !col("Card Last Four Digits").is_empty() {
            meta.insert("card".into(), col("Card Last Four Digits").into());
        }
        // Card payments in another currency are converted from this balance.
        let to = col("Exchange To");
        if !to.is_empty() && to != currency {
            meta.insert(
                "original".into(),
                Amount::new(num("Exchange To Amount")?, to).to_string(),
            );
        }
        if !fees.is_zero() && (!top_up || fees_account.is_none()) {
            meta.insert("fee".into(), Amount::new(fees, currency).to_string());
        }

        let (payee, narration) = if kind == "CARD" && !col("Merchant").is_empty() {
            // Like the credit card importers: the merchant is the narration.
            (None, col("Merchant").to_string())
        } else {
            let who = [col("Payee Name"), col("Payer Name")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (
                (!who.is_empty()).then_some(who),
                col("Description").to_string(),
            )
        };

        let mut postings = vec![Posting::new(
            &open.account,
            Some(Amount::new(amount, currency)),
        )];
        // A top-up's fee is charged on top of the amount credited here. Without the
        // funding account (picked in the review table) the txn is still one leg short:
        // the chosen account's elided leg then takes -(amount + fee), matching the
        // bank's withdrawal. So "incomplete" means "does not balance", not "one posting".
        if let (true, false, Some(acc)) = (top_up, fees.is_zero(), fees_account) {
            postings.push(Posting::new(acc, Some(Amount::new(fees, currency))));
        }
        txns.push(Txn {
            date,
            flag: '*',
            payee,
            narration,
            meta,
            postings,
        });
    }
    // Rows are newest first, also within the same time.
    balances.reverse();
    balances.sort_by_key(|(time, _)| *time);
    // An empty statement is dated by the end of its period.
    let latest = balances.last().map_or(end, |(_, (date, _))| *date);
    Ok(Extracted {
        account: open.account.clone(),
        importer: "wise".into(),
        txns,
        balances: monthly_balances(&open.account, balances.into_iter().map(|(_, row)| row)),
        prices: vec![],
        latest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Balance;

    const NAME: &str = "statement_12345678_CAD_2026-03-01_2026-03-31.csv";
    const FILE: &str =
        include_str!("../../tests/fixtures/statement_12345678_CAD_2026-03-01_2026-03-31.csv");
    const OVERLAP_NAME: &str = "statement_12345678_CAD_2026-03-15_2026-04-15.csv";
    const OVERLAP: &str =
        include_str!("../../tests/fixtures/statement_12345678_CAD_2026-03-15_2026-04-15.csv");

    fn open(ccy: &str, fees: Option<&str>) -> Open {
        let mut meta = BTreeMap::from([("importer".to_string(), "wise".to_string())]);
        if let Some(f) = fees {
            meta.insert("fees".into(), f.into());
        }
        Open {
            date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
            account: format!("Assets:Wise:{ccy}"),
            currencies: vec![ccy.into()],
            meta,
        }
    }

    fn cad(s: &str) -> Option<Amount> {
        Some(Amount::new(s.parse().unwrap(), "CAD"))
    }

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    #[test]
    fn identifies() {
        let o = open("CAD", None);
        assert!(identify(NAME, FILE, &o));
        assert!(identify(OVERLAP_NAME, OVERLAP, &o));
        assert!(!identify(NAME, FILE, &open("USD", None)));
        assert!(!identify("statement_12345678_CAD_2026-03-01.csv", FILE, &o));
        assert!(!identify(
            "statement_x_CAD_2026-03-01_2026-03-31.csv",
            FILE,
            &o
        ));
        assert!(!identify(
            NAME,
            &FILE.replacen("Running Balance", "Balance", 1),
            &o
        ));
        let opens = [open("USD", None), o.clone()];
        assert_eq!(super::super::identify(NAME, FILE, &opens), Some(&opens[1]));
    }

    #[test]
    fn extracts() {
        let o = open("CAD", Some("Expenses:Fees:Wise"));
        let ex = extract(NAME, FILE, &o, &[]).unwrap();
        assert_eq!(ex.account, "Assets:Wise:CAD");
        assert_eq!(ex.latest, d(3, 28));
        assert_eq!(
            ex.balances,
            vec![Balance {
                date: d(3, 29),
                account: "Assets:Wise:CAD".into(),
                amount: cad("464.03").unwrap()
            }]
        );
        let t = &ex.txns;
        assert_eq!(t.len(), 4);
        assert!(t.iter().all(|t| t.postings[0].account == "Assets:Wise:CAD"));

        // Foreign card payment: merchant narration, fee and original amount in metadata.
        assert_eq!(t[0].date, d(3, 28));
        assert_eq!(t[0].narration, "Corner Bakery NYC");
        assert_eq!(t[0].payee, None);
        assert_eq!(
            t[0].postings,
            vec![Posting::new("Assets:Wise:CAD", cad("-23.47"))]
        );
        assert_eq!(t[0].meta["wise-id"], "CARD-5000000004");
        assert_eq!(t[0].meta["card"], "4321");
        assert_eq!(t[0].meta["fee"], "0.15 CAD");
        assert_eq!(t[0].meta["original"], "17 USD");

        // Top-up: fee posted to the fees account, funding leg left to the review.
        assert_eq!(t[1].payee.as_deref(), Some("jane doe"));
        assert_eq!(
            t[1].postings,
            vec![
                Posting::new("Assets:Wise:CAD", cad("200.00")),
                Posting::new("Expenses:Fees:Wise", cad("1.05")),
            ]
        );
        assert!(!t[1].meta.contains_key("fee"));

        // Same-currency card payment without fee.
        assert_eq!(t[2].narration, "Green Grocer TORONTO");
        assert!(!t[2].meta.contains_key("fee") && !t[2].meta.contains_key("original"));

        // Deposit: payer is the payee, description the narration.
        assert_eq!(t[3].payee.as_deref(), Some("John Sample"));
        assert_eq!(
            t[3].narration,
            "Received money from John Sample with reference 991"
        );
        assert_eq!(
            t[3].postings,
            vec![Posting::new("Assets:Wise:CAD", cad("300.00"))]
        );

        // Without a fees account, a top-up keeps its fee in metadata.
        let ex = extract(NAME, FILE, &open("CAD", None), &[]).unwrap();
        assert_eq!(ex.txns[1].postings.len(), 1);
        assert_eq!(ex.txns[1].meta["fee"], "1.05 CAD");

        let ex = extract(OVERLAP_NAME, OVERLAP, &o, &[]).unwrap();
        assert_eq!(ex.txns[0].narration, "Cafe Luna, Montreal");
        let balances: Vec<_> = ex.balances.iter().map(|b| (b.date, &b.amount)).collect();
        assert_eq!(
            balances,
            [
                (d(3, 29), &cad("464.03").unwrap()),
                (d(4, 6), &cad("456.03").unwrap())
            ]
        );
    }

    #[test]
    fn empty_statement_is_dated_by_period_end() {
        let header = FILE.lines().next().unwrap();
        let ex = extract(NAME, header, &open("CAD", None), &[]).unwrap();
        assert!(ex.txns.is_empty() && ex.balances.is_empty());
        assert_eq!(ex.latest, d(3, 31));
    }
}
