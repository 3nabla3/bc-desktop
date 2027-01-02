// Which row to ask the model about next. Rows are numbers; `identities` has one entry per row,
// equal for rows with the same payee and description.

import type { Suggestion, Txn } from "./types";

/** By row: the account, or null when skipped. Absent until decided. */
export type Picks = Record<number, string | null>;

export type Queue = {
  /** By row. Null when the row has no account to suggest. */
  answers: Record<number, Suggestion | null>;
  /** One request at a time. The answer of a stale one is dropped. */
  running: { row: number; isStale: boolean } | null;
};

export const EMPTY_QUEUE: Queue = { answers: {}, running: null };

/** A missing payee and an empty one are the same. */
export const identity = (transaction: Pick<Txn, "payee" | "narration">) =>
  JSON.stringify([transaction.payee ?? "", transaction.narration]);

/** On the answer's confidence, not on the top probability. */
export const isConfident = (answer: Suggestion) => answer.confidence >= 0.85;

/** The identical row before `row`, -1 if none. */
const previous = (identities: string[], row: number) =>
  row === 0 ? -1 : identities.lastIndexOf(identities[row], row - 1);

/** Whether `row` repeats an earlier row that is decided: that pick is a past choice for it. */
export const isReleased = (identities: string[], picks: Picks, row: number) =>
  previous(identities, row) in picks;

/** The row to ask about now, null if none. `onScreen` is past the last row on the end page. */
export function nextRow(
  identities: string[],
  picks: Picks,
  queue: Queue,
  onScreen: number,
): number | null {
  if (queue.running) return null;
  if (onScreen < identities.length && !(onScreen in queue.answers))
    return onScreen;
  const askable = identities
    .map((_, row) => row)
    .filter(
      (row) =>
        !(row in picks) &&
        !(row in queue.answers) &&
        (previous(identities, row) === -1 ||
          isReleased(identities, picks, row)),
    );
  return (
    askable.find((row) => isReleased(identities, picks, row)) ??
    askable[0] ??
    null
  );
}

/**
 * Forgets the answers that the old pick of `row` led to: later identical rows without a pick.
 * With a rule changed or removed too, all of them: it also picked for the earlier ones.
 */
export function corrected(
  identities: string[],
  picks: Picks,
  queue: Queue,
  row: number,
  isRuleChanged = false,
): Queue {
  const isAskedAgain = (other: number) =>
    (isRuleChanged || other > row) &&
    identities[other] === identities[row] &&
    !picks[other];
  return {
    answers: Object.fromEntries(
      Object.entries(queue.answers).filter(
        ([other]) => !isAskedAgain(Number(other)),
      ),
    ),
    running: queue.running && {
      ...queue.running,
      isStale: queue.running.isStale || isAskedAgain(queue.running.row),
    },
  };
}

/** The running request got its answer. */
export function answered(queue: Queue, answer: Suggestion | null): Queue {
  const { answers, running } = queue;
  return {
    answers:
      running && !running.isStale
        ? { ...answers, [running.row]: answer }
        : answers,
    running: null,
  };
}
