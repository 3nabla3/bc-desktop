// Mirrors src-tauri/src/model.rs and ledger.rs. Numbers are decimal strings, dates "YYYY-MM-DD".

export type Amount = { number: string; currency: string };
// `{}` (amount null), `{per-unit}` or `{{total}}`.
export type Cost = { amount: Amount | null; total: boolean };
export type Posting = {
  account: string;
  amount: Amount | null;
  cost: Cost | null;
  price: Amount | null;
  // `@@`: `price` is for all the units.
  price_total: boolean;
};
export type Txn = {
  date: string;
  flag: string;
  payee: string | null;
  narration: string;
  meta: Record<string, string>;
  postings: Posting[];
};
export type Open = {
  date: string;
  account: string;
  currencies: string[];
  meta: Record<string, string>;
};
export type Balance = { date: string; account: string; amount: Amount };
export type Price = { date: string; currency: string; amount: Amount };
export type Ledger = {
  title: string | null;
  operating_currencies: string[];
  documents: string | null;
  opens: Open[];
  txns: Txn[];
  balances: Balance[];
  prices: Price[];
  errors: string[];
};

// Mirrors src-tauri/src/import.rs.
export type ImportFile = {
  path: string;
  account: string;
  importer: string;
  txns: Txn[];
  duplicates: number;
  needs_account: boolean[];
  // Per txn: the accounts its buttons offer, empty when it needs none.
  accounts: string[][];
  balances: Balance[];
  prices: Price[];
  latest: string;
};
// Two statements' rows merged into one transaction. `amount` is positive.
export type Transfer = {
  date: string;
  later_date: string;
  from: string;
  to: string;
  amount: Amount;
};
// One per account with an importer. Nothing is written while one has problems.
export type ChecklistItem = {
  account: string;
  importer: string;
  files: number;
  problems: string[];
};
export type Prepared = {
  files: ImportFile[];
  unrecognized: string[];
  errors: string[];
  transfers: Transfer[];
  checklist: ChecklistItem[];
};
export type Committed = { ledger: Ledger; notes: string[] };

// Mirrors src-tauri/src/lifecycle.rs.
export type RecentProject = {
  path: string;
  folder: string;
  title: string;
  found: boolean;
};

// Mirrors src-tauri/src/suggest.rs.
// "ollama_missing": not found, not running or too old.
export type SuggestionStatus = "ready" | "model_missing" | "ollama_missing";
// In bytes.
export type DownloadProgress = { completed: number; total: number };
export type Suggestion = {
  choice: string;
  confidence: number;
  probabilities: Record<string, number>;
};
export type SuggestError = "model_missing" | { failed: string };
