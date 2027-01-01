import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CATALOGUE, type Merchant } from "./categories";
import { useOllama } from "./modelDownload";
import type { SuggestError, Suggestion } from "./types";

const CHOICES = Object.fromEntries(
  CATALOGUE.map(({ id, description }) => [id, description]),
);

/** Asks the model for the category of one merchant at a time. */
export function useCategorySuggestions(
  merchants: Merchant[],
  isPaused: boolean,
) {
  // By merchant identity.
  const [answers, setAnswers] = useState<Record<string, Suggestion>>({});
  const [isRunning, setIsRunning] = useState(false);
  // Why the loop stopped.
  const [failure, setFailure] = useState("");
  const { status, setStatus, check, download } = useOllama();
  const isPausedNow = useRef(isPaused);
  isPausedNow.current = isPaused;

  const next = merchants.find(({ identity }) => !(identity in answers));

  useEffect(() => {
    if (status !== "ready" || failure || isPaused || isRunning || !next) return;
    setIsRunning(true);
    invoke<Suggestion>("suggest_category", {
      transaction: next.transaction,
      account: next.account,
      categories: CHOICES,
    })
      .then(
        (answer) => {
          // While paused, it would change the selection unseen: asked again later.
          if (!isPausedNow.current)
            setAnswers((old) => ({ ...old, [next.identity]: answer }));
        },
        (error: SuggestError) => {
          if (error === "model_missing") setStatus("model_missing");
          else setFailure(error.failed ?? String(error));
        },
      )
      .finally(() => setIsRunning(false));
  });

  return {
    answers,
    answeredCount: merchants.filter(({ identity }) => identity in answers)
      .length,
    status,
    check,
    download,
    failure,
    retry: () => setFailure(""),
  };
}
