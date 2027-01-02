//! What the import checks about each account's opening balance before writing anything.

use crate::import::{first_of_month, holds_money, inferred, is_opening_balance, posting_key};
use crate::ledger::Ledger;
use crate::model::{Amount, Balance, Open};
use chrono::{Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;

/// Amounts have their sign in the ledger.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpeningCheck {
    /// The month is older than the ledger's: the opening balance has to move to it.
    Move { opening: Balance },
    /// The account's first import, and the ledger doesn't have what the account had before it.
    Start {
        opening: Balance,
        /// What the ledger has.
        current: Amount,
        /// The oldest month (`YYYY-MM`) before this one that the given files have.
        earlier_month: Option<String>,
    },
    /// The account's first import, from a file without balances.
    Ask { date: NaiveDate, currency: String },
    /// Something before this month is missing or wrong.
    Differs {
        /// The closing balance minus what the ledger will have.
        difference: Amount,
        /// The last transaction before this month.
        last: Option<NaiveDate>,
    },
}

/// The month of an account's files.
pub struct Month<'a> {
    pub first: NaiveDate,
    /// Every row, also those the ledger has, once.
    pub rows: &'a [(NaiveDate, Decimal)],
    /// What the import adds to the account.
    pub new: &'a [(NaiveDate, Decimal)],
    /// None when the files have no balances.
    pub closing: Option<&'a Balance>,
    pub earlier_month: Option<String>,
}

fn sum_before(date: NaiveDate, moves: &[(NaiveDate, Decimal)]) -> Decimal {
    let moves = moves.iter().filter(|(on, _)| *on < date);
    moves.map(|(_, number)| *number).sum()
}

/// As the app shows it: a debt is positive.
fn shown(account: &str, number: Decimal, currency: &str) -> Amount {
    let is_debt = account.starts_with("Liabilities:");
    Amount::new(if is_debt { -number } else { number }, currency)
}

/// None when there is nothing to say. An error is a problem that blocks the import.
pub fn check(open: &Open, month: Month, ledger: &Ledger) -> Result<Option<OpeningCheck>, String> {
    let account = &open.account;
    let [currency] = &open.currencies[..] else {
        return Ok(None);
    };
    if !holds_money(account) || (month.closing.is_none() && month.rows.is_empty()) {
        return Ok(None);
    }
    let first = month.first;
    let next = first + Months::new(1);

    // (date in the ledger, date in the account's statement, number)
    let entries: Option<Vec<(NaiveDate, NaiveDate, Decimal)>> = ledger
        .txns
        .iter()
        .filter(|t| !is_opening_balance(t))
        .flat_map(|t| t.postings.iter().map(move |p| (t, p)))
        .filter(|(_, p)| p.account == *account)
        .map(|(t, p)| {
            let amount = p.amount.clone().or_else(|| inferred(t, p)?.amount)?;
            let (_, date, ..) = posting_key(t, p)?;
            Some((t.date, date, amount.number))
        })
        .collect();
    // shortcut: no check when an elided amount balances a cost or a price; infer those too if a ledger written by hand needs it.
    let Some(entries) = entries else {
        return Ok(None);
    };
    let opening = ledger.opening(account);
    let editable = || match opening.and_then(|o| o.problem.clone()) {
        Some(problem) => Err(problem),
        None => Ok(()),
    };
    let later = opening.filter(|o| o.date >= next);
    let start = match opening.map(|o| &o.amount) {
        None => Decimal::ZERO,
        Some(Some(amount)) => amount.number,
        Some(None) => return editable().map(|()| None),
    };

    let has_earlier = entries.iter().any(|(_, date, _)| *date < first);
    let has_own = entries
        .iter()
        .any(|(_, date, _)| (first..next).contains(date));
    let next_entry = entries
        .iter()
        .map(|(_, date, _)| *date)
        .filter(|date| *date >= next)
        .min();

    // The day whose start the closing balance is for.
    let closing_date = month.closing.map_or(next, |b| b.date);
    let closing = month.closing.map(|b| b.amount.number);
    let in_ledger: Vec<_> = entries
        .iter()
        .map(|(date, _, number)| (*date, *number))
        .chain(opening.map(|o| (o.date, start)))
        .collect();
    let expected = sum_before(closing_date, &in_ledger) + sum_before(closing_date, month.new);
    let moved = sum_before(closing_date, month.rows);
    let difference = closing.map(|closing| closing - expected);
    // With a later opening balance, the same amount would be counted twice.
    if difference.is_some_and(|d| d.is_zero()) && later.is_none() {
        return Ok(None);
    }

    let in_statements: Vec<_> = entries
        .iter()
        .map(|(_, date, number)| (*date, *number))
        .collect();
    // What makes the account have `closing` after this month's rows.
    let needed = |closing: Decimal| Balance {
        date: first,
        account: account.clone(),
        amount: Amount::new(
            closing - moved - sum_before(first, &in_statements),
            currency,
        ),
    };

    let later_start = match later {
        Some(later) => Some(later.date).filter(|_| !entries.is_empty()),
        None => next_entry.filter(|_| !has_earlier && !has_own),
    };
    if let Some(later_start) = later_start.map(first_of_month) {
        let is_previous = later_start == next;
        let matches = closing.map_or(is_previous, |closing| closing == start);
        if !matches && !is_previous {
            let missing = later_start - Months::new(1);
            return Err(format!("import {} first", missing.format("%B %Y")));
        }
        editable()?;
        if !matches {
            return Err(format!(
                "the closing balance of {} is {}, but the next month starts with {}: correct the opening balance in Edit account",
                first.format("%B %Y"),
                shown(account, closing.unwrap_or_default(), currency),
                shown(account, start, currency),
            ));
        }
        let opening = needed(closing.unwrap_or(start));
        let is_same = match ledger.opening(account) {
            Some(old) => old.date == first && start == opening.amount.number,
            None => opening.amount.number.is_zero(),
        };
        return Ok((!is_same).then_some(OpeningCheck::Move { opening }));
    }

    let starts_here = opening.is_some_and(|o| (first..next).contains(&o.date));
    match closing {
        Some(closing) if !(has_earlier || starts_here && has_own) => {
            editable()?;
            let opening = needed(closing);
            // Only a later opening balance, to replace.
            if expected == closing {
                return Ok(Some(OpeningCheck::Move { opening }));
            }
            Ok(Some(OpeningCheck::Start {
                opening,
                current: Amount::new(expected - moved, currency),
                earlier_month: month.earlier_month,
            }))
        }
        Some(closing) => Ok(Some(OpeningCheck::Differs {
            difference: Amount::new(closing - expected, currency),
            last: entries
                .iter()
                .map(|(date, ..)| *date)
                .filter(|date| *date < first)
                .max(),
        })),
        None if entries.is_empty() && opening.is_none_or(|o| o.date >= next) => {
            editable()?;
            Ok(Some(OpeningCheck::Ask {
                date: first,
                currency: currency.clone(),
            }))
        }
        None => Ok(None),
    }
}
