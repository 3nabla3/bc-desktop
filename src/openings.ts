// Opening balances: what the import asks about them, and the account window's field.

import { isDebt, negate, parseAmount } from "./setup";
import type { Amount, Balance, ChecklistItem, Ledger } from "./types";

/** What the user chose on the Import card, by account. */
export type OpeningChoices = {
  /** The opening balances confirmed with a button. */
  confirmed: Record<string, Balance>;
  /** As typed. */
  typed: Record<string, string>;
};
export const NO_CHOICES: OpeningChoices = { confirmed: {}, typed: {} };

const isSame = (first: Balance | undefined, second: Balance) =>
  first?.date === second.date &&
  first.amount.number === second.amount.number &&
  first.amount.currency === second.amount.currency;

/** The opening balance to write: null if there is none, undefined until the user decides. */
export function chosenOpening(
  { account, opening }: ChecklistItem,
  { confirmed, typed }: OpeningChoices,
): Balance | null | undefined {
  if (opening?.kind === "move" || opening?.kind === "start")
    // The files or the ledger can have changed since it was confirmed.
    return isSame(confirmed[account], opening.opening)
      ? opening.opening
      : undefined;
  if (opening?.kind !== "ask") return null;
  const number = parseAmount(typed[account] ?? "");
  if (!number) return undefined;
  return {
    date: opening.date,
    account,
    amount: {
      number: isDebt({ account }) ? negate(number) : number,
      currency: opening.currency,
    },
  };
}

/** Such as "1,850.50 CAD". A debt is shown as the amount owed. */
export function shownAmount(account: string, { number, currency }: Amount) {
  // `|| 0`: never "-0".
  const shown = Number(isDebt({ account }) ? negate(number) : number) || 0;
  return `${shown.toLocaleString("en", {
    minimumFractionDigits: number.split(".")[1]?.length ?? 0,
  })} ${currency}`;
}

/** The date of the account's opening balance, or of a new one: before its transactions, but not before it opens. */
export function openingDate(
  ledger: Ledger | null,
  account: string | undefined,
  openDate: string,
) {
  const existing = ledger?.openings.find((other) => other.account === account);
  if (existing) return existing.date;
  const [oldest] = (ledger?.txns ?? [])
    .filter(({ postings }) =>
      postings.some((posting) => posting.account === account),
    )
    .map(({ date }) => date)
    .sort();
  const firstOfMonth = oldest ? `${oldest.slice(0, 7)}-01` : openDate;
  return firstOfMonth > openDate ? firstOfMonth : openDate;
}
