//! Importers for CSV files, and for PDFs through the text of `pdf::text`. Each one is matched to an account by the `importer:`
//! metadata on its `open` directive.

use crate::model::{Balance, Open, Price, Txn};
use chrono::NaiveDate;

mod adp_paystub;
mod desjardins;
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
    ("desjardins", desjardins::identify, desjardins::extract),
];

/// ADP Canada and Desjardins only print dollar signs.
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
        (
            "desjardins",
            vec!["symbol", "cash", "dpsp", "dpsp-income", "fees"],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn pdfs(dir: &Path) -> Vec<PathBuf> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        entries
            .into_iter()
            .flat_map(|p| match p.is_dir() {
                true => pdfs(&p),
                false => vec![p],
            })
            .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
            .collect()
    }

    /// Real documents never enter this repository: this reads them where they are.
    /// `BEANBOOK_PDF_ARCHIVE=<folder> cargo test archive -- --ignored --nocapture`
    #[test]
    #[ignore = "needs BEANBOOK_PDF_ARCHIVE"]
    fn reads_every_pdf_of_the_archive() {
        let archive = std::env::var("BEANBOOK_PDF_ARCHIVE").unwrap();
        let open = |importer: &str, account: &str| Open {
            date: NaiveDate::MIN,
            account: account.into(),
            currencies: vec![],
            // Every field holds its own name, so the output shows which one was used.
            meta: importer_fields()
                .into_iter()
                .filter(|(name, _)| *name == importer)
                .flat_map(|(_, keys)| keys)
                .chain(["importer"])
                .map(|key| (key, if key == "importer" { importer } else { key }))
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        };
        let opens = [open("adp-paystub", "salary"), open("desjardins", "grsp")];
        let read = |path: &PathBuf| -> Result<Extracted, String> {
            let content = crate::pdf::text(&std::fs::read(path).map_err(|e| e.to_string())?)?;
            let open = identify("x.pdf", &content, &opens).ok_or("unrecognized")?;
            extract("x.pdf", &content, open, &opens)
        };
        let paths = pdfs(Path::new(&archive));
        assert!(!paths.is_empty());
        let failed: Vec<String> = paths
            .iter()
            .filter_map(|path| match read(path) {
                Ok(ex) => {
                    let txns = ex.txns.iter().map(Txn::to_beancount);
                    let balances = ex.balances.iter().map(Balance::to_beancount);
                    let prices = ex.prices.iter().map(Price::to_beancount);
                    txns.chain(balances)
                        .chain(prices)
                        .for_each(|t| print!("{t}"));
                    None
                }
                Err(e) => Some(format!("{}: {e}", path.display())),
            })
            .collect();
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }
}
