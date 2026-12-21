//! Minimal beancount reader: options, includes, open + metadata,
//! transactions' date/postings, balance. And the append-only writer.

use crate::model::{Balance, Open, Txn};
use serde::Serialize;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Default, Clone, Serialize)]
pub struct Ledger {
    /// `option "title"`.
    pub title: Option<String>,
    /// `option "operating_currency"` (may repeat).
    pub operating_currencies: Vec<String>,
    /// `option "documents"`, as written (relative to the main ledger file).
    pub documents: Option<String>,
    pub opens: Vec<Open>,
    pub txns: Vec<Txn>,
    pub balances: Vec<Balance>,
    /// Parse errors, "file:line: message".
    pub errors: Vec<String>,
}

/// Parse `main` and every file it includes (recursively, globs not needed).
pub fn load(_main: &Path) -> Ledger {
    Ledger::default()
}

/// Append `text` to `path` (created if missing), after a blank line when the
/// file already has content. Never rewrites the file.
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let existing = std::fs::read(path).unwrap_or_default();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if !existing.is_empty() {
        if !existing.ends_with(b"\n") {
            f.write_all(b"\n")?;
        }
        f.write_all(b"\n")?;
    }
    f.write_all(text.as_bytes())
}
