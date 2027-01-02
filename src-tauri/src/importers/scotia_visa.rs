use super::{CAD, Extracted, suggest};
use crate::model::{Amount, Open, Posting, Txn};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

const HEADER: &str = "Filter,Date,Description,Sub-description,Status,Type of Transaction,Amount,Associated card number";

pub fn detect(_file_name: &str, content: &str) -> Option<Result<Open, String>> {
    content.starts_with(HEADER).then(|| {
        let first = csv::Reader::from_reader(content.as_bytes())
            .into_records()
            .next()
            .ok_or("no rows")?
            .map_err(|e| e.to_string())?;
        let last4 = first
            .get(7)
            .and_then(|card| card.strip_prefix("************"))
            .ok_or("no card number on the first row")?;
        Ok(suggest(
            "scotia-visa",
            "Liabilities:Scotia:Visa",
            Some(CAD),
            &[("card-last4", last4)],
        ))
    })
}

pub fn identify(_file_name: &str, content: &str, open: &Open) -> bool {
    let Some(last4) = open.meta.get("card-last4") else {
        return false;
    };
    content.starts_with(HEADER) && content.contains(&format!("\"************{last4}\""))
}

pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    _opens: &[Open],
) -> Result<Extracted, String> {
    if !identify(file_name, content, open) {
        return Err("not a Scotia Visa export for this card".into());
    }
    let currency = open.currencies.first().ok_or("account has no currency")?;
    let mut txns = Vec::new();
    let mut latest = None;
    for (i, rec) in csv::Reader::from_reader(content.as_bytes())
        .records()
        .enumerate()
    {
        let rec = rec.map_err(|e| e.to_string())?;
        let line = i + 2;
        let date = NaiveDate::parse_from_str(rec[1].trim(), "%Y-%m-%d")
            .map_err(|e| format!("line {line}: {e}"))?;
        latest = latest.max(Some(date));
        // Pending charges show up again once posted, possibly with another amount.
        if rec[4].trim() != "posted" {
            continue;
        }
        let amount: Decimal = rec[6]
            .trim()
            .parse()
            .map_err(|e| format!("line {line}: {e}"))?;
        let location = rec[3].trim();
        let meta = if location.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([("location".into(), location.into())])
        };
        txns.push(Txn {
            date,
            flag: '*',
            payee: None,
            narration: rec[2].trim().into(),
            meta,
            // Charges are positive in the export; they increase the liability.
            postings: vec![Posting::new(
                &open.account,
                Some(Amount::new(-amount, currency)),
            )],
        });
    }
    Ok(Extracted {
        account: open.account.clone(),
        importer: "scotia-visa".into(),
        txns,
        balances: vec![],
        prices: vec![],
        latest: latest.ok_or("no rows")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../tests/fixtures/scotia-visa.csv");

    fn open(last4: &str) -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
            account: "Liabilities:Scotia:Visa".into(),
            currencies: vec!["CAD".into()],
            meta: BTreeMap::from([
                ("importer".into(), "scotia-visa".into()),
                ("card-last4".into(), last4.into()),
            ]),
        }
    }

    #[test]
    fn identifies() {
        let content = super::super::strip_bom(FILE);
        assert!(identify("x.csv", content, &open("4821")));
        assert!(!identify("x.csv", content, &open("1111")));
        assert!(!identify(
            "x.csv",
            &content.replacen("Status", "State", 1),
            &open("4821")
        ));
        let opens = [open("1111"), open("4821")];
        assert_eq!(
            super::super::identify("x.csv", FILE, &opens),
            Some(&opens[1])
        );
    }

    #[test]
    fn extracts() {
        let o = open("4821");
        let ex = super::super::extract("x.csv", FILE, &o, &[]).unwrap();
        // 6 rows, one pending.
        assert_eq!(ex.txns.len(), 5);
        assert_eq!(ex.latest, NaiveDate::from_ymd_opt(2026, 3, 14).unwrap());
        assert!(ex.balances.is_empty());
        let t = &ex.txns[0];
        assert_eq!(t.narration, "maple grocer 0042");
        assert_eq!(
            t.meta.get("location").map(String::as_str),
            Some("Lakeview On")
        );
        assert_eq!(
            t.postings[0].amount,
            Some(Amount::new(Decimal::new(-2317, 2), "CAD"))
        );
        // A payment (negative in the export) decreases the liability.
        let pay = ex
            .txns
            .iter()
            .find(|t| t.narration == "payment thank you")
            .unwrap();
        assert_eq!(
            pay.postings[0].amount,
            Some(Amount::new(Decimal::new(50000, 2), "CAD"))
        );
        assert!(pay.meta.is_empty());
        assert!(ex.txns.iter().all(|t| t.narration != "pending diner"));
    }
}
