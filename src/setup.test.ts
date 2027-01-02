import { expect, test } from "bun:test";
import {
  type Category,
  foundIn,
  isSelected,
  type Merchant,
  merchantsIn,
} from "./categories";
import {
  balanceText,
  parseAmount,
  renameAccount,
  withEdits,
  withoutMonth,
} from "./setup";
import type { Statement, Txn } from "./types";

const transaction = (narration: string): Txn => ({
  date: "2026-01-01",
  flag: "*",
  payee: null,
  narration,
  meta: {},
  postings: [],
});
const statement = (
  id: string,
  account: string,
  meta: Record<string, string> = {},
  narrations: string[] = [],
): Statement => ({
  id,
  files: [],
  open: { date: "2026-01-01", account, currencies: ["CAD"], meta },
  starting_balance: null,
  txns: narrations.map(transaction),
});

test("amounts", () => {
  expect(parseAmount("1,234.50")).toBe("1234.50");
  expect(parseAmount(" 1 234 567 ")).toBe("1234567");
  expect(parseAmount("-12.5")).toBe("-12.5");
  expect(parseAmount(" ")).toBe("");
  for (const text of ["1,5", "1,23,456", "12,34.50", "1.2.3", "$5", "abc", "-"])
    expect(parseAmount(text)).toBeNull();
});

test("renaming an account updates the fields that point to it", () => {
  const statements = [
    statement("bank", "Assets:Bank"),
    statement("suggested", "Income:Salary", {
      "deposit-account": "Assets:Bank",
    }),
    statement("edited", "Income:Other", { "deposit-account": "Assets:Cash" }),
  ];
  const edited = { edited: { fields: { "deposit-account": "Assets:Bank" } } };
  const once = renameAccount(edited, "bank", "Assets:Bank", "Assets:Joint");
  const twice = renameAccount(once, "bank", "Assets:Joint", "Assets:Ours");
  for (const [edits, name] of [
    [once, "Assets:Joint"],
    [twice, "Assets:Ours"],
  ] as const) {
    const [bank, ...others] = withEdits(statements, edits);
    expect(bank.open.account).toBe(name);
    expect(others.map(({ open }) => open.meta["deposit-account"])).toEqual([
      name,
      name,
    ]);
  }
});

test("a debt is shown as the amount owed", () => {
  const visa = statement("visa", "Liabilities:Visa");
  visa.starting_balance = { number: "-94.00", currency: "CAD" };
  expect(balanceText(visa, undefined)).toBe("94.00");
  expect(balanceText(visa, { balance: "" })).toBe("");
});

test("merchants are counted once, most frequent first", () => {
  const merchants = merchantsIn([
    statement("a", "Assets:A", {}, ["CAFE", "SHOP"]),
    statement("b", "Assets:B", {}, ["SHOP"]),
  ]);
  expect(merchants.map(({ name, count }) => [name, count])).toEqual([
    ["SHOP", 2],
    ["CAFE", 1],
  ]);
  expect(merchants[0].account).toBe("Assets:A");
});

test("selected: what the user set, then found, or common before any answer", () => {
  const category = (id: string, isCommon: boolean): Category => ({
    id,
    description: "",
    isCommon,
  });
  const [food, pets] = [category("Food", true), category("Pets", false)];
  const merchants: Merchant[] = merchantsIn([
    statement("a", "Assets:A", {}, ["VET", "SHOP"]),
  ]);
  const [vet, shop] = merchants.map(({ identity }) => identity);
  const answer = (choice: string, confidence: number) => ({
    choice,
    confidence,
    probabilities: {},
  });

  expect(foundIn(merchants, {})).toBeNull();
  expect(isSelected(food, {}, null)).toBe(true);
  expect(isSelected(pets, {}, null)).toBe(false);

  const found = foundIn(merchants, {
    [vet]: answer("Pets", 0.85),
    [shop]: answer("Food", 0.84),
  });
  expect(isSelected(pets, {}, found)).toBe(true);
  expect(isSelected(food, {}, found)).toBe(false);
  expect(isSelected(pets, { Pets: false }, found)).toBe(false);
  expect(isSelected(food, { Food: true }, found)).toBe(true);
});

test("an imported month is removed from every file", () => {
  const files = [
    { path: "one.csv", months: ["2026-07"] },
    { path: "wide.csv", months: ["2026-07", "2026-08"] },
  ];
  expect(withoutMonth(files, "2026-07")).toEqual([
    { path: "wide.csv", months: ["2026-08"] },
  ]);
});
