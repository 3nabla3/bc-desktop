// The user's rules: which account files the rows with one payee and description.

import { identity, type Picks } from "./suggestionQueue";
import type { Rule, Txn } from "./types";

const ruleIdentity = (rule: Rule) =>
  identity({ payee: rule.payee ?? null, narration: rule.description });

/** The rule for the payee and description of `transaction`. The first wins. */
export const ruleFor = (rules: Rule[], transaction: Txn) =>
  rules.find((rule) => ruleIdentity(rule) === identity(transaction));

export const withoutRule = (rules: Rule[], transaction: Txn) =>
  rules.filter((rule) => ruleIdentity(rule) !== identity(transaction));

/** `rules` with one that files the rows like `transaction` in `account`. */
export const withRule = (
  rules: Rule[],
  transaction: Txn,
  account: string,
): Rule[] => [
  ...withoutRule(rules, transaction),
  {
    ...(transaction.payee && { payee: transaction.payee }),
    description: transaction.narration,
    account,
  },
];

/** The account of each row filed by a rule: offered for the row, and not decided by hand. */
export function filedByRules(
  rows: { transaction: Txn; accounts: string[] }[],
  rules: Rule[],
  handPicks: Picks,
): Picks {
  // Reversed, so that the first of several rules wins.
  const accounts = new Map(
    [...rules].reverse().map((rule) => [ruleIdentity(rule), rule.account]),
  );
  const filed: Picks = {};
  rows.forEach((row, number) => {
    const account = accounts.get(identity(row.transaction));
    if (account && !(number in handPicks) && row.accounts.includes(account))
      filed[number] = account;
  });
  return filed;
}

/** The closest row after or before `row` that no rule filed. Past the ends if there is none. */
export function rowToShow(filed: Picks, row: number, step: 1 | -1) {
  let next = row + step;
  while (next in filed) next += step;
  return next;
}
