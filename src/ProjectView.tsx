import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Navbar from "react-bootstrap/Navbar";
import Table from "react-bootstrap/Table";
import AccountModal from "./AccountModal";
import CategorizeView from "./CategorizeView";
import ImportView from "./ImportView";
import type { Committed, Ledger, Open, Prepared } from "./types";

export default function ProjectView(props: {
  project: string;
  onClose: () => void;
}) {
  const [ledger, setLedger] = useState<Ledger | null>(null);
  const [error, setError] = useState("");
  // The account modal: null when closed, `editing: null` when adding.
  const [modal, setModal] = useState<{ editing: Open | null } | null>(null);
  // Set while the categorize page is shown instead of the dashboard.
  const [importing, setImporting] = useState<Prepared | null>(null);
  const [notes, setNotes] = useState<string[]>([]);

  useEffect(() => {
    invoke<Ledger>("load_ledger", { project: props.project }).then(
      setLedger,
      (e) => setError(String(e)),
    );
  }, [props.project]);

  function committed(c: Committed) {
    setImporting(null);
    setLedger(c.ledger);
    setNotes(c.notes);
  }

  if (importing)
    return (
      <CategorizeView
        project={props.project}
        prepared={importing}
        onDone={committed}
        onCancel={() => setImporting(null)}
      />
    );

  return (
    <>
      <Navbar className="mb-4 border-bottom">
        <Navbar.Brand>{ledger?.title ?? "Untitled ledger"}</Navbar.Brand>
        <Button
          variant="outline-secondary"
          size="sm"
          className="ms-auto"
          onClick={props.onClose}
        >
          Close project
        </Button>
      </Navbar>
      {error && <Alert variant="danger">{error}</Alert>}
      {!!ledger?.errors.length && (
        <Alert variant="danger">
          <ul className="mb-0">
            {ledger.errors.map((e, i) => (
              <li key={i}>{e}</li>
            ))}
          </ul>
        </Alert>
      )}
      {notes.length > 0 && (
        <Alert variant="success" dismissible onClose={() => setNotes([])}>
          <ul className="mb-0">
            {notes.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
        </Alert>
      )}

      <Card className="mb-4">
        <Card.Header className="d-flex align-items-center">
          Accounts
          <Button
            size="sm"
            className="ms-auto"
            onClick={() => setModal({ editing: null })}
          >
            Add account
          </Button>
        </Card.Header>
        <Table size="sm" hover className="mb-0">
          <thead>
            <tr>
              <th>Account</th>
              <th>Currency</th>
              <th>Opened</th>
              <th>Importer</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {ledger?.opens.map((o) => (
              <tr key={o.account}>
                <td>{o.account}</td>
                <td>{o.currencies.join(", ")}</td>
                <td>{o.date}</td>
                <td>{o.meta.importer ?? ""}</td>
                <td className="text-end">
                  <Button
                    size="sm"
                    variant="link"
                    className="py-0"
                    onClick={() => setModal({ editing: o })}
                  >
                    Edit
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </Table>
      </Card>

      <ImportView
        project={props.project}
        onImport={setImporting}
        onCommitted={committed}
      />

      {modal && (
        <AccountModal
          project={props.project}
          editing={modal.editing}
          onClose={() => setModal(null)}
          onSaved={(l) => {
            setLedger(l);
            setModal(null);
          }}
        />
      )}
    </>
  );
}
