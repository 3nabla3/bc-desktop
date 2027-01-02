import { expect, test } from "bun:test";
import { recap } from "./recap";
import type { ImportFile, Open, Txn } from "./types";

const transaction = (number: string, currency = "CAD"): Txn => ({
  date: "2026-03-10",
  flag: "*",
  payee: null,
  narration: number,
  meta: {},
  postings: [
    {
      account: "Assets:Bank",
      amount: { number, currency },
      cost: null,
      price: null,
      price_total: false,
    },
  ],
});
const file = (
  account: string,
  txns: Txn[],
  needs_account = txns.map(() => true),
): ImportFile => ({
  path: "",
  account,
  importer: "",
  txns,
  duplicates: 0,
  needs_account,
  accounts: [],
  balances: [],
  prices: [],
  latest: "2026-03-31",
});
const opens: Open[] = [
  "Assets:Cash",
  "Income:Salary",
  "Expenses:Rent",
  "Expenses:Food",
].map((account) => ({
  date: "2026-01-01",
  account,
  currencies: [],
  meta: {},
}));

test("skipped rows, then picks by root and open order, then complete rows", () => {
  const files = [
    file(
      "Assets:Bank",
      ["1", "2", "3", "4"].map((number) => transaction(number)),
      [true, false, true, true],
    ),
    file("Assets:Other", [transaction("5"), transaction("6")]),
  ];
  const picks = {
    0: "Assets:Cash",
    1: "Expenses:Food",
    2: null,
    3: "Expenses:Rent",
    4: "Expenses:Food",
  };
  const sections = recap(files, picks, [], opens, { 1: "Expenses:Food" });
  expect(
    sections.map(({ kind, account, entries }) => [
      kind,
      account,
      entries.map((entry) => entry.number),
    ]),
  ).toEqual([
    ["uncategorized", null, [2]],
    ["picked", "Expenses:Rent", [3]],
    ["picked", "Expenses:Food", [1, 4]],
    ["picked", "Assets:Cash", [0]],
    ["complete", null, [null]],
  ]);
  expect(sections.at(-1)?.totals).toEqual([]);
  const byRule = sections
    .flatMap((section) => section.entries)
    .filter((entry) => entry.isByRule);
  expect(byRule.map((entry) => entry.number)).toEqual([1]);
});

test("a pair is shown once, as the earlier row unless it was skipped", () => {
  const later = { ...transaction("7"), date: "2026-03-11" };
  const files = [
    file("Assets:Bank", [transaction("-7")]),
    file("Liabilities:Visa", [later]),
  ];
  const shown = (picks: Record<number, string | null>) =>
    recap(
      files,
      picks,
      [
        [
          [0, 0],
          [1, 0],
        ],
      ],
      opens,
      {},
    ).map(({ account, entries }) => [
      account,
      entries.map(({ number, other }) => [number, other]),
    ]);
  const visa = { account: "Liabilities:Visa", date: "2026-03-11" };
  const bank = { account: "Assets:Bank", date: "2026-03-10" };
  expect(shown({ 0: "Liabilities:Visa", 1: "Assets:Bank" })).toEqual([
    ["Liabilities:Visa", [[0, visa]]],
  ]);
  expect(shown({ 0: "Liabilities:Visa", 1: null })).toEqual([
    ["Liabilities:Visa", [[0, visa]]],
  ]);
  expect(shown({ 0: null, 1: "Assets:Bank" })).toEqual([
    ["Assets:Bank", [[1, bank]]],
  ]);
});

test("totals are exact and per currency", () => {
  const totals = (...transactions: Txn[]) =>
    recap([file("Assets:Bank", transactions)], {}, [], opens, {})[0].totals;
  expect(
    totals(transaction("0.1"), transaction("5", "USD"), transaction("0.2")),
  ).toEqual([
    { number: "0.3", currency: "CAD" },
    { number: "5", currency: "USD" },
  ]);
  expect(totals(transaction("-1.25"), transaction("1"))).toEqual([
    { number: "-0.25", currency: "CAD" },
  ]);
  expect(totals(transaction("-1.10"), transaction("1.1"))).toEqual([
    { number: "0.00", currency: "CAD" },
  ]);
});
