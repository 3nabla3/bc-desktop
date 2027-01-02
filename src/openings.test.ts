import { expect, test } from "bun:test";
import { chosenOpening, openingDate, shownAmount } from "./openings";
import type { Balance, ChecklistItem, Ledger, OpeningCheck } from "./types";

const CHEQUING = "Assets:Chequing";
const VISA = "Liabilities:Visa";
const balance = (account: string, number: string): Balance => ({
  date: "2026-12-01",
  account,
  amount: { number, currency: "CAD" },
});
const item = (
  account: string,
  opening: OpeningCheck | null,
): ChecklistItem => ({
  account,
  importer: "",
  files: 1,
  problems: [],
  opening,
});

test("a confirmed opening balance counts until it changes", () => {
  const opening = balance(CHEQUING, "1850");
  const move = item(CHEQUING, { kind: "move", opening });
  const choose = (confirmed: Record<string, Balance>) =>
    chosenOpening(move, { confirmed, typed: {} });
  expect(choose({})).toBeUndefined();
  expect(choose({ [CHEQUING]: { ...opening } })).toEqual(opening);
  expect(choose({ [CHEQUING]: balance(CHEQUING, "1800") })).toBeUndefined();
});

test("the amount owed is required, and zero is an amount", () => {
  const ask = item(VISA, { kind: "ask", date: "2026-12-01", currency: "CAD" });
  const type = (text: string) =>
    chosenOpening(ask, { confirmed: {}, typed: { [VISA]: text } });
  for (const text of ["", " ", "abc"]) expect(type(text)).toBeUndefined();
  expect(type("1,234.50")).toEqual(balance(VISA, "-1234.50"));
  expect(Number(type("0")?.amount.number)).toBe(-0);
});

test("a difference, or nothing to check, doesn't block", () => {
  const differs = {
    kind: "differs",
    difference: { number: "5", currency: "CAD" },
    last: null,
  } as const;
  for (const opening of [differs, null])
    expect(
      chosenOpening(item(CHEQUING, opening), { confirmed: {}, typed: {} }),
    ).toBeNull();
});

test("amounts are shown from the user's side", () => {
  const shown = (account: string, number: string) =>
    shownAmount(account, { number, currency: "CAD" });
  expect(shown(CHEQUING, "1850.50")).toBe("1,850.50 CAD");
  expect(shown(VISA, "-94")).toBe("94 CAD");
  expect(shown(VISA, "0")).toBe("0 CAD");
});

test("the date of an opening balance", () => {
  const transaction = (date: string) => ({
    date,
    flag: "*",
    payee: null,
    narration: "",
    meta: {},
    postings: [
      {
        account: CHEQUING,
        amount: null,
        cost: null,
        price: null,
        price_total: false,
      },
    ],
  });
  const ledger: Ledger = {
    title: null,
    operating_currencies: [],
    documents: null,
    opens: [],
    txns: [transaction("2026-12-20"), transaction("2026-11-14")],
    balances: [],
    prices: [],
    errors: [],
    openings: [],
  };
  expect(openingDate(ledger, CHEQUING, "2026-01-01")).toBe("2026-11-01");
  expect(openingDate(ledger, CHEQUING, "2026-11-10")).toBe("2026-11-10");
  expect(openingDate(ledger, VISA, "2026-01-01")).toBe("2026-01-01");
  const opening = { ...balance(CHEQUING, "5"), problem: null };
  expect(
    openingDate({ ...ledger, openings: [opening] }, CHEQUING, "2026-01-01"),
  ).toBe("2026-12-01");
});
