use super::{CAD, Extracted, field, suggest};
use crate::model::{Amount, Balance, Open, Posting, Price, Txn};
use crate::pdf::{Word, words};
use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;
use std::collections::BTreeMap;

const TABLE: &str = "Sommaire de vos transactions par fonds";
const OPENING: &str = "Solde d'ouverture au ";
const CLOSING: &str = "Solde de clôture au ";
const MONTHS: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juill.", "août", "sept.", "oct.", "nov.",
    "déc.",
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Plan {
    Grsp,
    Dpsp,
}

impl Plan {
    fn name(self) -> &'static str {
        match self {
            Plan::Grsp => "GRSP",
            Plan::Dpsp => "DPSP",
        }
    }
}

/// A row of the transactions table. `label` can start with the table's headings.
#[derive(Debug, Default)]
struct Line {
    label: String,
    numbers: Vec<Decimal>,
}

/// What one plan's table says. Pairs are (units, amount).
struct Summary {
    date: NaiveDate,
    employee: (Decimal, Decimal),
    employer: (Decimal, Decimal),
    fees: (Decimal, Decimal),
    closing_units: Decimal,
    price: Decimal,
}

pub fn detect(_file_name: &str, content: &str) -> Option<Result<Open, String>> {
    // No currency: the account holds fund units.
    is_statement(content).then(|| Ok(suggest("desjardins", "Assets:Retirement:GRSP", None, &[])))
}

pub fn identify(_file_name: &str, content: &str, _open: &Open) -> bool {
    is_statement(content)
}

fn is_statement(content: &str) -> bool {
    content.contains("desjardins.com/participant") && content.contains(TABLE)
}

/// `1 000,0000` or `560,00 $`. Every number in the table has a comma; page
/// numbers and dates don't.
fn parse_number(text: &str) -> Option<Decimal> {
    let text = text.trim().trim_end_matches('$').replace(' ', "");
    // Decimal panics on overflow, so no absurd number may reach a sum.
    let valid = text.len() <= 20
        && text.contains(',')
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b','));
    valid.then(|| text.replace(',', ".").parse().ok()).flatten()
}

/// The plan named in the headings of a page.
fn plan_of(page: &[Word]) -> Result<Option<Plan>, String> {
    // Headings are cut in lines, sometimes at a hyphen.
    let text: String = page
        .iter()
        .flat_map(|w| w.text.split_whitespace())
        .collect();
    let grsp = text.contains("VotreRégimeenregistréd'épargne-retraite");
    let dpsp = text.contains("VotreRégimedeparticipationdifféréeauxbénéfices");
    match (grsp, dpsp) {
        (true, true) => Err("two plans on one page".into()),
        (true, false) => Ok(Some(Plan::Grsp)),
        (false, true) => Ok(Some(Plan::Dpsp)),
        (false, false) => Ok(None),
    }
}

/// The rows of the table on a page, if any, in stream order.
fn table(page: &[Word]) -> Vec<Line> {
    let words = page
        .iter()
        .skip_while(|w| w.text.trim() != TABLE)
        .skip(1)
        .map(|w| w.text);
    words.fold(vec![], |mut lines: Vec<Line>, text| {
        let number = parse_number(text);
        if lines
            .last()
            .is_none_or(|l| number.is_none() && !l.numbers.is_empty())
        {
            lines.push(Line::default());
        }
        if let Some(line) = lines.last_mut() {
            match number {
                Some(n) => line.numbers.push(n),
                None => line.label += text,
            }
        }
        lines
    })
}

/// The date after `CLOSING`, such as `31 mars 2026`.
fn parse_date(label: &str) -> Option<NaiveDate> {
    let (_, date) = label.split_once(CLOSING)?;
    let mut parts = date.split_whitespace();
    let day = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let month = MONTHS.iter().position(|m| *m == month)?;
    let year = parts.next()?.parse().ok().filter(|y| *y < 10_000)?;
    NaiveDate::from_ymd_opt(year, u32::try_from(month).ok()? + 1, day)
}

fn summarize(lines: &[Line]) -> Result<Summary, String> {
    // Average cost, unit price, units and amount.
    let balance = |label: &str| {
        let mut found = lines.iter().filter(|l| l.label.contains(label));
        match (found.next(), found.next()) {
            (Some(l), None) => match l.numbers[..] {
                [_, price, units, _] => Ok((&l.label, price, units)),
                _ => Err(format!("cannot read the \"{label}…\" line")),
            },
            (None, _) => Err(format!("no \"{label}…\" line")),
            _ => Err("more than one fund in a plan is not supported".into()),
        }
    };
    let (_, _, opening_units) = balance(OPENING)?;
    let (closing_label, price, closing_units) = balance(CLOSING)?;
    let sum = |label: &str| {
        lines
            .iter()
            .filter(|l| l.label.trim().ends_with(label))
            .try_fold((Decimal::ZERO, Decimal::ZERO), |total, l| {
                match l.numbers[..] {
                    [units, amount]
                        if !units.is_zero()
                            && units.is_sign_negative() == amount.is_sign_negative() =>
                    {
                        Ok((total.0 + units, total.1 + amount))
                    }
                    _ => Err(format!("cannot read the \"{label}\" line")),
                }
            })
    };
    let summary = Summary {
        date: parse_date(closing_label).ok_or("cannot read the closing date")?,
        employee: sum("Cotisations salariales")?,
        employer: sum("Cotisations patronales")?,
        fees: sum("Frais d'administration et de gestion")?,
        closing_units,
        price,
    };
    let expected = opening_units + summary.employee.0 + summary.employer.0 + summary.fees.0;
    if (expected - closing_units).abs() > Decimal::new(1, 4) {
        return Err(format!(
            "the units don't add up: {expected} from the lines read, {closing_units} at closing"
        ));
    }
    Ok(summary)
}

pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    _opens: &[Open],
) -> Result<Extracted, String> {
    if !identify(file_name, content, open) {
        return Err("not a Desjardins statement".into());
    }
    let words = words(content);
    // The heading can come after the table on its page, or only on an earlier page.
    let mut plan = None;
    let mut tables: Vec<(Plan, Vec<Line>)> = vec![];
    for page in words.chunk_by(|a, b| a.page == b.page) {
        plan = plan_of(page)?.or(plan);
        let lines = table(page);
        if lines.is_empty() {
            continue;
        }
        let plan = plan.ok_or("a transactions table without its plan")?;
        match tables.iter_mut().find(|(p, _)| *p == plan) {
            Some((_, known)) => known.extend(lines),
            None => tables.push((plan, lines)),
        }
    }
    let plans = tables
        .iter()
        .map(|(plan, lines)| {
            let summary = summarize(lines).map_err(|e| format!("{}: {e}", plan.name()))?;
            Ok((*plan, summary))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let (date, price) = match &plans[..] {
        [] => return Err("no transactions table".into()),
        [(_, first), rest @ ..] => {
            if rest
                .iter()
                .any(|(_, s)| (s.date, s.price) != (first.date, first.price))
            {
                return Err("the plans have different funds or closing dates".into());
            }
            (first.date, first.price)
        }
    };
    let symbol = field(open, "symbol")?;
    let extracted = plans
        .iter()
        .map(|(plan, summary)| book(*plan, summary, symbol, open))
        .collect::<Result<Vec<_>, _>>()?;
    let (txns, balances): (Vec<_>, Vec<_>) = extracted.into_iter().unzip();
    Ok(Extracted {
        account: open.account.clone(),
        importer: "desjardins".into(),
        txns: txns.into_iter().flatten().collect(),
        balances: balances.concat(),
        prices: vec![Price {
            date,
            currency: symbol.into(),
            amount: Amount::new(price, CAD),
        }],
        latest: date,
    })
}

/// The transaction of one plan, if anything moved, and its balances on the next day.
fn book(
    plan: Plan,
    summary: &Summary,
    symbol: &str,
    open: &Open,
) -> Result<(Option<Txn>, Vec<Balance>), String> {
    let (account, contribution, misplaced, narration) = match plan {
        Plan::Grsp => (
            open.account.as_str(),
            summary.employee,
            summary.employer,
            "GRSP purchases",
        ),
        Plan::Dpsp => (
            field(open, "dpsp")?,
            summary.employer,
            summary.employee,
            "DPSP contributions",
        ),
    };
    if !misplaced.0.is_zero() {
        let who = match plan {
            Plan::Grsp => "employer",
            Plan::Dpsp => "employee",
        };
        return Err(format!(
            "{}: {who} contributions are not supported",
            plan.name()
        ));
    }
    let units = |(units, amount): (Decimal, Decimal)| Posting {
        price: Some(Amount::new(amount.abs(), CAD)),
        price_total: true,
        ..Posting::new(account, Some(Amount::new(units, symbol)))
    };
    let cash = |account: &str, number| Posting::new(account, Some(Amount::new(number, CAD)));
    let moved = |(units, _): (Decimal, Decimal)| !units.is_zero();

    let mut postings = vec![];
    if moved(contribution) {
        postings.push(units(contribution));
    }
    if moved(summary.fees) {
        postings.push(units(summary.fees));
        postings.push(cash(field(open, "fees")?, -summary.fees.1));
    }
    if moved(contribution) {
        let source = match plan {
            Plan::Grsp => field(open, "cash")?,
            Plan::Dpsp => field(open, "dpsp-income")?,
        };
        postings.push(cash(source, -contribution.1));
    }
    let txn = (!postings.is_empty()).then(|| Txn {
        date: summary.date,
        flag: '*',
        payee: Some("Desjardins".into()),
        narration: format!("{narration} - {}", summary.date.format("%Y-%m")),
        meta: BTreeMap::new(),
        postings,
    });

    let balance = |account: &str, amount| Balance {
        date: summary.date + Days::new(1),
        account: account.into(),
        amount,
    };
    let mut balances = vec![balance(account, Amount::new(summary.closing_units, symbol))];
    if plan == Plan::Grsp {
        // Every deduction must be invested in the month it was paid.
        balances.push(balance(
            field(open, "cash")?,
            Amount::new(Decimal::ZERO, CAD),
        ));
    }
    Ok((txn, balances))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(without: &str) -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
            account: "Assets:Desjardins:GRSP".into(),
            currencies: vec!["DSF-BR".into()],
            meta: [
                ("importer", "desjardins"),
                ("symbol", "DSF-BR"),
                ("cash", "Assets:Desjardins:GRSP:Cash"),
                ("dpsp", "Assets:Desjardins:DPSP"),
                ("dpsp-income", "Income:Northwind:DPSP"),
                ("fees", "Expenses:Fees"),
            ]
            .into_iter()
            .filter(|(k, _)| *k != without)
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
        }
    }

    fn fixture() -> String {
        let bytes = std::fs::read("tests/fixtures/desjardins-2026-03.pdf").unwrap();
        crate::pdf::text(&bytes).unwrap()
    }

    fn run(content: &str) -> Result<Extracted, String> {
        extract("x.pdf", content, &open(""), &[])
    }

    /// The fixture without the two number words of the employer contribution,
    /// and with the closing units that follow from it.
    fn without_contribution() -> String {
        fixture()
            .lines()
            .filter(|l| {
                !["Cotisations patronales", "\t1,5000", "\t21,00"]
                    .iter()
                    .any(|t| l.ends_with(t))
            })
            .map(|l| format!("{l}\n"))
            .collect::<String>()
            .replace("51,4000", "49,9000")
    }

    #[test]
    fn extracts() {
        let content = fixture();
        assert!(identify("renamed.pdf", &content, &open("")));
        let ex = run(&content).unwrap();
        assert_eq!(ex.account, "Assets:Desjardins:GRSP");
        assert_eq!(ex.latest, NaiveDate::from_ymd_opt(2026, 3, 31).unwrap());
        assert!(ex.txns.iter().all(Txn::is_balanced));
        // The GRSP table continues on a second page.
        assert_eq!(
            ex.txns.iter().map(Txn::to_beancount).collect::<Vec<_>>(),
            [
                "2026-03-31 * \"Desjardins\" \"GRSP purchases - 2026-03\"\n  \
                 Assets:Desjardins:GRSP  40 DSF-BR @@ 560 CAD\n  \
                 Assets:Desjardins:GRSP  -0.25 DSF-BR @@ 3.5 CAD\n  \
                 Expenses:Fees  3.5 CAD\n  \
                 Assets:Desjardins:GRSP:Cash  -560 CAD\n",
                "2026-03-31 * \"Desjardins\" \"DPSP contributions - 2026-03\"\n  \
                 Assets:Desjardins:DPSP  1.5 DSF-BR @@ 21 CAD\n  \
                 Assets:Desjardins:DPSP  -0.1 DSF-BR @@ 1.4 CAD\n  \
                 Expenses:Fees  1.4 CAD\n  \
                 Income:Northwind:DPSP  -21 CAD\n",
            ]
        );
        assert_eq!(
            ex.balances
                .iter()
                .map(Balance::to_beancount)
                .collect::<Vec<_>>(),
            [
                "2026-04-01 balance Assets:Desjardins:GRSP  1039.75 DSF-BR\n",
                "2026-04-01 balance Assets:Desjardins:GRSP:Cash  0 CAD\n",
                "2026-04-01 balance Assets:Desjardins:DPSP  51.4 DSF-BR\n",
            ]
        );
        assert_eq!(ex.prices.len(), 1);
        assert_eq!(
            ex.prices[0].to_beancount(),
            "2026-03-31 price DSF-BR  14 CAD\n"
        );
    }

    #[test]
    fn month_without_dpsp_contribution() {
        let ex = extract("x.pdf", &without_contribution(), &open("dpsp-income"), &[]).unwrap();
        assert_eq!(
            ex.txns[1].to_beancount(),
            "2026-03-31 * \"Desjardins\" \"DPSP contributions - 2026-03\"\n  \
             Assets:Desjardins:DPSP  -0.1 DSF-BR @@ 1.4 CAD\n  Expenses:Fees  1.4 CAD\n"
        );
    }

    #[test]
    fn refuses_what_it_cannot_book() {
        let refused = |from: &str, to: &str| {
            let content = fixture();
            assert!(content.contains(from), "{from}");
            run(&content.replace(from, to)).unwrap_err()
        };
        // An unknown line, such as a transfer, leaves its units out.
        assert!(refused("Cotisations salariales", "Transfert").contains("don't add up"));
        assert!(refused("1 039,7500", "1 039,7502").contains("don't add up"));
        assert!(refused("\t40,0000", "\t40.0000").contains("don't add up"));
        assert!(refused("\t40,0000", "\t-40,0000").contains("cannot read"));
        assert!(refused("31 mars 2026", "31 mar 2026").contains("closing date"));
        assert!(refused("Cotisations salariales", "Cotisations patronales").contains("employer"));
        assert!(refused("Changement de la valeur", OPENING).contains("more than one fund"));
        for missing in ["symbol", "cash", "dpsp", "dpsp-income", "fees"] {
            let error = extract("x.pdf", &fixture(), &open(missing), &[]).unwrap_err();
            assert_eq!(error, format!("account has no {missing} metadata"));
        }
    }

    #[test]
    fn parses_numbers_and_dates() {
        assert_eq!(parse_number("2 468,1357"), Some(Decimal::new(24681357, 4)));
        assert_eq!(parse_number("-3,50 $"), Some(Decimal::new(-350, 2)));
        for text in [
            "4",
            "100,00 %",
            "Coût",
            ",",
            "1,2,3",
            "123456789012345678901,00",
        ] {
            assert_eq!(parse_number(text), None, "{text}");
        }
        let date = |text: &str| parse_date(&format!("junk{CLOSING}{text}"));
        assert_eq!(date("28 févr. 2026"), NaiveDate::from_ymd_opt(2026, 2, 28));
        assert_eq!(date("31 déc. 2026"), NaiveDate::from_ymd_opt(2026, 12, 31));
        assert_eq!(date("31 févr. 2026"), None);
    }
}
