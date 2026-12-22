import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Stack from "react-bootstrap/Stack";
import Table from "react-bootstrap/Table";
import type { Amount, Committed, Prepared } from "./types";

export const fmt = (a: Amount | null) => (a ? `${a.number} ${a.currency}` : "");
export const fileName = (p: string) => p.split(/[\\/]/).pop();

/** The drop card and its summary. Opens the categorize page, or writes right away if no row needs a category. */
export default function ImportView(props: {
  project: string;
  onImport: (prepared: Prepared) => void;
  onCommitted: (c: Committed) => void;
}) {
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  const [error, setError] = useState("");
  // Files and folders given so far; a ref so the drop listener sees the latest.
  const given = useRef<string[]>([]);

  // Re-prepares old paths first, so dedup leaves the rows already shown unchanged.
  function add(paths: string[]) {
    const fresh = paths.filter((p) => !given.current.includes(p));
    if (!fresh.length) return;
    given.current = [...given.current, ...fresh];
    setError("");
    invoke<Prepared>("prepare_import", {
      project: props.project,
      paths: given.current,
    })
      .then(setPrepared)
      .catch((err) => {
        given.current = given.current.filter((p) => !fresh.includes(p));
        setError(String(err));
      });
  }

  function clear() {
    given.current = [];
    setPrepared(null);
  }

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop") add(e.payload.paths);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [props.project]);

  async function pick() {
    const files = await open({ directory: false, multiple: true });
    if (files) add(files);
  }

  async function start() {
    if (!prepared) return;
    if (prepared.files.some((f) => f.needs_account.some(Boolean)))
      return props.onImport(prepared);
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

  return (
    <Card>
      <Card.Header>Import</Card.Header>
      <Card.Body>
        <Card.Text>
          Drop CSV files or folders onto the window, or{" "}
          <Button size="sm" variant="outline-primary" onClick={pick}>
            Select files
          </Button>
        </Card.Text>
        {error && <Alert variant="danger">{error}</Alert>}
        {prepared && (
          <>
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
                    className={f.txns.length ? undefined : "opacity-50"}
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
            <Stack direction="horizontal" gap={2}>
              <Button
                onClick={start}
                disabled={!prepared.files.some((f) => f.txns.length)}
              >
                Import
              </Button>
              <Button variant="secondary" onClick={clear}>
                Clear
              </Button>
            </Stack>
          </>
        )}
      </Card.Body>
    </Card>
  );
}
