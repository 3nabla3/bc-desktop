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
import { isDone } from "./importedMonths";
import MonthPicker from "./MonthPicker";
import { currentMonth, monthName, monthRange, shiftMonth } from "./months";
import OpeningLine from "./OpeningLine";
import { chosenOpening, NO_CHOICES } from "./openings";
import type {
  Amount,
  Balance,
  ChecklistItem,
  Committed,
  ImportFile,
  Imports,
  Ledger,
  Prepared,
} from "./types";

export const fmt = (a: Amount | null) => (a ? `${a.number} ${a.currency}` : "");
export const fileName = (p: string) => p.split(/[\\/]/).pop();

const hasNew = (f: ImportFile) =>
  f.txns.length + f.balances.length + f.prices.length > 0;

/** The monthly checklist and drop card. Opens the categorize page, or writes right away if no row needs a category. */
export default function ImportView(props: {
  project: string;
  /** Null until loaded. Each new one prepares again. */
  ledger: Ledger | null;
  /** Null until loaded. */
  imports: Imports | null;
  /** Changes when a rule is removed, which prepares again. */
  removedRules: number;
  /** To start with, instead of last month without files. */
  start: { month: string; paths: string[] } | null;
  onImport: (
    prepared: Prepared,
    openings: Balance[],
    month: string,
    noFile: string[],
  ) => void;
  onCommitted: (c: Committed, month: string) => void;
}) {
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  const [error, setError] = useState("");
  // Separate, so preparing again never hides why a write failed.
  const [prepareError, setPrepareError] = useState("");
  const [month, setMonth] = useState(
    () => props.start?.month ?? shiftMonth(currentMonth(), -1),
  );
  // Files and folders given so far.
  const [given, setGiven] = useState<string[]>(props.start?.paths ?? []);
  // Accounts ticked "No file this month".
  const [ticked, setTicked] = useState<string[]>([]);
  const [choices, setChoices] = useState(NO_CHOICES);

  // Not importable until prepared again: that would save the removed rule back.
  useEffect(() => setPrepared(null), [props.removedRules]);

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
  }, [props.project, props.ledger, props.removedRules, month, given]);

  // Old paths stay first, so dedup leaves the rows already shown unchanged.
  // Always a new array: dropping a file again reads it again.
  function add(paths: string[]) {
    setError("");
    setChoices(NO_CHOICES);
    setGiven((old) => [...new Set([...old, ...paths])]);
  }

  function clear() {
    setGiven([]);
    setTicked([]);
    setChoices(NO_CHOICES);
    setPrepared(null);
  }

  function changeMonth(value: string) {
    setMonth(value);
    setTicked([]);
    setChoices(NO_CHOICES);
    // The old month's files must not be importable while the new one is prepared.
    setPrepared(null);
    setPrepareError("");
  }

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop") add(e.payload.paths);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Without accounts that left the ledger since: these get recorded.
  const noFile = ticked.filter((account) =>
    prepared?.checklist.some((c) => c.account === account),
  );

  async function pick() {
    const files = await open({ directory: false, multiple: true });
    if (files) add(files);
  }

  const isUndecided = (c: ChecklistItem) =>
    chosenOpening(c, choices) === undefined;
  const openings = (prepared?.checklist ?? []).flatMap(
    (c) => chosenOpening(c, choices) ?? [],
  );

  async function start() {
    if (!prepared) return;
    if (prepared.files.some((f) => f.needs_account.some(Boolean)))
      return props.onImport(prepared, openings, month, noFile);
    setError("");
    // Clear first: a second click (or a failed retry) must never append twice.
    clear();
    try {
      props.onCommitted(
        await invoke<Committed>("commit_import", {
          project: props.project,
          month,
          files: prepared.files,
          noFile,
          openings,
        }),
        month,
      );
    } catch (err) {
      setError(String(err));
    }
  }

  const isAlreadyImported = (account: string) =>
    isDone(props.imports?.[month]?.[account], month);
  // Accounts neither ready, ticked nor already imported, or with an opening balance to settle.
  const left = (prepared?.checklist ?? []).filter(
    (c) =>
      c.problems.length ||
      !(
        c.files ||
        noFile.includes(c.account) ||
        isAlreadyImported(c.account)
      ) ||
      isUndecided(c),
  ).length;
  const anyNew = prepared?.files.some(hasNew) || openings.length > 0;
  // Nothing to write, but the month or some of its accounts aren't recorded yet.
  const isOnlyToMark =
    left === 0 &&
    !anyNew &&
    [...(prepared?.files ?? []).map((file) => file.account), ...noFile].some(
      (account) => !isAlreadyImported(account),
    );
  const canImport = left === 0 && (anyNew || isOnlyToMark);

  return (
    <Card>
      <Card.Header>Import</Card.Header>
      <Card.Body>
        <div className="mb-3">
          <div className="mb-2">Month</div>
          <MonthPicker value={month} onChange={changeMonth} />
        </div>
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
                          <>
                            {isUndecided(c) ? (
                              <span className="text-warning-emphasis">
                                To settle
                              </span>
                            ) : (
                              <span className="text-success">Ready</span>
                            )}
                            <OpeningLine
                              item={c}
                              month={month}
                              choices={choices}
                              onConfirm={(opening) =>
                                setChoices({
                                  ...choices,
                                  confirmed: {
                                    ...choices.confirmed,
                                    [c.account]: opening,
                                  },
                                })
                              }
                              onType={(text) =>
                                setChoices({
                                  ...choices,
                                  typed: {
                                    ...choices.typed,
                                    [c.account]: text,
                                  },
                                })
                              }
                              onChangeMonth={changeMonth}
                            />
                          </>
                        ) : isAlreadyImported(c.account) ? (
                          <span className="text-success">Already imported</span>
                        ) : (
                          <Stack direction="horizontal" gap={3}>
                            Missing
                            <Form.Check
                              id={`no-file-${c.account}`}
                              label="No file this month"
                              checked={noFile.includes(c.account)}
                              onChange={(e) =>
                                setTicked(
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
                  {prepared.skipped.map(({ path, months }) => (
                    <tr key={path} className="opacity-50">
                      <td title={path}>{fileName(path)}</td>
                      <td colSpan={5}>
                        Nothing for {monthName(month)}: covers{" "}
                        {monthRange(months)}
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
              <Button onClick={start} disabled={!canImport}>
                {isOnlyToMark ? "Mark as imported" : "Import"}
              </Button>
              <Button variant="secondary" onClick={clear}>
                Clear
              </Button>
              {!canImport && (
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
