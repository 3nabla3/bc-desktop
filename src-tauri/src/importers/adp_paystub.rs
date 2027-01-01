use super::{CAD, Extracted, field, suggest};
use crate::model::{Amount, Open, Posting, Txn};
use crate::pdf::{Word, words};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

/// Label starts, in lowercase: ADP cuts labels short.
const TAXES: &[&str] = &[
    "impôt fédéral",
    "impôt québec",
    "assurance-emploi",
    "régime de rentes",
    "rrq",
    "r q d'assur",
];
const RETIREMENT: &str = "reer";

/// The words at one height, from left to right.
type Row<'a> = Vec<Word<'a>>;

/// Rows from top to bottom. Every word is its own text operation.
fn rows(content: &str) -> Vec<Row<'_>> {
    let mut words = words(content);
    words.sort_by(|a, b| {
        a.page
            .cmp(&b.page)
            .then(b.y.total_cmp(&a.y))
            .then(a.x.total_cmp(&b.x))
    });
    words
        .chunk_by(|a, b| (a.page, a.y) == (b.page, b.y))
        .map(<[Word]>::to_vec)
        .collect()
}

/// The words of `row` between two x positions.
fn between(row: &Row, from: f32, to: f32) -> String {
    row.iter()
        .filter(|w| (from..to).contains(&w.x))
        .map(|w| w.text.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn detect(_file_name: &str, content: &str) -> Option<Result<Open, String>> {
    // `extract` needs a name. The real one is on the bank statement.
    let payee = [("bank-payee", "Employer")];
    is_stub(content).then(|| Ok(suggest("adp-paystub", "Income:Salary", Some(CAD), &payee)))
}

pub fn identify(_file_name: &str, content: &str, _open: &Open) -> bool {
    is_stub(content)
}

fn is_stub(content: &str) -> bool {
    let lines: Vec<String> = rows(content)
        .iter()
        .map(|r| between(r, f32::MIN, f32::MAX))
        .collect();
    ["Bulletin de paie", "ADP, Inc."]
        .iter()
        .all(|text| lines.iter().any(|l| l.contains(text)))
}

/// `$2 800 00` or `-230 00`: dollars in groups, then cents, without a decimal point.
fn parse_amount(text: &str) -> Option<Decimal> {
    // Decimal panics on overflow, so no absurd number may reach a sum.
    if text.len() > 20 {
        return None;
    }
    let (dollars, cents) = text.rsplit_once(' ')?;
    let dollars = dollars.replace([' ', '$'], "");
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let valid =
        digits(dollars.strip_prefix('-').unwrap_or(&dollars)) && digits(cents) && cents.len() == 2;
    let number = format!("{dollars}.{cents}");
    valid.then(|| number.parse().ok()).flatten()
}

pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    _opens: &[Open],
) -> Result<Extracted, String> {
    if !identify(file_name, content, open) {
        return Err("not an ADP pay stub".into());
    }
    let rows = rows(content);
    let date = rows
        .iter()
        .find_map(|r| {
            let line = between(r, f32::MIN, f32::MAX);
            let (_, rest) = line.split_once("Date de paie: ")?;
            NaiveDate::parse_from_str(rest.split(' ').next()?, "%m/%d/%Y").ok()
        })
        .ok_or("no pay date")?;

    // The taxable benefits on the right have a second "Cette période" column.
    let (start, end) = rows
        .iter()
        .filter_map(|r| {
            let x = |text: &str| r.iter().find(|w| w.text.trim() == text).map(|w| w.x);
            x("Cette").zip(x("Cumuls"))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or("no \"Cette période\" column")?;
    // (label, amount) of every row with something in that column.
    let lines = rows
        .iter()
        .map(|r| (between(r, f32::MIN, start), between(r, start, end)))
        .filter(|(label, amount)| !label.is_empty() && amount.contains(|c: char| c.is_numeric()))
        .collect::<Vec<_>>();
    let one = |label: &str| {
        let mut found = lines.iter().enumerate().filter(|(_, (l, _))| l == label);
        match (found.next(), found.next()) {
            (Some(line), None) => Ok(line),
            _ => Err(format!("expected one \"{label}\" line")),
        }
    };
    let amount = |(label, text): &(String, String)| {
        parse_amount(text).ok_or(format!("cannot read \"{text}\" on the \"{label}\" line"))
    };
    let (gross_at, gross) = one("Paie brute")?;
    let (net_at, net) = one("Paie nette")?;
    let (gross, net) = (amount(gross)?, amount(net)?);
    let deductions = lines
        .get(gross_at + 1..net_at)
        .ok_or("\"Paie nette\" is above \"Paie brute\"")?
        .iter()
        .map(|line| Ok((line.0.to_lowercase(), -amount(line)?)))
        .collect::<Result<Vec<_>, String>>()?;

    let is_tax = |label: &str| TAXES.iter().any(|t| label.starts_with(t));
    let sum = |wanted: &dyn Fn(&str) -> bool| -> Decimal {
        let matching = deductions.iter().filter(|(label, _)| wanted(label));
        matching.map(|(_, a)| a).sum()
    };
    let taxes = sum(&is_tax);
    let retirement = sum(&|l| l.starts_with(RETIREMENT));
    let other = sum(&|l| !is_tax(l) && !l.starts_with(RETIREMENT));
    if gross - taxes - retirement - other != net {
        return Err(format!(
            "gross pay {gross} minus the deductions is {}, not the net pay {net}",
            gross - taxes - retirement - other
        ));
    }
    let deposits = lines
        .iter()
        .filter(|(label, _)| label.starts_with("DEPOT"))
        .map(amount)
        .collect::<Result<Vec<_>, _>>()?;
    match deposits[..] {
        [deposit] if deposit == -net => {}
        [deposit] => return Err(format!("deposit {} is not the net pay {net}", -deposit)),
        [] => return Err("no \"DEPOT 1\" line".into()),
        _ => return Err("pay split over several bank accounts is not supported".into()),
    }

    let posting = |account: &str, number| Posting::new(account, Some(Amount::new(number, CAD)));
    let groups = [
        ("taxes", taxes),
        ("other-deductions", other),
        ("retirement", retirement),
    ]
    .into_iter()
    .filter(|(_, number)| !number.is_zero())
    .map(|(key, number)| Ok(posting(field(open, key)?, number)))
    .collect::<Result<Vec<_>, String>>()?;
    let postings = [
        vec![posting(field(open, "deposit-account")?, net)],
        groups,
        vec![posting(&open.account, -gross)],
    ]
    .concat();
    Ok(Extracted {
        account: open.account.clone(),
        importer: "adp-paystub".into(),
        txns: vec![Txn {
            date,
            flag: '*',
            payee: Some(field(open, "bank-payee")?.into()),
            narration: "Payroll".into(),
            meta: BTreeMap::new(),
            postings,
        }],
        balances: vec![],
        prices: vec![],
        latest: date,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
            account: "Income:Northwind:Salary".into(),
            currencies: vec![],
            meta: [
                ("importer", "adp-paystub"),
                ("deposit-account", "Assets:Scotia:Chequing"),
                ("bank-payee", "Northwind Corp"),
                ("taxes", "Expenses:Payroll:Taxes"),
                ("other-deductions", "Expenses:Payroll:Other"),
                ("retirement", "Assets:Desjardins:GRSP:Cash"),
            ]
            .map(|(k, v)| (k.into(), v.into()))
            .into(),
        }
    }

    /// A stub in the format of `pdf::text`, with these rows from the gross pay on.
    fn stub(rows: &[(&str, &str)]) -> String {
        let head = "1\t351\t760\tBulletin de paie\n1\t542\t240\tADP, Inc.\n\
                    1\t353\t720\tDate de paie: 03/16/2026\n\
                    1\t195\t600\tCette\n1\t262\t600\tCumuls\n";
        let row = |(i, (label, amount)): (usize, &(&str, &str))| {
            let y = 540 - 12 * i;
            format!("1\t94\t{y}\t{label}\n1\t210\t{y}\t{amount}\n1\t291\t{y}\t9 999 99\n")
        };
        head.to_string() + &rows.iter().enumerate().map(row).collect::<String>()
    }

    fn postings(content: &str) -> Result<Vec<String>, String> {
        let ex = extract("x.pdf", content, &open(), &[])?;
        assert!(ex.txns[0].is_balanced());
        let postings = ex.txns[0].postings.iter();
        Ok(postings
            .map(|p| format!("{} {}", p.account, p.amount.as_ref().unwrap()))
            .collect())
    }

    #[test]
    fn extracts_fixtures() {
        for day in [2, 16] {
            let path = format!("tests/fixtures/Pay Date 2026-03-{day:02}.pdf");
            let content = crate::pdf::text(&std::fs::read(path).unwrap()).unwrap();
            assert!(identify("renamed.pdf", &content, &open()));
            let ex = extract("renamed.pdf", &content, &open(), &[]).unwrap();
            assert_eq!(ex.account, "Income:Northwind:Salary");
            assert_eq!(ex.latest, NaiveDate::from_ymd_opt(2026, 3, day).unwrap());
            assert_eq!(
                ex.txns[0].to_beancount(),
                format!(
                    "2026-03-{day:02} * \"Northwind Corp\" \"Payroll\"\n  \
                     Assets:Scotia:Chequing  1850 CAD\n  \
                     Expenses:Payroll:Taxes  620 CAD\n  \
                     Expenses:Payroll:Other  50 CAD\n  \
                     Assets:Desjardins:GRSP:Cash  280 CAD\n  \
                     Income:Northwind:Salary  -2800 CAD\n"
                )
            );
        }
    }

    #[test]
    fn bonus_has_only_taxes() {
        let content = stub(&[
            ("Paie brute", "$1 000 00"),
            ("Impôt fédéral", "-200 50"),
            ("RRQ Supplémen", "-0 50"),
            ("REER %", ""),
            ("Paie nette", "$799 00"),
            ("DEPOT 1", "-799 00"),
        ]);
        assert_eq!(
            postings(&content).unwrap(),
            [
                "Assets:Scotia:Chequing 799 CAD",
                "Expenses:Payroll:Taxes 201 CAD",
                "Income:Northwind:Salary -1000 CAD",
            ]
        );
    }

    #[test]
    fn unknown_deduction_goes_to_other() {
        let content = stub(&[
            ("Paie brute", "$100 00"),
            ("IMPÔT QUÉBEC", "-20 00"),
            ("MYSTERE", "-5 00"),
            ("Paie nette", "$75 00"),
            ("DEPOT 1", "-75 00"),
        ]);
        assert_eq!(
            postings(&content).unwrap()[1..3],
            [
                "Expenses:Payroll:Taxes 20 CAD",
                "Expenses:Payroll:Other 5 CAD"
            ]
        );
    }

    #[test]
    fn refuses_what_does_not_add_up() {
        let refused = |net: &str, deposits: &[(&str, &str)]| {
            let rows = [
                &[
                    ("Paie brute", "$100 00"),
                    ("Impôt fédéral", "-20 00"),
                    ("Paie nette", net),
                ],
                deposits,
            ]
            .concat();
            postings(&stub(&rows)).unwrap_err()
        };
        assert!(refused("$79 00", &[("DEPOT 1", "-79 00")]).contains("not the net pay"));
        assert!(refused("$80 00", &[("DEPOT 1", "-79 00")]).contains("not the net pay"));
        assert!(refused("$80 0", &[("DEPOT 1", "-80 00")]).contains("cannot read"));
        assert!(refused("$80 00", &[]).contains("DEPOT 1"));
        let split = [("DEPOT 1", "-50 00"), ("DEPOT 2", "-30 00")];
        assert!(refused("$80 00", &split).contains("several bank accounts"));
    }
}
