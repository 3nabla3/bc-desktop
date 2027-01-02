// Which months were imported, from what each import recorded in the project file.

import type { ImportRecord, Imports, Open } from "./types";

/**
 * "partial": an account is missing, or was imported before the month ended.
 * "neutral": nothing to say, such as before the first import.
 */
export type MonthState = "imported" | "partial" | "missed" | "neutral";

/** Imported once the month was over, so nothing of it can be missing. */
export const isDone = (record: ImportRecord | undefined, month: string) =>
  !!record && record.day.slice(0, 7) > month;

/** Its file is expected that month, as on the import's checklist. */
const isExpected = (open: Open, month: string) =>
  !!open.meta.importer && open.date.slice(0, 7) <= month;

export function monthState(
  month: string,
  imports: Imports,
  opens: Open[],
  currentMonth: string,
): MonthState {
  const records = imports[month];
  if (records)
    return opens
      .filter((open) => isExpected(open, month))
      .every(({ account }) => isDone(records[account], month))
      ? "imported"
      : "partial";
  const isAfterFirst = Object.keys(imports).some((other) => other < month);
  return isAfterFirst && month < currentMonth ? "missed" : "neutral";
}

export type MonthAccount = {
  account: string;
  importer?: string;
  record?: ImportRecord;
};

/** The accounts recorded or expected that month. Those no longer in the ledger are last. */
export function monthAccounts(
  month: string,
  imports: Imports,
  opens: Open[],
): MonthAccount[] {
  const records = imports[month] ?? {};
  const inLedger = opens
    .filter((open) => records[open.account] || isExpected(open, month))
    .map(({ account, meta }) => ({
      account,
      importer: meta.importer,
      record: records[account],
    }));
  const closed = Object.entries(records)
    .filter(([account]) => !opens.some((open) => open.account === account))
    .map(([account, record]) => ({ account, record }));
  return [...inLedger, ...closed];
}
