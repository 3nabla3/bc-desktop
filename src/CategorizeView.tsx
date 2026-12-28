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
import type { Committed, Prepared } from "./types";

const ROOTS = ["Expenses", "Income", "Assets", "Liabilities", "Equity"];

/** One unbalanced row at a time; the last Next writes the whole import. */
export default function CategorizeView(props: {
  project: string;
  prepared: Prepared;
  onDone: (c: Committed) => void;
  onCancel: () => void;
}) {
  const { prepared } = props;
  // Rows needing a counter-account, in file order then row order.
  const [queue] = useState(() =>
    prepared.files.flatMap((f) =>
      f.txns.flatMap((t, ti) => (f.needs_account[ti] ? [{ f, t, ti }] : [])),
    ),
  );
  const [index, setIndex] = useState(0);
  // Chosen counter-account per row, keyed "path:row".
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const { f, t, ti } = queue[index];
  const key = `${f.path}:${ti}`;
  const last = index === queue.length - 1;
  const categorized = Object.values(choices).filter(Boolean).length;

  async function commit() {
    // Once clicked, never again: a second click (or a failed retry) must never append twice.
    setBusy(true);
    const files = prepared.files.map((f) => ({
      ...f,
      txns: f.txns.map((t, ti) => {
        const acc = choices[`${f.path}:${ti}`];
        return f.needs_account[ti] && acc
          ? {
              ...t,
              postings: [
                ...t.postings,
                {
                  account: acc,
                  amount: null,
                  cost: null,
                  price: null,
                  price_total: false,
                },
              ],
            }
          : t;
      }),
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

  function next(e: React.FormEvent) {
    e.preventDefault();
    if (last) commit();
    else setIndex(index + 1);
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

  const accounts = prepared.accounts.filter((a) => a !== f.account);

  return (
    <Form onSubmit={next}>
      <h2 className="h4 mb-3">Categorize</h2>
      <ProgressBar now={((index + 1) / queue.length) * 100} className="mb-2" />
      <p className="text-body-secondary">
        {categorized} of {queue.length} categorized · Transaction {index + 1} /{" "}
        {queue.length}
      </p>
      {error && <Alert variant="danger">{error}</Alert>}
      <Card className="mb-3">
        <Card.Body>
          <Card.Title>
            {[t.payee, t.narration].filter(Boolean).join(" / ")}
          </Card.Title>
          <Card.Text className="fs-4 mb-1">
            {fmt(t.postings[0]?.amount ?? null)}
          </Card.Text>
          <Card.Text className="text-body-secondary">
            {t.date} · {f.account} · {fileName(f.path)}
          </Card.Text>
        </Card.Body>
      </Card>
      <Form.Group className="mb-3" controlId="category">
        <Form.Label>Category</Form.Label>
        <Form.Select
          key={index} // remount on each row so autoFocus refocuses it
          autoFocus
          value={choices[key] ?? ""}
          onChange={(e) => setChoices({ ...choices, [key]: e.target.value })}
          // A focused <select> doesn't submit its form on Enter by itself.
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              e.currentTarget.form?.requestSubmit();
            }
          }}
        >
          <option value="">(uncategorized)</option>
          {ROOTS.map((r) => {
            const group = accounts.filter((a) => a.split(":")[0] === r);
            return (
              group.length > 0 && (
                <optgroup key={r} label={r}>
                  {group.map((a) => (
                    <option key={a}>{a}</option>
                  ))}
                </optgroup>
              )
            );
          })}
        </Form.Select>
      </Form.Group>
      <Stack direction="horizontal" gap={2}>
        <Button
          variant="secondary"
          disabled={index === 0 || busy}
          onClick={() => setIndex(index - 1)}
        >
          Back
        </Button>
        <Button type="submit" disabled={busy}>
          {last
            ? `Import ${prepared.files.reduce((n, f) => n + f.txns.length, 0)} transactions`
            : "Next"}
        </Button>
        <Button variant="outline-danger" className="ms-auto" onClick={cancel}>
          Cancel
        </Button>
      </Stack>
    </Form>
  );
}
