import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Form from "react-bootstrap/Form";
import Stack from "react-bootstrap/Stack";
import Table from "react-bootstrap/Table";
import type { Amount, Committed, ImportFile, Ledger, Prepared } from "./types";

export const fmt = (a: Amount | null) => (a ? `${a.number} ${a.currency}` : "");
export const fileName = (p: string) => p.split(/[\\/]/).pop();

const hasNew = (f: ImportFile) =>
  f.txns.length + f.balances.length + f.prices.length > 0;

/** The current month and the 23 before it, newest first. */
function lastMonths() {
  const today = new Date();
  return Array.from({ length: 24 }, (_, i) => {
    const first = new Date(today.getFullYear(), today.getMonth() - i, 1);
    return {
      value: `${first.getFullYear()}-${String(first.getMonth() + 1).padStart(2, "0")}`,
      label: first.toLocaleDateString("en", { month: "long", year: "numeric" }),
    };
  });
}

/** The monthly checklist and drop card. Opens the categorize page, or writes right away if no row needs a category. */
export default function ImportView(props: {
  project: string;
  /** Null until loaded. Each new one prepares again. */
  ledger: Ledger | null;
  onImport: (prepared: Prepared) => void;
  onCommitted: (c: Committed) => void;
}) {
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  const [error, setError] = useState("");
  // Separate, so preparing again never hides why a write failed.
  const [prepareError, setPrepareError] = useState("");
  const [months] = useState(lastMonths);
  const [month, setMonth] = useState(months[1].value);
  // Files and folders given so far.
  const [given, setGiven] = useState<string[]>([]);
  // Accounts ticked "No file this month".
  const [noFile, setNoFile] = useState<string[]>([]);

  useEffect(() => {
    if (!props.ledger) return;
    let isLatest = true;
    invoke<Prepared>("prepare_import", {
      project: props.project,
      month,
      paths: given,
    }).then(
      (p) => {
        if (!isLatest) return;
        setPrepared(p);
        setPrepareError("");
      },
      (err) => {
        if (isLatest) setPrepareError(String(err));
      },
    );
    return () => {
      isLatest = false;
    };
  }, [props.project, props.ledger, month, given]);

  // Old paths stay first, so dedup leaves the rows already shown unchanged.
  // Always a new array: dropping a file again reads it again.
  function add(paths: string[]) {
    setError("");
    setGiven((old) => [...new Set([...old, ...paths])]);
  }

  function clear() {
    setGiven([]);
    setNoFile([]);
    setPrepared(null);
  }

  function changeMonth(value: string) {
    setMonth(value);
    setNoFile([]);
    // The old month's files must not be importable while the new one is prepared.
    setPrepared(null);
  }

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop") add(e.payload.paths);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  async function pick() {
    const files = await open({ directory: false, multiple: true });
    if (files) add(files);
  }

  async function start() {
    if (!prepared) return;
    if (prepared.files.some((f) => f.needs_account.some(Boolean)))
      return props.onImport(prepared);
    setError("");
    // Clear first: a second click (or a failed retry) must never append twice.
    clear();
    try {
      props.onCommitted(
        await invoke<Committed>("commit_import", {
          project: props.project,
          files: prepared.files,
        }),
      );
    } catch (err) {
      setError(String(err));
    }
  }

  // Accounts neither ready nor ticked.
  const left = (prepared?.checklist ?? []).filter(
    (c) => c.problems.length || !(c.files || noFile.includes(c.account)),
  ).length;
  const anyNew = prepared?.files.some(hasNew);

  return (
    <Card>
      <Card.Header>Import</Card.Header>
      <Card.Body>
        <Form.Group className="mb-3" controlId="import-month">
          <Form.Label>Month</Form.Label>
          <Form.Select
            value={month}
            onChange={(e) => changeMonth(e.target.value)}
          >
            {months.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </Form.Select>
        </Form.Group>
        <Card.Text>
          Drop CSV or PDF files, or folders onto the window, or{" "}
          <Button size="sm" variant="outline-primary" onClick={pick}>
            Select files
          </Button>
        </Card.Text>
        {error && <Alert variant="danger">{error}</Alert>}
        {prepareError && <Alert variant="danger">{prepareError}</Alert>}
        {prepared && (
          <>
            {prepared.checklist.length > 0 && (
              <Table size="sm" responsive>
                <thead>
                  <tr>
                    <th>Account</th>
                    <th>Importer</th>
                    <th>Status</th>
                  </tr>
                </thead>
                <tbody>
                  {prepared.checklist.map((c) => (
                    <tr key={c.account}>
                      <td>{c.account}</td>
                      <td className="text-body-secondary">{c.importer}</td>
                      <td>
                        {c.problems.length ? (
                          <div className="text-danger">
                            Problem
                            <ul className="mb-0">
                              {c.problems.map((p, i) => (
                                <li key={i}>{p}</li>
                              ))}
                            </ul>
                          </div>
                        ) : c.files ? (
                          <span className="text-success">Ready</span>
                        ) : (
                          <Stack direction="horizontal" gap={3}>
                            Missing
                            <Form.Check
                              id={`no-file-${c.account}`}
                              label="No file this month"
                              checked={noFile.includes(c.account)}
                              onChange={(e) =>
                                setNoFile(
                                  e.target.checked
                                    ? [...noFile, c.account]
                                    : noFile.filter((a) => a !== c.account),
                                )
                              }
                            />
                          </Stack>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            )}
            {given.length > 0 && (
              <Table size="sm" responsive>
                <thead>
                  <tr>
                    <th>File</th>
                    <th>Account</th>
                    <th>Importer</th>
                    <th className="text-end">New</th>
                    <th className="text-end">Duplicates</th>
                    <th>Balance</th>
                  </tr>
                </thead>
                <tbody>
                  {prepared.files.map((f) => (
                    // Grey out files that import nothing, so the rest stand out.
                    <tr
                      key={f.path}
                      className={hasNew(f) ? undefined : "opacity-50"}
                    >
                      <td title={f.path}>{fileName(f.path)}</td>
                      <td>{f.account}</td>
                      <td className="text-body-secondary">{f.importer}</td>
                      <td className="text-end">{f.txns.length}</td>
                      <td className="text-end">{f.duplicates}</td>
                      <td>
                        {f.balances.map((b, i) => (
                          <div key={i}>
                            {b.date} {fmt(b.amount)}
                          </div>
                        ))}
                      </td>
                    </tr>
                  ))}
                  {prepared.unrecognized.map((p) => (
                    <tr key={p} className="table-warning">
                      <td colSpan={6} title={p}>
                        {fileName(p)}: unrecognized, skipped
                      </td>
                    </tr>
                  ))}
                  {prepared.errors.map((e) => (
                    <tr key={e} className="table-danger">
                      <td colSpan={6}>{e}</td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            )}
            {prepared.transfers.length > 0 && (
              <Table size="sm" responsive>
                <caption className="caption-top">Matched transfers</caption>
                <thead>
                  <tr>
                    <th>Date</th>
                    <th>From</th>
                    <th>To</th>
                    <th className="text-end">Amount</th>
                  </tr>
                </thead>
                <tbody>
                  {prepared.transfers.map((transfer, index) => (
                    <tr key={index}>
                      <td>
                        {transfer.date}
                        {transfer.later_date !== transfer.date &&
                          ` → ${transfer.later_date}`}
                      </td>
                      <td>{transfer.from}</td>
                      <td>{transfer.to}</td>
                      <td className="text-end">{fmt(transfer.amount)}</td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            )}
            <Stack direction="horizontal" gap={2}>
              <Button onClick={start} disabled={left > 0 || !anyNew}>
                Import
              </Button>
              <Button variant="secondary" onClick={clear}>
                Clear
              </Button>
              {(left > 0 || !anyNew) && (
                <span className="text-body-secondary">
                  {left > 0
                    ? `${left} account${left > 1 ? "s" : ""} left`
                    : "Nothing new to import"}
                </span>
              )}
            </Stack>
          </>
        )}
      </Card.Body>
    </Card>
  );
}
