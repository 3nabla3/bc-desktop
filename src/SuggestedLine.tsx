import Badge from "react-bootstrap/Badge";
import Button from "react-bootstrap/Button";
import Spinner from "react-bootstrap/Spinner";
import OllamaSetup from "./OllamaSetup";
import { isConfident } from "./suggestionQueue";
import type { Suggestion } from "./types";
import type { useSuggestions } from "./useSuggestions";

/** The 3 most likely accounts with their probabilities, best first. */
export const topAccounts = (answer: Suggestion | null | undefined) =>
  Object.entries(answer?.probabilities ?? {})
    .sort(([, first], [, second]) => second - first)
    .slice(0, 3);

/** What Enter accepts, if anything. */
export const acceptedAccount = (answer: Suggestion | null | undefined) =>
  answer && isConfident(answer) ? topAccounts(answer)[0]?.[0] : undefined;

/** The suggestions for the row on screen, or what they are waiting for. */
export default function SuggestedLine(props: {
  suggestions: ReturnType<typeof useSuggestions>;
  rowCount: number;
  describe: (account: string) => string;
  onPick: (account: string) => void;
}) {
  const { answer, ...suggestions } = props.suggestions;
  return (
    <section
      className="mb-3"
      // The buttons here disappear once clicked: keep the focus in the filter.
      onMouseDown={(event) => event.preventDefault()}
    >
      <h3 className="h6">Suggested</h3>
      {answer && (
        <div className="d-flex flex-wrap gap-2 mb-2">
          {topAccounts(answer).map(([account, probability], position) => {
            const isMarked = position === 0 && isConfident(answer);
            return (
              <Button
                key={account}
                size="sm"
                variant={isMarked ? "outline-primary" : "outline-secondary"}
                title={props.describe(account)}
                onClick={() => props.onPick(account)}
              >
                <kbd>{position + 1}</kbd> {account}{" "}
                {Math.round(probability * 100)}%
                {isMarked && <Badge className="ms-2">Suggested</Badge>}
              </Button>
            );
          })}
        </div>
      )}
      {answer === null && (
        <p className="text-body-secondary">No account to suggest.</p>
      )}
      <Progress
        {...suggestions}
        isAnswered={answer !== undefined}
        rowCount={props.rowCount}
      />
    </section>
  );
}

/** What the queue is waiting for: the setup, the user after a failure, or the model. */
function Progress(
  props: Omit<ReturnType<typeof useSuggestions>, "answer"> & {
    isAnswered: boolean;
    rowCount: number;
  },
) {
  const { status, failure, download } = props;
  if (download.isRunning || (status && status !== "ready"))
    return (
      <OllamaSetup status={status} download={download} check={props.check} />
    );
  if (failure)
    return (
      <div className="text-danger">
        {failure}{" "}
        <Button size="sm" variant="outline-primary" onClick={props.retry}>
          Retry
        </Button>
      </div>
    );
  if (props.isAnswered) return null;
  const isAhead = status && !props.isFirst && !props.isReleased;
  return (
    <div className={isAhead ? "text-warning-emphasis" : "text-body-secondary"}>
      <Spinner size="sm" />{" "}
      {!status
        ? "Looking for Ollama…"
        : props.isFirst
          ? "Starting the model…"
          : props.isReleased
            ? "Using your last pick…"
            : `You're ahead of the model: ${props.readyCount} of ${props.rowCount} rows ready. Wait for a suggestion or pick one yourself.`}
    </div>
  );
}
