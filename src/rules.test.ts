import { expect, test } from "bun:test";
import {
  filedByRules,
  rowToShow,
  ruleFor,
  withoutRule,
  withRule,
} from "./rules";
import type { Rule, Txn } from "./types";

const FOOD = "Expenses:Food";
const FUN = "Expenses:Fun";

const transaction = (narration: string, payee: string | null = null): Txn => ({
  date: "2026-01-01",
  flag: "*",
  payee,
  narration,
  meta: {},
  postings: [],
});
const row = (narration: string, accounts = [FOOD, FUN]) => ({
  transaction: transaction(narration),
  accounts,
});
const iga: Rule = { description: "iga", account: FOOD };
const rows = [row("iga"), row("gym"), row("iga"), row("iga")];

test("a rule matches exactly the same payee and description", () => {
  expect(ruleFor([iga], transaction("iga"))).toBe(iga);
  expect(ruleFor([iga], transaction("iga", ""))).toBe(iga);
  expect(ruleFor([{ ...iga, payee: "" }], transaction("iga"))).toBeDefined();
  expect(ruleFor([iga], transaction("iga 8093"))).toBeUndefined();
  expect(ruleFor([iga], transaction("IGA"))).toBeUndefined();
  expect(ruleFor([iga], transaction("iga", "shop"))).toBeUndefined();
});

test("the first of several rules wins", () => {
  const rules = [iga, { ...iga, account: FUN }];
  expect(ruleFor(rules, transaction("iga"))).toBe(iga);
  expect(filedByRules(rows, rules, {})[0]).toBe(FOOD);
});

test("an account that isn't offered files nothing", () => {
  expect(filedByRules([row("iga", [FUN]), row("iga")], [iga], {})).toEqual({
    1: FOOD,
  });
});

test("a hand pick and a skip win over a rule", () => {
  expect(filedByRules(rows, [iga], {})).toEqual({ 0: FOOD, 2: FOOD, 3: FOOD });
  expect(filedByRules(rows, [iga], { 0: FUN, 2: null })).toEqual({ 3: FOOD });
});

test("changing a rule replaces it, and removing it leaves the others", () => {
  const gym: Rule = { description: "gym", account: FUN };
  const changed = withRule([iga, gym], transaction("iga"), FUN);
  expect(changed).toEqual([gym, { ...iga, account: FUN }]);
  expect(filedByRules(rows, changed, { 0: FOOD })).toEqual({
    1: FUN,
    2: FUN,
    3: FUN,
  });
  const removed = withoutRule(changed, transaction("iga"));
  expect(removed).toEqual([gym]);
  expect(filedByRules(rows, removed, { 0: FOOD })).toEqual({ 1: FUN });
});

test("a new rule keeps the payee only when there is one", () => {
  expect(withRule([], transaction("iga", ""), FOOD)).toEqual([iga]);
  expect(withRule([], transaction("iga", "shop"), FOOD)).toEqual([
    { ...iga, payee: "shop" },
  ]);
});

test("rows filed by a rule are passed over", () => {
  const filed = filedByRules(rows, [iga], {});
  expect(rowToShow(filed, -1, 1)).toBe(1);
  // Past the last row: the recap.
  expect(rowToShow(filed, 1, 1)).toBe(4);
  expect(rowToShow(filed, 4, -1)).toBe(1);
  expect(rowToShow(filed, 1, -1)).toBe(-1);
});
