// Mirrors src-tauri/src/model.rs and ledger.rs. Numbers are decimal strings, dates "YYYY-MM-DD".

export type Amount = { number: string; currency: string };
// `{}` (amount null), `{per-unit}` or `{{total}}`.
export type Cost = { amount: Amount | null; total: boolean };
export type Posting = {
  account: string;
  amount: Amount | null;
  cost: Cost | null;
  price: Amount | null;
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
export type Ledger = {
  title: string | null;
  operating_currencies: string[];
  documents: string | null;
  opens: Open[];
  txns: Txn[];
  balances: Balance[];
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
  balances: Balance[];
  latest: string;
};
export type Prepared = {
  files: ImportFile[];
  unrecognized: string[];
  errors: string[];
  accounts: string[];
};
export type Committed = { ledger: Ledger; notes: string[] };

// Mirrors src-tauri/src/lifecycle.rs.
export type RecentProject = {
  path: string;
  folder: string;
  title: string;
  found: boolean;
};
