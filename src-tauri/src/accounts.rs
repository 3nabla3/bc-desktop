//! Project view commands: the parsed ledger and "Add account".

use crate::ledger::{self, Ledger};
use crate::model::Open;
use crate::project;
use std::path::Path;

const ROOTS: &[&str] = &["Assets", "Liabilities", "Equity", "Income", "Expenses"];

fn valid_account(name: &str) -> bool {
    let mut parts = name.split(':');
    ROOTS.contains(&parts.next().unwrap_or(""))
        && name.contains(':')
        && parts.all(|p| {
            p.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit())
                && p.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
}

/// Name, currencies and metadata keys of an `open` beancount will accept.
pub fn validate_open(open: &Open) -> Result<(), String> {
    if !valid_account(&open.account) {
        return Err(format!("invalid account name {}", open.account));
    }
    if let Some(c) = open.currencies.iter().find(|c| !valid_currency(c)) {
        return Err(format!("invalid currency {c}"));
    }
    if let Some(k) = open.meta.keys().find(|k| !ledger::is_meta_key(k)) {
        return Err(format!("invalid metadata key {k}"));
    }
    Ok(())
}

pub fn valid_currency(c: &str) -> bool {
    c.starts_with(|c: char| c.is_ascii_uppercase())
        && c.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "'._-".contains(c))
}

#[tauri::command]
pub fn load_ledger(project: String) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    Ok(ledger::load(&p.ledger_path()))
}

/// Append an `open` to `accounts.beancount`, then return the re-parsed ledger.
#[tauri::command]
pub fn add_account(project: String, open: Open) -> Result<Ledger, String> {
    let p = project::load(Path::new(&project))?;
    validate_open(&open)?;
    if ledger::load(&p.ledger_path())
        .opens
        .iter()
        .any(|o| o.account == open.account)
    {
        return Err(format!("{} is already open", open.account));
    }
    // Next to the main ledger, which includes it (that's where scaffold puts it).
    let file = p.ledger_path().with_file_name("accounts.beancount");
    ledger::append(&file, &open.to_beancount()).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(ledger::load(&p.ledger_path()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names() {
        for ok in [
            "Assets:Bank",
            "Expenses:Food:2026",
            "Liabilities:Visa-Card",
            "Income:Salaire-Été",
        ] {
            assert!(valid_account(ok), "{ok}");
        }
        for bad in [
            "Assets",
            "Foo:Bar",
            "Assets:bank",
            "Assets::X",
            "Assets:A B",
            "Assets:X\n2026",
        ] {
            assert!(!valid_account(bad), "{bad}");
        }
    }
}
