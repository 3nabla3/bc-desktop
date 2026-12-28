//! Importers for CSV files, and for PDFs through the text of `pdf::text`. Each one is matched to an account by the `importer:`
//! metadata on its `open` directive.

use crate::model::{Balance, Open, Price, Txn};
use chrono::NaiveDate;

mod adp_paystub;
mod scotia_chequing;
mod scotia_visa;
mod wealthsimple;
mod wise;

/// What one source file produced.
#[derive(Debug, Clone, PartialEq)]
pub struct Extracted {
    /// The account the file belongs to (its archive goes under this account).
    pub account: String,
    pub importer: String,
    /// Single-posting transactions carry only the source account's posting;
    /// the other side is picked in the review table. Complete ones balance.
    /// In both, `postings[0]` is the dedup key: the posting on `account`, or
    /// for a pay stub the bank deposit.
    pub txns: Vec<Txn>,
    /// One per balance-column file, dated the day after its latest row.
    pub balances: Vec<Balance>,
    pub prices: Vec<Price>,
    /// Date of the latest row, used to name the archived copy.
    pub latest: NaiveDate,
}

type IdentifyFn = fn(&str, &str, &Open) -> bool;
type ExtractFn = fn(&str, &str, &Open, &[Open]) -> Result<Extracted, String>;

const IMPORTERS: &[(&str, IdentifyFn, ExtractFn)] = &[
    ("scotia-visa", scotia_visa::identify, scotia_visa::extract),
    (
        "scotia-chequing",
        scotia_chequing::identify,
        scotia_chequing::extract,
    ),
    ("wise", wise::identify, wise::extract),
    (
        "wealthsimple",
        wealthsimple::identify,
        wealthsimple::extract,
    ),
    ("adp-paystub", adp_paystub::identify, adp_paystub::extract),
];

/// ADP Canada only prints dollar signs.
const CAD: &str = "CAD";

/// The value of an importer's metadata key on its `open`.
pub fn field<'a>(open: &'a Open, key: &str) -> Result<&'a str, String> {
    open.meta
        .get(key)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .ok_or(format!("account has no {key} metadata"))
}

fn strip_bom(content: &str) -> &str {
    content.strip_prefix('\u{feff}').unwrap_or(content)
}

/// The open whose importer recognizes this file (file name without directory).
pub fn identify<'a>(file_name: &str, content: &str, opens: &'a [Open]) -> Option<&'a Open> {
    let content = strip_bom(content);
    opens.iter().find(|o| {
        let Some(name) = o.meta.get("importer") else {
            return false;
        };
        IMPORTERS
            .iter()
            .any(|(n, id, _)| n == name && id(file_name, content, o))
    })
}

/// Extract with the importer named on `open` (as returned by `identify`).
pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    opens: &[Open],
) -> Result<Extracted, String> {
    let name = open.meta.get("importer").ok_or("account has no importer")?;
    let (_, _, ex) = IMPORTERS
        .iter()
        .find(|(n, _, _)| n == name)
        .ok_or_else(|| format!("unknown importer {name}"))?;
    ex(file_name, strip_bom(content), open, opens)
}

/// Importer names and the metadata keys each one needs on its `open`, for the UI.
pub fn importer_fields() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        ("scotia-visa", vec!["card-last4"]),
        ("scotia-chequing", vec!["account-last4"]),
        ("wise", vec!["fees"]),
        (
            "wealthsimple",
            vec!["account-id", "dividends", "stock-lending", "capital-gains"],
        ),
        (
            "adp-paystub",
            vec![
                "deposit-account",
                "bank-payee",
                "taxes",
                "other-deductions",
                "retirement",
            ],
        ),
    ]
}
