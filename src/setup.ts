// The accounts of the setup: what the statements suggest, with the user's edits on top.

import type { Open, Statement, StatementFile } from "./types";

export type Edit = {
  /** Typed, not checked yet. */
  typedName?: string;
  account?: string;
  currency?: string;
  /** Importer fields, by key. */
  fields?: Record<string, string>;
  /** As typed. */
  balance?: string;
};
/** By statement id, so they survive reading the files again. */
export type Edits = Record<string, Edit>;

/** Fields that weren't edited follow the new name of the account they point to. */
export function withEdits(statements: Statement[], edits: Edits): Statement[] {
  const names = new Map(
    statements.map(({ id, open }) => [
      open.account,
      edits[id]?.account ?? open.account,
    ]),
  );
  const named = (account: string) => names.get(account) ?? account;
  return statements.map((statement) => {
    const { open } = statement;
    const { currency, fields } = edits[statement.id] ?? {};
    return {
      ...statement,
      open: {
        ...open,
        account: named(open.account),
        currencies: currency === undefined ? open.currencies : [currency],
        meta: Object.fromEntries(
          Object.entries(open.meta).map(([key, value]) => [
            key,
            fields?.[key] ?? named(value),
          ]),
        ),
      },
    };
  });
}

/** Also in the edited fields that point to it. */
export function renameAccount(
  edits: Edits,
  id: string,
  before: string,
  after: string,
): Edits {
  const renamed: Edits = Object.fromEntries(
    Object.entries(edits).map(([key, edit]) => [
      key,
      {
        ...edit,
        fields: Object.fromEntries(
          Object.entries(edit.fields ?? {}).map(([field, value]) => [
            field,
            value === before ? after : value,
          ]),
        ),
      },
    ]),
  );
  return {
    ...renamed,
    [id]: { ...renamed[id], account: after, typedName: undefined },
  };
}

/** `1,234.50` as "1234.50". Empty stays empty, and null isn't a number. */
export function parseAmount(text: string): string | null {
  const compact = text.replace(/\s/g, "");
  const isNumber = /^-?(\d+|\d{1,3}(,\d{3})+)(\.\d+)?$/.test(compact);
  return isNumber || !compact ? compact.replace(/,/g, "") : null;
}

/** The opposite of a decimal string. */
export const negate = (number: string) =>
  number.startsWith("-") ? number.slice(1) : `-${number}`;

export const isDebt = ({ account }: { account: string }) =>
  account.startsWith("Liabilities:");

/** Accounts without a currency hold fund units, which also need a purchase cost. */
export const hasStartingBalance = (
  open: Pick<Open, "account" | "currencies">,
) => /^(Assets|Liabilities):/.test(open.account) && open.currencies.length > 0;

/** What the balance field shows: what the user typed, or what the files tell. */
export function balanceText(statement: Statement, edit: Edit | undefined) {
  const number = statement.starting_balance?.number ?? "";
  return (
    edit?.balance ??
    (number && isDebt(statement.open) ? negate(number) : number)
  );
}

export const isCurrency = (text: string) => /^[A-Z][A-Z0-9'._-]*$/.test(text);

/** The dropped files still to import once `month` is. */
export const withoutMonth = (files: StatementFile[], month: string) =>
  files
    .map((file) => ({
      ...file,
      months: file.months.filter((other) => other !== month),
    }))
    .filter(({ months }) => months.length > 0);

export const unique = (values: string[]) => [...new Set(values)];
