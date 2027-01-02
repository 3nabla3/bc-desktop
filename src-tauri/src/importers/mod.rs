//! Importers for CSV files, and for PDFs through the text of `pdf::text`. Each one is matched to an account by the `importer:`
//! metadata on its `open` directive.

use crate::model::{Amount, Balance, Open, Price, Txn};
use chrono::{Datelike, Days, NaiveDate};
use serde::Serialize;
use std::collections::BTreeMap;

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
    /// With a balance column, one per month with rows, dated the day after that month's last row.
    pub balances: Vec<Balance>,
    pub prices: Vec<Price>,
    /// Date of the latest row, used to name the archived copy.
    pub latest: NaiveDate,
}

/// (file name, content): None when the file isn't this importer's, an error when it is but
/// can't tell its account.
type DetectFn = fn(&str, &str) -> Option<Result<Open, String>>;
type IdentifyFn = fn(&str, &str, &Open) -> bool;
type ExtractFn = fn(&str, &str, &Open, &[Open]) -> Result<Extracted, String>;

/// One kind of statement. Serialized for the forms.
#[derive(Debug, Serialize)]
pub struct Importer {
    /// The value of `importer:` on an `open`.
    pub name: &'static str,
    label: &'static str,
    /// What its files look like, for the list of supported statements.
    format: &'static str,
    pub fields: &'static [Field],
    #[serde(skip)]
    detect: DetectFn,
    #[serde(skip)]
    identify: IdentifyFn,
    #[serde(skip)]
    extract: ExtractFn,
}

/// A metadata key an importer needs on its `open`.
#[derive(Debug, Serialize)]
pub struct Field {
    pub key: &'static str,
    label: &'static str,
    help: &'static str,
    pub kind: Kind,
    /// Empty when there is nothing to suggest.
    default: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Read from the file.
    File,
    Account,
    Text,
}

const fn field_of(
    key: &'static str,
    kind: Kind,
    default: &'static str,
    label: &'static str,
    help: &'static str,
) -> Field {
    Field {
        key,
        label,
        help,
        kind,
        default,
    }
}

pub const IMPORTERS: &[Importer] = &[
    Importer {
        name: "scotia-chequing",
        label: "Scotiabank chequing",
        format: "CSV",
        fields: &[field_of(
            "account-last4",
            Kind::File,
            "",
            "Account number",
            "The last 4 digits of the account number, as in the name of the file.",
        )],
        detect: scotia_chequing::detect,
        identify: scotia_chequing::identify,
        extract: scotia_chequing::extract,
    },
    Importer {
        name: "scotia-visa",
        label: "Scotiabank Visa",
        format: "CSV",
        fields: &[field_of(
            "card-last4",
            Kind::File,
            "",
            "Card number",
            "The last 4 digits of the card number.",
        )],
        detect: scotia_visa::detect,
        identify: scotia_visa::identify,
        extract: scotia_visa::extract,
    },
    Importer {
        name: "wise",
        label: "Wise",
        format: "CSV, one per currency",
        fields: &[field_of(
            "fees",
            Kind::Account,
            "Expenses:Fees",
            "Fees for adding money",
            "Wise charges a fee when you top up your balance. Choose the expense account that collects these fees.",
        )],
        detect: wise::detect,
        identify: wise::identify,
        extract: wise::extract,
    },
    Importer {
        name: "wealthsimple",
        label: "Wealthsimple",
        format: "CSV",
        fields: &[
            field_of(
                "account-id",
                Kind::File,
                "",
                "Account ID",
                "The letters and numbers before the date in the name of the file, such as ZZ1234567CAD.",
            ),
            field_of(
                "dividends",
                Kind::Account,
                "Income:Dividends",
                "Dividends",
                "What your investments pay you while you own them.",
            ),
            field_of(
                "stock-lending",
                Kind::Account,
                "Income:Stock-Lending",
                "Stock lending income",
                "What Wealthsimple pays you for lending your shares to others.",
            ),
            field_of(
                "capital-gains",
                Kind::Account,
                "Income:Capital-Gains",
                "Gains and losses when you sell",
                "The difference between what you sell your shares for and what you paid for them.",
            ),
        ],
        detect: wealthsimple::detect,
        identify: wealthsimple::identify,
        extract: wealthsimple::extract,
    },
    Importer {
        name: "adp-paystub",
        label: "ADP pay stub",
        format: "PDF, in French",
        fields: &[
            field_of(
                "deposit-account",
                Kind::Account,
                "Assets:Bank:Chequing",
                "Bank account your pay goes into",
                "Your net pay is recorded as a deposit in this account.",
            ),
            field_of(
                "taxes",
                Kind::Account,
                "Expenses:Taxes",
                "Taxes",
                "Income tax, employment insurance and pension plan deductions.",
            ),
            field_of(
                "other-deductions",
                Kind::Account,
                "Expenses:Insurance",
                "Other deductions",
                "Everything else taken off your pay, such as group insurance.",
            ),
            field_of(
                "retirement",
                Kind::Account,
                "Assets:Retirement:Cash",
                "Retirement savings",
                "The RRSP amount taken off your pay. It is still your money, so this is usually an asset.",
            ),
            field_of(
                "bank-payee",
                Kind::Text,
                "",
                "Your employer's name on your bank statement",
                "Lets Beanbook match the pay stub with the bank deposit.",
            ),
        ],
        detect: adp_paystub::detect,
        identify: adp_paystub::identify,
        extract: adp_paystub::extract,
    },
    Importer {
        name: "desjardins",
        label: "Desjardins group retirement",
        format: "PDF, in French",
        fields: &[
            field_of(
                "cash",
                Kind::Account,
                "Assets:Retirement:Cash",
                "Where your contributions come from",
                "The money taken off your pay waits in this account until the fund is bought.",
            ),
            field_of(
                "dpsp",
                Kind::Account,
                "Assets:Retirement:DPSP",
                "Employer contributions (DPSP)",
                "The fund units your employer buys for you.",
            ),
            field_of(
                "dpsp-income",
                Kind::Account,
                "Income:Employer-Retirement",
                "Income from employer contributions",
                "What your employer pays into the plan is income for you.",
            ),
            field_of(
                "fees",
                Kind::Account,
                "Expenses:Fees",
                "Fund fees",
                "The administration and management fees taken from your fund.",
            ),
            field_of(
                "symbol",
                Kind::Text,
                "DSF-FUND",
                "Short name for the fund",
                "Your fund units are counted under this name. Use capital letters, numbers and dashes.",
            ),
        ],
        detect: desjardins::detect,
        identify: desjardins::identify,
        extract: desjardins::extract,
    },
];

const RENAMED: &str = "The account number is missing from the file name. Give the file its original name back, then drop it again.";

/// The account suggested for a new file: the fields `read` from it, and defaults for the others.
/// Its date is only a placeholder.
fn suggest(importer: &str, account: &str, currency: Option<&str>, read: &[(&str, &str)]) -> Open {
    let defaults = IMPORTERS
        .iter()
        .filter(|i| i.name == importer)
        .flat_map(|i| i.fields)
        .map(|f| (f.key, f.default));
    Open {
        date: NaiveDate::default(),
        account: account.into(),
        currencies: currency.map(String::from).into_iter().collect(),
        // The last value of a key wins.
        meta: defaults
            .chain([("importer", importer)])
            .chain(read.iter().copied())
            .map(|(key, value)| (key.into(), value.into()))
            .collect(),
    }
}

/// A new account for a file that `identify` matches with none. None when no importer reads it.
pub fn detect(file_name: &str, content: &str) -> Option<Result<Open, String>> {
    let content = strip_bom(content);
    IMPORTERS
        .iter()
        .find_map(|i| (i.detect)(file_name, content))
}

/// The importer named on `open`.
pub fn of(open: &Open) -> Option<&'static Importer> {
    let name = open.meta.get("importer")?;
    IMPORTERS.iter().find(|i| i.name == name)
}

/// The balance after the last row of each month, dated the day after it. `rows` are oldest first.
fn monthly_balances(
    account: &str,
    rows: impl IntoIterator<Item = (NaiveDate, Amount)>,
) -> Vec<Balance> {
    // The last value of a key wins.
    let last: BTreeMap<(i32, u32), (NaiveDate, Amount)> = rows
        .into_iter()
        .map(|(date, amount)| ((date.year(), date.month()), (date, amount)))
        .collect();
    last.into_values()
        .map(|(date, amount)| Balance {
            date: date + Days::new(1),
            account: account.into(),
            amount,
        })
        .collect()
}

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
    opens
        .iter()
        .find(|o| of(o).is_some_and(|i| (i.identify)(file_name, content, o)))
}

/// Extract with the importer named on `open` (as returned by `identify`).
pub fn extract(
    file_name: &str,
    content: &str,
    open: &Open,
    opens: &[Open],
) -> Result<Extracted, String> {
    let name = open.meta.get("importer").ok_or("account has no importer")?;
    let importer = of(open).ok_or_else(|| format!("unknown importer {name}"))?;
    (importer.extract)(file_name, strip_bom(content), open, opens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn detects_every_fixture() {
        let read = |name: &str| {
            let bytes = std::fs::read(format!("tests/fixtures/{name}")).unwrap();
            match name.ends_with(".pdf") {
                true => crate::pdf::text(&bytes).unwrap(),
                false => String::from_utf8(bytes).unwrap(),
            }
        };
        let chequing = "scotia-chequing_7350_031426.csv";
        let wise = "statement_12345678_CAD_2026-03-01_2026-03-31.csv";
        let wealthsimple = "TFSA-monthly-statement-transactions-ZZ1234567CAD-2026-03-01.csv";
        let cad: &[&str] = &["CAD"];
        for (name, importer, account, currencies, read_fields) in [
            (
                chequing,
                "scotia-chequing",
                "Assets:Scotia:Chequing",
                cad,
                vec![("account-last4", "7350")],
            ),
            (
                "scotia-visa.csv",
                "scotia-visa",
                "Liabilities:Scotia:Visa",
                cad,
                vec![("card-last4", "4821")],
            ),
            (wise, "wise", "Assets:Wise:CAD", cad, vec![]),
            (
                wealthsimple,
                "wealthsimple",
                "Assets:Wealthsimple:TFSA:Cash",
                cad,
                vec![("account-id", "ZZ1234567CAD")],
            ),
            (
                "Pay Date 2026-03-16.pdf",
                "adp-paystub",
                "Income:Salary",
                cad,
                vec![],
            ),
            (
                "desjardins-2026-03.pdf",
                "desjardins",
                "Assets:Retirement:GRSP",
                &[],
                vec![],
            ),
        ] {
            let content = read(name);
            let open = detect(name, &content).unwrap().unwrap();
            assert_eq!(open.meta["importer"], importer);
            assert_eq!(
                (open.account.as_str(), &open.currencies[..]),
                (
                    account,
                    &currencies.iter().map(|c| c.to_string()).collect::<Vec<_>>()[..]
                )
            );
            for (key, value) in read_fields {
                assert_eq!(open.meta[key], value);
            }
            let keys: Vec<&str> = of(&open).unwrap().fields.iter().map(|f| f.key).collect();
            assert!(keys.iter().all(|k| !open.meta[*k].is_empty()), "{open:?}");
            crate::accounts::validate_open(&open).unwrap();
            let opens = [open];
            assert_eq!(identify(name, &content, &opens), Some(&opens[0]));
            extract(name, &content, &opens[0], &opens).unwrap();
        }
        for name in [chequing, wise, wealthsimple] {
            assert_eq!(detect("march.csv", &read(name)), Some(Err(RENAMED.into())));
        }
        assert_eq!(detect("march.csv", "a,b"), None);
    }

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
            meta: IMPORTERS
                .iter()
                .filter(|i| i.name == importer)
                .flat_map(|i| i.fields)
                .map(|f| f.key)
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
