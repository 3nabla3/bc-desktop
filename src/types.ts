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
