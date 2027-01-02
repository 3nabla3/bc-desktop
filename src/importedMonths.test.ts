import { expect, test } from "bun:test";
import { isDone, monthAccounts, monthState } from "./importedMonths";
import type { Imports, Open } from "./types";

const open = (account: string, date: string, importer = "wise"): Open => ({
  account,
  date,
  currencies: ["CAD"],
  meta: importer ? { importer } : {},
});
const BANK = "Assets:Bank";
const CARD = "Liabilities:Card";
const bank = open(BANK, "2025-01-01");
const imported = (day: string, files = ["a.csv"]) => ({ day, files });
const stateOf = (month: string, imports: Imports, opens = [bank]) =>
  monthState(month, imports, opens, "2026-12");

test("a skipped month is missed", () => {
  const imports = {
    "2026-09": { [BANK]: imported("2026-10-02") },
    "2026-11": { [BANK]: imported("2026-12-01") },
  };
  const states = ["08", "09", "10", "11", "12"].map((month) =>
    stateOf(`2026-${month}`, imports),
  );
  expect(states).toEqual([
    "neutral",
    "imported",
    "missed",
    "imported",
    "neutral",
  ]);
  expect(stateOf("2027-01", imports)).toBe("neutral");
  // Importing an older month moves the start back.
  const older = { ...imports, "2026-07": { [BANK]: imported("2026-12-02") } };
  expect(stateOf("2026-08", older)).toBe("missed");
  expect(stateOf("2026-06", older)).toBe("neutral");
});

test("nothing is missed before any import", () => {
  expect(stateOf("2026-10", {})).toBe("neutral");
});

test("every account opened by the month's end must be done", () => {
  const imports = { "2026-10": { [BANK]: imported("2026-11-02") } };
  const withCard = (date: string, importer?: string) =>
    stateOf("2026-10", imports, [bank, open(CARD, date, importer)]);
  expect(withCard("2026-10-31")).toBe("partial");
  expect(withCard("2026-11-01")).toBe("imported");
  expect(withCard("2026-01-01", "")).toBe("imported");
});

test("an import before the month ended is partial", () => {
  const on = (month: string, day: string) =>
    stateOf(month, { [month]: { [BANK]: imported(day) } });
  expect(on("2026-10", "2026-10-31")).toBe("partial");
  expect(on("2026-10", "2026-11-01")).toBe("imported");
  expect(on("2025-12", "2025-12-31")).toBe("partial");
  expect(on("2025-12", "2026-01-01")).toBe("imported");
  // The current month.
  expect(on("2026-12", "2026-12-15")).toBe("partial");
  expect(isDone(undefined, "2026-10")).toBe(false);
});

test("in January, December of the year before is missed", () => {
  const imports = { "2026-11": { [BANK]: imported("2026-12-01") } };
  const inJanuary = (month: string) =>
    monthState(month, imports, [bank], "2027-01");
  expect(inJanuary("2026-12")).toBe("missed");
  expect(inJanuary("2027-01")).toBe("neutral");
});

test("lists the accounts recorded or expected", () => {
  const record = imported("2026-11-02", []);
  const opens = [
    bank,
    open(CARD, "2026-11-01"),
    open("Assets:Late", "2026-11-01"),
    open("Expenses:Food", "2026-01-01", ""),
  ];
  const imports = { "2026-10": { "Assets:Gone": record, [CARD]: record } };
  expect(monthAccounts("2026-10", imports, opens)).toEqual([
    { account: BANK, importer: "wise", record: undefined },
    { account: CARD, importer: "wise", record },
    { account: "Assets:Gone", record },
  ]);
});
