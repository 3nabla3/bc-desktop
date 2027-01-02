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
  openings: Opening[];
};
// At most one per account. `problem`: why Beanbook can't edit it.
export type Opening = {
  account: string;
  date: string;
  amount: Amount | null;
  problem: string | null;
};

// Mirrors src-tauri/src/project.rs. Files the rows with exactly this payee and description.
export type Rule = { payee?: string; description: string; account: string };
// What an import used for an account. No files: "No file this month" was ticked.
export type ImportRecord = { day: string; files: string[] };
// By month ("YYYY-MM"), then by account.
export type Imports = Partial<
  Record<string, Partial<Record<string, ImportRecord>>>
>;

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
  opening: OpeningCheck | null;
};
// What the import found about the account's opening balance.
export type OpeningCheck =
  // The month is older than the ledger: to confirm.
  | { kind: "move"; opening: Balance }
  // First import: start from this balance, or import the earlier months first.
  | {
      kind: "start";
      opening: Balance;
      current: Amount;
      earlier_month: string | null;
    }
  // First import of files without balances.
  | { kind: "ask"; date: string; currency: string }
  // Only a warning. The closing balance minus the ledger's, and the last transaction before the month.
  | { kind: "differs"; difference: Amount; last: string | null };
export type Prepared = {
  files: ImportFile[];
  unrecognized: string[];
  // Files with nothing for the month.
  skipped: StatementFile[];
  errors: string[];
  transfers: Transfer[];
  checklist: ChecklistItem[];
  // The project's.
  rules: Rule[];
};
// A dropped file and the months ("YYYY-MM") it has rows in, oldest first.
export type StatementFile = { path: string; months: string[] };
// An account found in the files dropped in the setup.
export type Statement = {
  // The same each time the files are read.
  id: string;
  files: StatementFile[];
  // Suggested, and dated by the first transaction.
  open: Open;
  starting_balance: Amount | null;
  // Those that need a category.
  txns: Txn[];
};
export type Inspected = {
  statements: Statement[];
  unrecognized: string[];
  errors: { path: string; message: string }[];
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

// Mirrors src-tauri/src/importers/mod.rs.
export type ImporterField = {
  key: string;
  label: string;
  help: string;
  // "file": read from the file in the setup.
  kind: "file" | "account" | "text";
  default: string;
};
export type Importer = {
  name: string;
  label: string;
  format: string;
  fields: ImporterField[];
};
