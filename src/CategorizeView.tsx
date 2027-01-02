import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Form from "react-bootstrap/Form";
import ProgressBar from "react-bootstrap/ProgressBar";
import Spinner from "react-bootstrap/Spinner";
import Stack from "react-bootstrap/Stack";
import ImportRecap from "./ImportRecap";
import { fileName, fmt } from "./ImportView";
import { type Pair, recap, ROOTS, rootOf } from "./recap";
import {
  filedByRules,
  rowToShow,
  ruleFor,
  withoutRule,
  withRule,
} from "./rules";
import SuggestedLine, { acceptedAccount, topAccounts } from "./SuggestedLine";
import type { Picks } from "./suggestionQueue";
import type {
  Balance,
  Committed,
  Open,
  Prepared,
  Suggestion,
  Txn,
} from "./types";
import { type Row, useSuggestions, withPick } from "./useSuggestions";

/** Where the import puts skipped rows: picking it is the same as skipping. */
const UNCATEGORIZED = "Expenses:Uncategorized";

/** Records what the model suggested, to measure its accuracy later. */
const withGuess = (transaction: Txn, guess: Suggestion | undefined): Txn =>
  guess
    ? {
        ...transaction,
        meta: {
          ...transaction.meta,
          "category-guess": guess.choice,
          "category-confidence": guess.confidence.toFixed(2),
        },
      }
    : transaction;

/** One unbalanced row at a time, then a recap that writes the whole import. */
export default function CategorizeView(props: {
  project: string;
  prepared: Prepared;
  month: string;
  /** Accounts ticked "No file this month". */
  noFile: string[];
  /** Chosen on the Import card. */
  openings: Balance[];
  opens: Open[];
  onDone: (c: Committed) => void;
  onCancel: () => void;
}) {
  const { prepared } = props;
  // Rows needing a counter-account, in file order then row order.
  const [rows] = useState<Row[]>(() =>
    prepared.files.flatMap((file) =>
      file.txns.flatMap((transaction, position) =>
        file.needs_account[position]
          ? [{ file, transaction, accounts: file.accounts[position] }]
          : [],
      ),
    ),
  );
  // By row: picked or skipped by the user, which wins over a rule.
  const [handPicks, setHandPicks] = useState<Picks>({});
  // Saved on import only.
  const [rules, setRules] = useState(prepared.rules);
  const filed = useMemo(
    () => filedByRules(rows, rules, handPicks),
    [rows, rules, handPicks],
  );
  const picks: Picks = { ...filed, ...handPicks };
  // Past the last row: the recap.
  const [index, setIndex] = useState(() => rowToShow(filed, -1, 1));
  // The row on screen was opened from the recap, and leads back to it.
  const [isFixing, setIsFixing] = useState(false);
  // The transfers picked by hand, each written as one transaction. Null until known.
  const [pairs, setPairs] = useState<Pair[] | null>(null);
  // Recap sections showing only their heading. Kept here: opening a row unmounts the recap.
  const [collapsed, setCollapsed] = useState<string[]>([]);
  // By row number: the suggestion that was ready when the row was picked or skipped.
  const [guesses, setGuesses] = useState<
    Record<number, Suggestion | undefined>
  >({});
  const [filter, setFilter] = useState("");
  const filterInput = useRef<HTMLInputElement>(null);
  // The next pick makes a rule.
  const [isAlways, setIsAlways] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const suggestions = useSuggestions({
    project: props.project,
    rows,
    picks,
    onScreen: index,
    isStopped: busy,
  });

  const row = index < rows.length ? rows[index] : null;
  const rule = row && ruleFor(rules, row.transaction);
  const previousRow = rowToShow(filed, index, -1);
  const categorized = Object.values(picks).filter(Boolean).length;
  const uncategorized = Object.keys(picks).length - categorized;
  const selected = picks[index] === null ? UNCATEGORIZED : picks[index];

  /** The files to write, with the picks. */
  function pickedFiles() {
    const changed = new Map(
      rows.map(({ transaction }, number) => [
        transaction,
        withGuess(withPick(transaction, picks[number]), guesses[number]),
      ]),
    );
    return prepared.files.map((file) => ({
      ...file,
      txns: file.txns.map(
        (transaction) => changed.get(transaction) ?? transaction,
      ),
    }));
  }

  const isRecap = !row;
  useEffect(() => {
    if (!isRecap) return;
    let isLatest = true;
    invoke<Pair[]>("picked_transfers", { files: pickedFiles() }).then(
      (found) => {
        if (isLatest) setPairs(found);
      },
      (err) => {
        if (isLatest) setError(String(err));
      },
    );
    return () => {
      isLatest = false;
      setPairs(null);
      setError("");
    };
  }, [isRecap]);

  useEffect(() => {
    if (isRecap) return;
    function toggleAlways(event: KeyboardEvent) {
      // By `code` too: Alt+A types another character on macOS. By `key` for AZERTY.
      const isA = event.code === "KeyA" || event.key.toLowerCase() === "a";
      // With Ctrl, it is AltGr on Windows.
      if (!isA || !event.altKey || event.ctrlKey) return;
      event.preventDefault();
      if (!event.repeat) setIsAlways((current) => !current);
    }
    window.addEventListener("keydown", toggleAlways);
    return () => window.removeEventListener("keydown", toggleAlways);
  }, [isRecap]);

  async function commit() {
    // Once clicked, never again: a second click (or a failed retry) must never append twice.
    setBusy(true);
    try {
      props.onDone(
        await invoke<Committed>("commit_import", {
          project: props.project,
          month: props.month,
          files: pickedFiles(),
          noFile: props.noFile,
          openings: props.openings,
          rules,
        }),
      );
    } catch (err) {
      setError(String(err));
    }
  }

  function show(number: number, isFromRecap = false) {
    setIndex(number);
    setIsFixing(isFromRecap);
    setFilter("");
    setIsAlways(false);
  }

  function toggleSection(key: string) {
    setCollapsed(
      collapsed.includes(key)
        ? collapsed.filter((other) => other !== key)
        : [...collapsed, key],
    );
  }

  function decide(choice: string | null) {
    const account = choice === UNCATEGORIZED ? null : choice;
    const newHandPicks = { ...handPicks, [index]: account };
    const newRules =
      isAlways && row && account
        ? withRule(rules, row.transaction, account)
        : rules;
    const newFiled = filedByRules(rows, newRules, newHandPicks);
    if (newRules !== rules || (index in picks && picks[index] !== account))
      suggestions.correct({ ...newFiled, ...newHandPicks }, newRules !== rules);
    setHandPicks(newHandPicks);
    setRules(newRules);
    setGuesses({ ...guesses, [index]: suggestions.answer ?? undefined });
    show(isFixing ? rows.length : rowToShow(newFiled, index, 1));
  }

  function removeRule(transaction: Txn) {
    const newRules = withoutRule(rules, transaction);
    suggestions.correct(
      { ...filedByRules(rows, newRules, handPicks), ...handPicks },
      true,
    );
    setRules(newRules);
    // The button clicked disappears.
    filterInput.current?.focus();
  }

  async function cancel() {
    const byHand = Object.values(handPicks).filter(Boolean).length;
    if (
      byHand &&
      !(await ask(`Discard ${byHand} categorization${byHand > 1 ? "s" : ""}?`))
    )
      return;
    props.onCancel();
  }

  const groups = ROOTS.map((root) => ({
    root,
    accounts: (row?.accounts ?? []).filter(
      (account) =>
        rootOf(account) === root &&
        account.toLowerCase().includes(filter.trim().toLowerCase()),
    ),
  })).filter((group) => group.accounts.length > 0);

  function pickedByKey(key: string) {
    if (filter.trim())
      return key === "Enter" ? groups[0]?.accounts[0] : undefined;
    if (key === "Enter") return acceptedAccount(suggestions.answer);
    // Only while the filter is empty, so "401k" can be typed.
    return !filter && ["1", "2", "3"].includes(key)
      ? topAccounts(suggestions.answer)[Number(key) - 1]?.[0]
      : undefined;
  }

  function pressKey(event: React.KeyboardEvent) {
    const account = pickedByKey(event.key);
    if (!account) return;
    event.preventDefault();
    // A key held down must not run through the rows.
    if (!event.repeat) decide(account);
  }

  const title =
    row &&
    [row.transaction.payee, row.transaction.narration]
      .filter(Boolean)
      .join(" / ");

  const describe = (account: string) =>
    [
      account,
      props.opens.find((open) => open.account === account)?.meta.description,
    ]
      .filter(Boolean)
      .join("\n");

  return (
    <>
      <h2 className="h4 mb-3">Categorize</h2>
      <ProgressBar className="mb-2">
        <ProgressBar
          aria-label="Categorized"
          now={categorized}
          max={rows.length}
        />
        <ProgressBar
          aria-label="Uncategorized"
          variant="warning"
          now={uncategorized}
          max={rows.length}
        />
      </ProgressBar>
      <p className="text-body-secondary">
        {categorized} of {rows.length} categorized
        {row && ` · Transaction ${index + 1} / ${rows.length}`}
      </p>
      {error && <Alert variant="danger">{error}</Alert>}
      {row && (
        <>
          <Card className="mb-3">
            <Card.Body>
              <Card.Title>{title}</Card.Title>
              <Card.Text className="fs-4 mb-1">
                {fmt(row.transaction.postings[0]?.amount ?? null)}
              </Card.Text>
              <Card.Text className="text-body-secondary">
                {row.transaction.date} · {row.file.account} ·{" "}
                {fileName(row.file.path)}
              </Card.Text>
            </Card.Body>
          </Card>
          <div className="mb-3">
            <Form.Check
              id="always"
              label={
                <>
                  Always use this account for "{title}" <kbd>Alt+A</kbd>
                </>
              }
              aria-keyshortcuts="Alt+A"
              checked={isAlways}
              onChange={(event) => {
                setIsAlways(event.target.checked);
                // Where the keys that pick an account work.
                filterInput.current?.focus();
              }}
            />
            {rule && (
              <div className="text-body-secondary">
                Rule: {rule.account} ·{" "}
                <Button
                  size="sm"
                  variant="link"
                  className="p-0 align-baseline"
                  onClick={() => removeRule(row.transaction)}
                >
                  Remove rule
                </Button>
              </div>
            )}
          </div>
          <SuggestedLine
            suggestions={suggestions}
            rowCount={rows.length}
            describe={describe}
            onPick={decide}
          />
          <Form.Control
            key={index} // remount on each row so autoFocus refocuses it
            ref={filterInput}
            autoFocus
            className="mb-3"
            placeholder="Type to filter"
            aria-label="Filter accounts"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            onKeyDown={pressKey}
          />
          {groups.map(({ root, accounts }) => (
            <section key={root} className="mb-3">
              <h3 className="h6">{root}</h3>
              <div className="d-flex flex-wrap gap-2">
                {accounts.map((account) => (
                  <Button
                    key={account}
                    size="sm"
                    variant={
                      selected === account ? "primary" : "outline-secondary"
                    }
                    aria-pressed={selected === account}
                    title={describe(account)}
                    onClick={() => decide(account)}
                  >
                    {account.slice(root.length + 1)}
                  </Button>
                ))}
              </div>
            </section>
          ))}
        </>
      )}
      {!row &&
        (pairs ? (
          <ImportRecap
            sections={recap(prepared.files, picks, pairs, props.opens, filed)}
            collapsed={collapsed}
            isDisabled={busy}
            onToggle={toggleSection}
            onOpen={(number) => show(number, true)}
          />
        ) : (
          !error && <Spinner className="mb-3" />
        ))}
      <Stack
        direction="horizontal"
        gap={2}
        className={row ? undefined : "sticky-bottom bg-body py-3"}
      >
        <Button
          variant="secondary"
          disabled={(previousRow < 0 && !isFixing) || busy}
          onClick={() => show(isFixing ? rows.length : previousRow)}
        >
          Back
        </Button>
        {row ? (
          <Button variant="outline-secondary" onClick={() => decide(null)}>
            Skip
          </Button>
        ) : (
          <Button onClick={commit} disabled={busy || !pairs}>
            Import{" "}
            {prepared.files.reduce(
              (total, file) => total + file.txns.length,
              0,
            ) - (pairs?.length ?? 0)}{" "}
            transactions
          </Button>
        )}
        <Button variant="outline-danger" className="ms-auto" onClick={cancel}>
          Cancel
        </Button>
      </Stack>
    </>
  );
}
