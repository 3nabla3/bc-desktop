import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Form from "react-bootstrap/Form";
import ProgressBar from "react-bootstrap/ProgressBar";
import Stack from "react-bootstrap/Stack";
import { fileName, fmt } from "./ImportView";
import type { Committed, Open, Prepared } from "./types";

const ROOTS = ["Expenses", "Income", "Assets", "Liabilities"];

const rootOf = (account: string) => account.split(":")[0];

/** One unbalanced row at a time, then an end page that writes the whole import. */
export default function CategorizeView(props: {
  project: string;
  prepared: Prepared;
  opens: Open[];
  onDone: (c: Committed) => void;
  onCancel: () => void;
}) {
  const { prepared } = props;
  // Rows needing a counter-account, in file order then row order.
  const [rows] = useState(() =>
    prepared.files.flatMap((file) =>
      file.txns.flatMap((transaction, position) =>
        file.needs_account[position]
          ? [{ file, transaction, accounts: file.accounts[position] }]
          : [],
      ),
    ),
  );
  // Past the last row: the end page.
  const [index, setIndex] = useState(0);
  // By row number: the account, or null when skipped. Absent until decided.
  const [picks, setPicks] = useState<Record<number, string | null>>({});
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const row = index < rows.length ? rows[index] : null;
  const categorized = Object.values(picks).filter(Boolean).length;

  async function commit() {
    // Once clicked, never again: a second click (or a failed retry) must never append twice.
    setBusy(true);
    const changed = new Map(
      rows.map(({ transaction }, number) => {
        const account = picks[number];
        return [
          transaction,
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
            : transaction,
        ];
      }),
    );
    const files = prepared.files.map((file) => ({
      ...file,
      txns: file.txns.map(
        (transaction) => changed.get(transaction) ?? transaction,
      ),
    }));
    try {
      props.onDone(
        await invoke<Committed>("commit_import", {
          project: props.project,
          files,
        }),
      );
    } catch (err) {
      setError(String(err));
    }
  }

  function show(number: number) {
    setIndex(number);
    setFilter("");
  }

  function decide(account: string | null) {
    setPicks({ ...picks, [index]: account });
    show(index + 1);
  }

  async function cancel() {
    if (
      categorized &&
      !(await ask(
        `Discard ${categorized} categorization${categorized > 1 ? "s" : ""}?`,
      ))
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

  function pressKey(event: React.KeyboardEvent) {
    if (event.key !== "Enter") return;
    event.preventDefault();
    // A key held down must not run through the rows.
    if (event.repeat || !filter.trim()) return;
    const firstMatch = groups[0]?.accounts[0];
    if (firstMatch) decide(firstMatch);
  }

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
      <ProgressBar now={(index / rows.length) * 100} className="mb-2" />
      <p className="text-body-secondary">
        {categorized} of {rows.length} categorized
        {row && ` · Transaction ${index + 1} / ${rows.length}`}
      </p>
      {error && <Alert variant="danger">{error}</Alert>}
      {row && (
        <>
          <Card className="mb-3">
            <Card.Body>
              <Card.Title>
                {[row.transaction.payee, row.transaction.narration]
                  .filter(Boolean)
                  .join(" / ")}
              </Card.Title>
              <Card.Text className="fs-4 mb-1">
                {fmt(row.transaction.postings[0]?.amount ?? null)}
              </Card.Text>
              <Card.Text className="text-body-secondary">
                {row.transaction.date} · {row.file.account} ·{" "}
                {fileName(row.file.path)}
              </Card.Text>
            </Card.Body>
          </Card>
          <Form.Control
            key={index} // remount on each row so autoFocus refocuses it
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
                      picks[index] === account ? "primary" : "outline-secondary"
                    }
                    aria-pressed={picks[index] === account}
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
      <Stack direction="horizontal" gap={2}>
        <Button
          variant="secondary"
          disabled={index === 0 || busy}
          onClick={() => show(index - 1)}
        >
          Back
        </Button>
        {row ? (
          <Button variant="outline-secondary" onClick={() => decide(null)}>
            Skip
          </Button>
        ) : (
          <Button onClick={commit} disabled={busy}>
            Import{" "}
            {prepared.files.reduce(
              (total, file) => total + file.txns.length,
              0,
            )}{" "}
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
