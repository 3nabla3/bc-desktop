// The categories offered in the setup, and what the statements say about them.

import { identity, isConfident } from "./suggestionQueue";
import type { Statement, Suggestion, Txn } from "./types";

export type Category = {
  /** The name it has in the catalogue: the same after Rename. */
  id: string;
  description: string;
  /** Selected when the statements can't tell. */
  isCommon: boolean;
};

const common = (id: string, description: string): Category => ({
  id,
  description,
  isCommon: true,
});
const other = (id: string, description: string): Category => ({
  id,
  description,
  isCommon: false,
});

export const CATALOGUE: Category[] = [
  common("Expenses:Groceries", "Supermarket and food shopping"),
  common("Expenses:Restaurants", "Eating out, coffee, delivery"),
  common("Expenses:Health", "Pharmacy, doctor, dentist"),
  other("Expenses:Subscriptions", "Streaming, apps and software"),
  other("Expenses:Transit", "Public transit"),
  other("Expenses:Electricity", "Electricity and heating"),
  other("Expenses:Pets", "Vet and pet food"),
  other("Expenses:Rent", "Rent for your home"),
  other("Expenses:Mortgage", "Mortgage payments"),
  common("Expenses:Home", "Maintenance, furniture, hardware store"),
  other("Expenses:Internet-Phone", "Internet and mobile phone"),
  other("Expenses:Car", "Fuel, parking, repairs"),
  other("Expenses:Taxi", "Taxis and ride sharing"),
  other("Expenses:Fitness", "Gym and sports"),
  common("Expenses:Entertainment", "Movies, games, concerts"),
  common("Expenses:Clothing", "Clothes and shoes"),
  other("Expenses:Electronics", "Computers and devices"),
  common("Expenses:Travel", "Flights and hotels"),
  other("Expenses:Education", "Tuition, books, courses"),
  other("Expenses:Childcare", "Daycare and activities"),
  other("Expenses:Gifts-Donations", "Gifts and charity"),
  other("Expenses:Personal-Care", "Hairdresser, cosmetics"),
  common("Expenses:Fees", "Bank fees and interest charged"),
  other("Expenses:Insurance", "Home, car, health and life insurance"),
  other("Expenses:Taxes", "Income tax and other taxes"),
  common("Income:Salary", "Pay from your employer"),
  common("Income:Interest", "Bank interest received"),
  other("Income:Refunds", "Tax refunds and credits"),
  other("Income:Other", "Anything else you receive"),
];

/** Transactions with the same payee and description. */
export type Merchant = {
  identity: string;
  name: string;
  /** One of them, and the account of its statement. */
  transaction: Txn;
  account: string;
  count: number;
};

/** The most frequent first. */
export function merchantsIn(statements: Statement[]): Merchant[] {
  const merchants = new Map<string, Merchant>();
  for (const { open, txns } of statements)
    for (const transaction of txns) {
      const key = identity(transaction);
      const known = merchants.get(key);
      merchants.set(key, {
        identity: key,
        name: transaction.payee || transaction.narration,
        transaction,
        account: open.account,
        ...known,
        count: (known?.count ?? 0) + 1,
      });
    }
  return [...merchants.values()].sort((a, b) => b.count - a.count);
}

/** What the setup knows about categories. Everything is by category id. */
export type Choices = {
  /** What the user selected or cleared. */
  touched: Record<string, boolean>;
  /** By id: the full name given by the user. */
  names: Record<string, string>;
  /** Added by the user. */
  own: Category[];
};

export const NO_CHOICES: Choices = { touched: {}, names: {}, own: [] };

/** The merchants of each category the model is sure about. Null before its first answer. */
export function foundIn(
  merchants: Merchant[],
  answers: Record<string, Suggestion>,
): Record<string, Merchant[]> | null {
  const answered = merchants.filter((merchant) => merchant.identity in answers);
  if (!answered.length) return null;
  const found: Record<string, Merchant[]> = {};
  for (const merchant of answered) {
    const answer = answers[merchant.identity];
    if (isConfident(answer)) (found[answer.choice] ??= []).push(merchant);
  }
  return found;
}

/** Whether the statements, or habit when they can't tell, ask for it. */
export const isSuggested = (
  category: Category,
  found: Record<string, Merchant[]> | null,
) => (found ? category.id in found : category.isCommon);

/** What the user set wins over what was found. */
export const isSelected = (
  category: Category,
  touched: Choices["touched"],
  found: Record<string, Merchant[]> | null,
) => touched[category.id] ?? isSuggested(category, found);
