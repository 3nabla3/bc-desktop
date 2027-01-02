// What an import is about to write, grouped by picked account.

import type { Picks } from "./suggestionQueue";
import type { Amount, ImportFile, Open, Txn } from "./types";

export const ROOTS = ["Expenses", "Income", "Assets", "Liabilities"];

export const rootOf = (account: string) => account.split(":")[0];

export type Position = [file: number, row: number];
/** The two rows of a transfer picked by hand. */
export type Pair = [earlier: Position, later: Position];

export type Entry = {
  /** Among the rows needing a pick, in file then row order. Null when it needs none. */
  number: number | null;
  transaction: Txn;
  /** The statement's account. */
  account: string;
  /** The other side of a transfer picked by hand. */
  other: { account: string; date: string } | null;
  isByRule: boolean;
};

export type Section = {
  kind: "uncategorized" | "picked" | "complete";
  /** The picked account. */
  account: string | null;
  entries: Entry[];
  /** One per currency, none when complete. */
  totals: Amount[];
};

const decimals = (number: string) => number.split(".")[1]?.length ?? 0;

/** Adds whole units of the last decimal, so 0.1 + 0.2 is 0.3. */
function totalsOf(entries: Entry[]): Amount[] {
  const amounts = entries.flatMap(
    ({ transaction }) => transaction.postings[0]?.amount ?? [],
  );
  return [...new Set(amounts.map((amount) => amount.currency))].map(
    (currency) => {
      const numbers = amounts
        .filter((amount) => amount.currency === currency)
        .map((amount) => amount.number);
      const scale = Math.max(...numbers.map(decimals));
      const sum = numbers.reduce(
        (total, number) => total + Math.round(Number(number) * 10 ** scale),
        0,
      );
      return { number: (sum / 10 ** scale).toFixed(scale), currency };
    },
  );
}

/** The sections to show: uncategorized, then by picked account, then complete. */
export function recap(
  files: ImportFile[],
  picks: Picks,
  pairs: Pair[],
  opens: Open[],
  filedByRules: Picks,
): Section[] {
  let count = 0;
  const rows = files.flatMap((file, fileNumber) =>
    file.txns.map((transaction, row) => ({
      key: `${fileNumber}:${row}`,
      number: file.needs_account[row] ? count++ : null,
      transaction,
      account: file.account,
    })),
  );
  const byKey = new Map(rows.map((row) => [row.key, row]));
  // By key of a pair's shown row, the hidden one.
  const hiddenBy = new Map(
    pairs.map(([earlier, later]) => {
      const number = byKey.get(earlier.join(":"))?.number;
      const isEarlierPicked = number != null && picks[number];
      return isEarlierPicked
        ? [earlier.join(":"), later.join(":")]
        : [later.join(":"), earlier.join(":")];
    }),
  );
  const hidden = new Set(hiddenBy.values());

  const uncategorized: Entry[] = [];
  const complete: Entry[] = [];
  const picked = new Map<string, Entry[]>();
  for (const { key, ...row } of rows) {
    if (hidden.has(key)) continue;
    const other = byKey.get(hiddenBy.get(key) ?? "");
    const entry: Entry = {
      ...row,
      other: other
        ? { account: other.account, date: other.transaction.date }
        : null,
      isByRule: row.number !== null && row.number in filedByRules,
    };
    const pick = row.number === null ? null : picks[row.number];
    if (row.number === null) complete.push(entry);
    else if (!pick) uncategorized.push(entry);
    else if (picked.has(pick)) picked.get(pick)?.push(entry);
    else picked.set(pick, [entry]);
  }

  const openOrder = (account: string) =>
    opens.findIndex((open) => open.account === account);
  const accounts = [...picked.keys()].sort(
    (first, second) =>
      ROOTS.indexOf(rootOf(first)) - ROOTS.indexOf(rootOf(second)) ||
      openOrder(first) - openOrder(second),
  );
  const sections: Section[] = [
    {
      kind: "uncategorized",
      account: null,
      entries: uncategorized,
      totals: totalsOf(uncategorized),
    },
    ...accounts.map((account): Section => {
      const entries = picked.get(account) ?? [];
      return { kind: "picked", account, entries, totals: totalsOf(entries) };
    }),
    { kind: "complete", account: null, entries: complete, totals: [] },
  ];
  return sections.filter((section) => section.entries.length > 0);
}
