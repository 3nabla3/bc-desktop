use super::{CAD, Extracted, RENAMED, monthly_balances, suggest};
use crate::model::{Amount, Open, Posting, Txn};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

const HEADER: &str = "Filter,Date,Description,Sub-description,Type of Transaction,Amount,Balance";

/// `<name>_<last 4 digits>_<date>.csv` -> the digits.
fn last4(file_name: &str) -> Option<&str> {
    let (_, rest) = file_name.split_once('_')?;
    let (middle, _) = rest.rsplit_once('_')?;
    middle
        .split('_')
        .find(|part| part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit()))
}

pub fn detect(file_name: &str, content: &str) -> Option<Result<Open, String>> {
    content.starts_with(HEADER).then(|| {
        let last4 = last4(file_name).ok_or(RENAMED)?;
        Ok(suggest(
            "scotia-chequing",
            "Assets:Scotia:Chequing",
            Some(CAD),
            &[("account-last4", last4)],
        ))
    })
}

pub fn identify(file_name: &str, content: &str, open: &Open) -> bool {
    let Some(last4) = open.meta.get("account-last4") else {
        return false;
    };
    // The export only has the account number in its file name.
    content.starts_with(HEADER) && file_name.contains(&format!("_{last4}_"))
}

pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    _opens: &[Open],
) -> Result<Extracted, String> {
    if !identify(file_name, content, open) {
        return Err("not a Scotia chequing export for this account".into());
    }
    let currency = open.currencies.first().ok_or("account has no currency")?;
    let mut txns = Vec::new();
    // (date, balance after that row)
    let mut balances = Vec::new();
    for (i, rec) in csv::Reader::from_reader(content.as_bytes())
        .records()
        .enumerate()
    {
        let rec = rec.map_err(|e| e.to_string())?;
        let line = i + 2;
        let date = NaiveDate::parse_from_str(rec[1].trim(), "%Y-%m-%d")
            .map_err(|e| format!("line {line}: {e}"))?;
        let amount: Decimal = rec[5]
            .trim()
            .parse()
            .map_err(|e| format!("line {line}: {e}"))?;
        let balance: Decimal = rec[6]
            .trim()
            .parse()
            .map_err(|e| format!("line {line}: {e}"))?;
        balances.push((date, Amount::new(balance, currency)));
        // Zero-amount rows, such as waived service charges.
        if amount.is_zero() {
            continue;
        }
        // The description is generic ("withdrawal"); the counterparty is in the sub-description.
        let payee = rec[3].trim();
        txns.push(Txn {
            date,
            flag: '*',
            payee: (!payee.is_empty()).then(|| payee.into()),
            narration: rec[2].trim().into(),
            meta: BTreeMap::new(),
            postings: vec![Posting::new(
                &open.account,
                Some(Amount::new(amount, currency)),
            )],
        });
    }
    // Rows are newest first, also within a day.
    balances.reverse();
    balances.sort_by_key(|(date, _)| *date);
    let latest = balances.last().ok_or("no rows")?.0;
    Ok(Extracted {
        account: open.account.clone(),
        importer: "scotia-chequing".into(),
        txns,
        balances: monthly_balances(&open.account, balances),
        prices: vec![],
        latest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Balance;

    const NAME: &str = "scotia-chequing_7350_031426.csv";
    const FILE: &str = include_str!("../../tests/fixtures/scotia-chequing_7350_031426.csv");

    fn open(last4: &str) -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
            account: "Assets:Scotia:Chequing".into(),
            currencies: vec!["CAD".into()],
            meta: BTreeMap::from([
                ("importer".into(), "scotia-chequing".into()),
                ("account-last4".into(), last4.into()),
            ]),
        }
    }

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, day).unwrap()
    }

    #[test]
    fn identifies() {
        let content = super::super::strip_bom(FILE);
        assert!(identify(NAME, content, &open("7350")));
        assert!(!identify(NAME, content, &open("1111")));
        assert!(!identify("chequing7350.csv", content, &open("7350")));
        assert!(!identify(
            NAME,
            &content.replacen(",Balance", ",Total", 1),
            &open("7350")
        ));
        let opens = [open("1111"), open("7350")];
        assert_eq!(super::super::identify(NAME, FILE, &opens), Some(&opens[1]));
    }

    #[test]
    fn extracts() {
        let o = open("7350");
        let ex = super::super::extract(NAME, FILE, &o, &[]).unwrap();
        // 7 rows, one zero.
        assert_eq!(ex.txns.len(), 6);
        assert!(
            ex.txns
                .iter()
                .all(|t| !t.postings[0].amount.as_ref().unwrap().number.is_zero())
        );
        assert_eq!(ex.latest, d(12));
        let t = &ex.txns[0];
        assert_eq!((t.date, t.narration.as_str()), (d(12), "withdrawal"));
        assert_eq!(t.payee.as_deref(), Some("Free Interac E-Transfer"));
        assert_eq!(
            t.postings[0].amount,
            Some(Amount::new(Decimal::new(-6000, 2), "CAD"))
        );
        let interest = ex.txns.iter().find(|t| t.narration == "interest").unwrap();
        assert_eq!(interest.payee, None);
        assert_eq!(
            interest.postings[0].amount,
            Some(Amount::new(Decimal::new(42, 2), "CAD"))
        );
        // Balance after the last row of the latest day (listed first), on the next day.
        assert_eq!(
            ex.balances,
            vec![Balance {
                date: d(13),
                account: o.account.clone(),
                amount: Amount::new(Decimal::new(124542, 2), "CAD")
            }]
        );
    }

    #[test]
    fn one_balance_per_month_with_rows() {
        let rows = [
            ("2026-03-05", "-1.00", "7.00"),
            ("2026-03-05", "-2.00", "8.00"),
            ("2026-01-31", "4.00", "10.00"),
            ("2026-01-31", "6.00", "6.00"),
        ]
        .map(|(date, amount, balance)| {
            format!("\"\",\"{date}\",\"x\",\"\",\"\",{amount},{balance}\n")
        });
        let content = format!("{HEADER}\n{}", rows.concat());
        let ex = extract(NAME, &content, &open("7350"), &[]).unwrap();
        let balances: Vec<String> = ex.balances.iter().map(Balance::to_beancount).collect();
        assert_eq!(
            balances,
            [
                "2026-02-01 balance Assets:Scotia:Chequing  10 CAD\n",
                "2026-03-06 balance Assets:Scotia:Chequing  7 CAD\n"
            ]
        );
    }
}
