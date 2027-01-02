import { expect, test } from "bun:test";
import {
  answered,
  corrected,
  EMPTY_QUEUE,
  identity,
  isReleased,
  nextRow,
  type Queue,
} from "./suggestionQueue";
import type { Suggestion, Txn } from "./types";

const suggestion: Suggestion = {
  choice: "Expenses:Food",
  confidence: 0.9,
  probabilities: { "Expenses:Food": 0.95 },
};
const withAnswers = (...rows: number[]): Queue => ({
  answers: Object.fromEntries(rows.map((row) => [row, suggestion])),
  running: null,
});
const transaction = (payee: string | null, narration: string): Txn => ({
  date: "2026-01-01",
  flag: "*",
  payee,
  narration,
  meta: {},
  postings: [],
});

// Rows 0, 2 and 3 are identical.
const identities = ["shop", "rent", "shop", "shop"];

test("a missing payee and an empty one are identical", () => {
  expect(identity(transaction(null, "shop"))).toBe(
    identity(transaction("", "shop")),
  );
  expect(identity(transaction("shop", ""))).not.toBe(
    identity(transaction("", "shop")),
  );
});

test("the row on screen goes first, even when it is already decided", () => {
  expect(nextRow(identities, { 0: "Expenses:Food" }, withAnswers(1), 0)).toBe(
    0,
  );
});

test("one request at a time", () => {
  const running = { row: 0, isStale: false };
  expect(nextRow(identities, {}, { ...EMPTY_QUEUE, running }, 0)).toBeNull();
});

test("identical rows wait for the one before", () => {
  expect(nextRow(identities, {}, withAnswers(0), 0)).toBe(1);
  expect(nextRow(identities, {}, withAnswers(0, 1), 0)).toBeNull();
  // Row 0 decided: row 2 is released, row 3 still waits for it.
  expect(nextRow(identities, { 0: null }, withAnswers(0, 1), 1)).toBe(2);
  expect(nextRow(identities, { 0: null }, withAnswers(0, 1, 2), 1)).toBeNull();
});

test("released rows go before the rest", () => {
  const rows = ["shop", "rent", "gym", "shop"];
  expect(nextRow(rows, { 0: "Expenses:Food" }, withAnswers(0, 1), 1)).toBe(3);
  expect(isReleased(rows, { 0: "Expenses:Food" }, 3)).toBe(true);
  expect(isReleased(rows, { 0: "Expenses:Food" }, 2)).toBe(false);
});

test("nothing is asked once every row is decided", () => {
  const picks = { 0: null, 1: null, 2: null, 3: null };
  expect(nextRow(identities, picks, EMPTY_QUEUE, 4)).toBeNull();
});

test("a correction asks later identical rows without a pick again", () => {
  const picks = { 0: "Expenses:Food", 1: null, 2: "Expenses:Food" };
  const queue = corrected(identities, picks, withAnswers(0, 1, 2, 3), 0);
  expect(Object.keys(queue.answers)).toEqual(["0", "1", "2"]);
  expect(nextRow(identities, picks, queue, 1)).toBe(3);
});

test("a changed rule asks every identical row without a pick again", () => {
  const picks = { 1: null, 2: "Expenses:Food" };
  const answers = withAnswers(0, 1, 2, 3);
  const queue = corrected(identities, picks, answers, 3, true);
  expect(Object.keys(queue.answers)).toEqual(["1", "2"]);
});

test("a correction drops the answer still on its way", () => {
  const picks = { 0: "Expenses:Food", 1: null, 2: "Expenses:Food" };
  const running = { row: 3, isStale: false };
  const queue = corrected(identities, picks, { answers: {}, running }, 0);
  expect(answered(queue, suggestion)).toEqual(EMPTY_QUEUE);
  expect(answered({ answers: {}, running }, suggestion)).toEqual(
    withAnswers(3),
  );
});
