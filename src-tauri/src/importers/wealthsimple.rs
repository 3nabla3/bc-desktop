use super::{Extracted, RENAMED, field, monthly_balances, suggest};
use crate::model::{Amount, Cost, Open, Posting, Txn};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

const HEADER: &str = "\"date\",\"transaction\",\"description\",\"amount\",\"balance\",\"currency\"";

/// `<type>-monthly-statement-transactions-<id>-<date>.csv` -> (type as part of an account name, id).
fn parse_name(file_name: &str) -> Option<(String, &str)> {
    let (kind, rest) = file_name.split_once("-monthly-statement-transactions-")?;
    let (id, _) = rest.split_once('-')?;
    let kind = kind.replace(|c: char| !c.is_alphanumeric(), "-");
    let mut kind = kind.trim_matches('-').chars();
    let kind: String = kind.next()?.to_uppercase().chain(kind).collect();
    (!id.is_empty()).then_some((kind, id))
}

pub fn detect(file_name: &str, content: &str) -> Option<Result<Open, String>> {
    content.starts_with(HEADER).then(|| {
        let (kind, id) = parse_name(file_name).ok_or(RENAMED)?;
        // Rows about lent shares have the security in place of the currency.
        let currency = csv::Reader::from_reader(content.as_bytes())
            .into_records()
            .filter_map(Result::ok)
            .find(|rec| !matches!(&rec[1], "LOAN" | "RECALL"))
            .map(|rec| rec[5].to_string());
        Ok(suggest(
            "wealthsimple",
            &format!("Assets:Wealthsimple:{kind}:Cash"),
            currency.as_deref(),
            &[("account-id", id)],
        ))
    })
}

pub fn identify(file_name: &str, content: &str, open: &Open) -> bool {
    let Some(id) = open.meta.get("account-id") else {
        return false;
    };
    // The export only has the account ID in its file name.
    content.starts_with(HEADER) && file_name.contains(&format!("-{id}-"))
}

/// Split "SYMBOL - security name: event" into a payee, a shorter narration and
/// metadata (security name, dates mentioned in the text).
fn describe(description: &str) -> (Option<String>, String, BTreeMap<String, String>) {
    let mut meta = BTreeMap::new();
    let mut payee = None;
    let mut text = description.to_string();
    if let Some((symbol, rest)) = description.split_once(" - ")
        && let Some((name, event)) = rest.split_once(": ")
        && !symbol.is_empty()
        && symbol
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.')
    {
        payee = Some(symbol.to_string());
        meta.insert("security".into(), name.to_string());
        text = event.to_string();
    }
    for (key, phrase, close) in [
        ("executed", "(executed at ", ")"),
        ("received", "received on ", ""),
        ("record-date", "record date of ", ""),
    ] {
        let Some(start) = text.find(phrase) else {
            continue;
        };
        let date_at = start + phrase.len();
        let Some(date) = text.get(date_at..date_at + 10) else {
            continue;
        };
        if NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
            continue;
        }
        let end = date_at
            + 10
            + if text[date_at + 10..].starts_with(close) {
                close.len()
            } else {
                0
            };
        meta.insert(key.into(), date.to_string());
        let head = text[..start].trim_end();
        text = format!("{}{}", head.strip_suffix(',').unwrap_or(head), &text[end..]);
    }
    (payee, text.trim_matches([' ', ',']).to_string(), meta)
}

/// "Bought 8.0000 shares at $30.12 per share" -> (bought, shares, price).
fn parse_trade(event: &str) -> Option<(bool, Decimal, Decimal)> {
    let w: Vec<&str> = event.split_whitespace().collect();
    let [side, shares, "shares", "at", price, ..] = w[..] else {
        return None;
    };
    let num = |s: &str| s.replace(',', "").parse::<Decimal>().ok();
    Some((
        side == "Bought",
        num(shares)?,
        num(price.strip_prefix('$')?)?,
    ))
    .filter(|_| matches!(side, "Bought" | "Sold"))
}

pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    _opens: &[Open],
) -> Result<Extracted, String> {
    if !identify(file_name, content, open) {
        return Err("not a Wealthsimple statement for this account".into());
    }
    let (dividends, lending, gains) = (
        field(open, "dividends")?,
        field(open, "stock-lending")?,
        field(open, "capital-gains")?,
    );
    // Securities live next to the cash account: Assets:WS:TFSA:Cash -> Assets:WS:TFSA:<SYMBOL>.
    let parent = open
        .account
        .rsplit_once(':')
        .ok_or("cash account has no parent")?
        .0;
    let mut txns = Vec::new();
    let mut latest: Option<NaiveDate> = None;
    // (date, cash balance after that row) of the cash rows.
    let mut balances = Vec::new();
    for (i, rec) in csv::Reader::from_reader(content.as_bytes())
        .records()
        .enumerate()
    {
        let line = i + 2;
        let rec = rec.map_err(|e| format!("line {line}: {e}"))?;
        let err = |e: &dyn std::fmt::Display| format!("line {line}: {e}");
        let date = NaiveDate::parse_from_str(&rec[0], "%Y-%m-%d").map_err(|e| err(&e))?;
        let (kind, description, currency) = (&rec[1], &rec[2], &rec[5]);
        latest = latest.max(Some(date));
        // Shares going out on loan and coming back stay ours: nothing to book.
        if kind == "LOAN" || kind == "RECALL" {
            continue;
        }
        if !open.currencies.is_empty() && !open.currencies.iter().any(|c| c == currency) {
            return Err(format!("line {line}: unsupported {kind} row in {currency}"));
        }
        let amount: Decimal = rec[3].parse().map_err(|e| err(&e))?;
        let balance: Decimal = rec[4].parse().map_err(|e| err(&e))?;
        balances.push((date, Amount::new(balance, currency)));

        let (payee, narration, mut meta) = describe(description);
        meta.insert("type".into(), kind.to_string());
        let cash = Posting::new(&open.account, Some(Amount::new(amount, currency)));
        let income = |acc: &str| Posting::new(acc, Some(Amount::new(-amount, currency)));
        let postings = match kind {
            "BUY" | "SELL" => {
                let (bought, shares, price) = parse_trade(&narration)
                    .ok_or_else(|| err(&format!("cannot parse {kind}: {description}")))?;
                let symbol = payee
                    .as_deref()
                    .ok_or_else(|| err(&"trade without a symbol"))?;
                let mut security = Posting::new(
                    &format!("{parent}:{}", symbol.replace('.', "-")),
                    Some(Amount::new(if bought { shares } else { -shares }, symbol)),
                );
                security.price = Some(Amount::new(price, currency));
                if bought {
                    // The listed price is rounded, so the cost is the cash paid: `{{total}}`.
                    security.cost = Some(Cost {
                        amount: Some(Amount::new(-amount, currency)),
                        total: true,
                    });
                    vec![cash, security]
                } else {
                    // Sales reduce existing lots (`{}`); the difference with their cost is a gain.
                    security.cost = Some(Cost {
                        amount: None,
                        total: false,
                    });
                    vec![cash, security, Posting::new(gains, None)]
                }
            }
            "DIV" => vec![cash, income(dividends)],
            "FPLINT" => vec![cash, income(lending)],
            _ => vec![cash],
        };
        txns.push(Txn {
            date,
            flag: '*',
            payee,
            narration,
            meta,
            postings,
        });
    }
    if balances.is_empty() {
        return Err("no cash rows".into());
    }
    // Rows are oldest first: this keeps their order within a day.
    balances.sort_by_key(|(date, _)| *date);
    Ok(Extracted {
        account: open.account.clone(),
        importer: "wealthsimple".into(),
        txns,
        balances: monthly_balances(&open.account, balances),
        prices: vec![],
        latest: latest.ok_or("no rows")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Balance;

    const NAME: &str = "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-01.csv";
    const FILE: &str = include_str!(
        "../../tests/fixtures/TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-01.csv"
    );
    const OVERLAP_NAME: &str =
        "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-15-overlap.csv";
    const OVERLAP: &str = include_str!(
        "../../tests/fixtures/TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-15-overlap.csv"
    );

    fn open(id: &str) -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
            account: "Assets:WS:TFSA:Cash".into(),
            currencies: vec!["CAD".into()],
            meta: BTreeMap::from([
                ("importer".into(), "wealthsimple".into()),
                ("account-id".into(), id.into()),
                ("dividends".into(), "Income:Dividends".into()),
                ("stock-lending".into(), "Income:StockLending".into()),
                ("capital-gains".into(), "Income:CapitalGains".into()),
            ]),
        }
    }

    fn amt(s: &str, c: &str) -> Option<Amount> {
        Some(Amount::new(s.parse().unwrap(), c))
    }

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    #[test]
    fn identifies() {
        let o = open("ZZ1234567CAD");
        assert!(identify(NAME, FILE, &o));
        assert!(identify(OVERLAP_NAME, OVERLAP, &o));
        assert!(!identify(NAME, FILE, &open("ZZ7654321CAD")));
        assert!(!identify("statement.csv", FILE, &o));
        assert!(!identify(
            NAME,
            &FILE.replacen("\"balance\"", "\"total\"", 1),
            &o
        ));
        let opens = [open("ZZ7654321CAD"), o.clone()];
        assert_eq!(super::super::identify(NAME, FILE, &opens), Some(&opens[1]));
    }

    #[test]
    fn extracts() {
        let ex = extract(NAME, FILE, &open("ZZ1234567CAD"), &[]).unwrap();
        assert_eq!(ex.account, "Assets:WS:TFSA:Cash");
        // The RECALL row is the latest row but moves no cash.
        assert_eq!(ex.latest, d(3, 25));
        assert_eq!(
            ex.balances,
            vec![Balance {
                date: d(3, 21),
                account: "Assets:WS:TFSA:Cash".into(),
                amount: amt("822.29", "CAD").unwrap()
            }]
        );
        let t = &ex.txns;
        // LOAN and RECALL are skipped.
        assert_eq!(
            t.iter()
                .map(|t| t.meta["type"].as_str())
                .collect::<Vec<_>>(),
            ["EFT", "BUY", "FPLINT", "DIV", "SELL"]
        );
        assert!(
            t.iter()
                .all(|t| t.postings[0].account == "Assets:WS:TFSA:Cash")
        );

        // Contribution: single posting.
        assert_eq!(
            t[0].postings,
            vec![Posting::new("Assets:WS:TFSA:Cash", amt("1000.00", "CAD"))]
        );
        assert_eq!(t[0].narration, "Deposit");

        // Buy: cost is the cash paid per share, price the listed one.
        let buy = &t[1];
        assert_eq!(buy.payee.as_deref(), Some("ABCD"));
        assert_eq!(buy.narration, "Bought 8.0000 shares at $30.12 per share");
        assert_eq!(
            buy.meta["security"],
            "Example Index Fund - Total Market ETF"
        );
        assert_eq!(buy.meta["executed"], "2026-03-03");
        assert_eq!(
            buy.postings,
            vec![
                Posting::new("Assets:WS:TFSA:Cash", amt("-241.00", "CAD")),
                Posting {
                    account: "Assets:WS:TFSA:ABCD".into(),
                    amount: amt("8.0000", "ABCD"),
                    cost: Some(Cost {
                        amount: amt("241.00", "CAD"),
                        total: true
                    }),
                    price: amt("30.12", "CAD"),
                    price_total: false,
                },
            ]
        );

        assert_eq!(
            t[2].postings,
            vec![
                Posting::new("Assets:WS:TFSA:Cash", amt("0.04", "CAD")),
                Posting::new("Income:StockLending", amt("-0.04", "CAD")),
            ]
        );

        let div = &t[3];
        assert_eq!(div.narration, "Cash dividend distribution");
        assert_eq!(div.meta["received"], "2026-03-16");
        assert_eq!(div.meta["record-date"], "2026-03-09");
        assert_eq!(
            div.postings[1],
            Posting::new("Income:Dividends", amt("-1.25", "CAD"))
        );

        let sell = &t[4];
        assert_eq!(sell.postings[1].amount, amt("-2.0000", "ABCD"));
        assert_eq!(sell.postings[1].price, amt("31.00", "CAD"));
        assert_eq!(sell.postings[2], Posting::new("Income:CapitalGains", None));

        let ex = extract(OVERLAP_NAME, OVERLAP, &open("ZZ1234567CAD"), &[]).unwrap();
        assert_eq!(ex.txns.len(), 3);
        let balances: Vec<_> = ex.balances.iter().map(|b| (b.date, &b.amount)).collect();
        assert_eq!(
            balances,
            [
                (d(3, 21), &amt("822.29", "CAD").unwrap()),
                (d(4, 3), &amt("722.29", "CAD").unwrap())
            ]
        );
    }

    #[test]
    fn rejects_cash_rows_in_another_currency() {
        let file = FILE.replacen("\"1000.00\",\"CAD\"", "\"1000.00\",\"USD\"", 1);
        assert!(extract(NAME, &file, &open("ZZ1234567CAD"), &[]).is_err());
    }
}
