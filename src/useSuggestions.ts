import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useModelDownload } from "./modelDownload";
import {
  answered,
  corrected,
  EMPTY_QUEUE,
  identity,
  isReleased,
  nextRow,
  type Picks,
} from "./suggestionQueue";
import type {
  ImportFile,
  SuggestError,
  Suggestion,
  SuggestionStatus,
  Txn,
} from "./types";

export type Row = { file: ImportFile; transaction: Txn; accounts: string[] };

/** `transaction` with `account` as its counter-account, if one was picked. */
export const withPick = (
  transaction: Txn,
  account: string | null | undefined,
): Txn =>
  account
    ? {
        ...transaction,
        postings: [
          ...transaction.postings,
          {
            account,
            amount: null,
            cost: null,
            price: null,
            price_total: false,
          },
        ],
      }
    : transaction;

/** Asks the model about one row at a time, ahead of the user, until `isStopped`. */
export function useSuggestions(props: {
  project: string;
  rows: Row[];
  picks: Picks;
  onScreen: number;
  isStopped: boolean;
}) {
  const { project, rows, picks, onScreen, isStopped } = props;
  const identities = useMemo(
    () => rows.map((row) => identity(row.transaction)),
    [rows],
  );
  const [queue, setQueue] = useState(EMPTY_QUEUE);
  // Null while checking.
  const [status, setStatus] = useState<SuggestionStatus | null>(null);
  // Why the queue is paused.
  const [failure, setFailure] = useState("");
  // Until an answer comes, Ollama may still be loading the model.
  const [isFirst, setIsFirst] = useState(true);
  const download = useModelDownload();

  function check() {
    setStatus(null);
    invoke<SuggestionStatus>("suggestion_status").then(setStatus, () =>
      setStatus("ollama_missing"),
    );
  }

  // When the screen opens, and when the download ends.
  useEffect(() => {
    if (!download.isRunning) check();
  }, [download.isRunning]);

  useEffect(() => {
    if (status !== "ready" || failure || isStopped) return;
    const next = nextRow(identities, picks, queue, onScreen);
    if (next === null) return;
    const { file, transaction, accounts } = rows[next];
    setQueue((current) => ({
      ...current,
      running: { row: next, isStale: false },
    }));
    invoke<Suggestion | null>("suggest", {
      project,
      transaction,
      account: file.account,
      accounts,
      // Without the row's own pick, after Back: the model would only repeat it.
      picks: rows.flatMap((row, number) =>
        number !== next && picks[number]
          ? [withPick(row.transaction, picks[number])]
          : [],
      ),
    }).then(
      (answer) => {
        setQueue((current) => answered(current, answer));
        if (answer) setIsFirst(false);
      },
      (error: SuggestError) => {
        setQueue((current) => ({ ...current, running: null }));
        setIsFirst(true);
        if (error === "model_missing") setStatus("model_missing");
        else setFailure(error.failed ?? String(error));
      },
    );
  });

  return {
    status,
    failure,
    download,
    isFirst,
    isReleased: isReleased(identities, picks, onScreen),
    /** Undefined until the row on screen has its answer. */
    answer: queue.answers[onScreen],
    readyCount: Object.keys(queue.answers).length,
    check,
    retry: () => setFailure(""),
    /** Call when the pick of the row on screen changes, with the new picks. */
    correct: (newPicks: Picks) =>
      setQueue((current) => corrected(identities, newPicks, current, onScreen)),
  };
}
