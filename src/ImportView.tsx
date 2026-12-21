import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import ListGroup from "react-bootstrap/ListGroup";
import Stack from "react-bootstrap/Stack";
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
            <ListGroup className="mb-3">
              {prepared.files.map((f) => (
                <ListGroup.Item key={f.path} title={f.path}>
                  {fileName(f.path)} → {f.account} ({f.importer}),{" "}
                  {f.txns.length} new, {f.duplicates} duplicates
                  {f.balances
                    .map((b) => `, balance ${b.date} ${fmt(b.amount)}`)
                    .join("")}
                </ListGroup.Item>
              ))}
              {prepared.unrecognized.map((p) => (
                <ListGroup.Item key={p} variant="warning" title={p}>
                  {fileName(p)}: unrecognized, skipped
                </ListGroup.Item>
              ))}
              {prepared.errors.map((e) => (
                <ListGroup.Item key={e} variant="danger">
                  {e}
                </ListGroup.Item>
              ))}
            </ListGroup>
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
