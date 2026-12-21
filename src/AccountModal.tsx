import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import Modal from "react-bootstrap/Modal";
import RootSelect from "./RootSelect";
import type { Ledger, Open } from "./types";

const today = () => new Date().toLocaleDateString("sv"); // YYYY-MM-DD, local time

/** Add (editing null) or edit an account. Mounted while open, so closing resets it. */
export default function AccountModal(props: {
  project: string;
  editing: Open | null;
  onClose: () => void;
  onSaved: (ledger: Ledger) => void;
}) {
  const { editing } = props;
  const [importers, setImporters] = useState<[string, string[]][]>([]);
  const [root, setRoot] = useState(editing?.account.split(":")[0] ?? "Assets");
  const [account, setAccount] = useState(
    editing?.account.split(":").slice(1).join(":") ?? "",
  );
  const [currency, setCurrency] = useState(editing?.currencies.join(",") ?? "");
  const [date, setDate] = useState(editing?.date ?? today());
  const [description, setDescription] = useState(
    editing?.meta.description ?? "",
  );
  const [importer, setImporter] = useState(editing?.meta.importer ?? "");
  const [fields, setFields] = useState<Record<string, string>>(
    editing?.meta ?? {},
  );
  const [error, setError] = useState("");

  useEffect(() => {
    invoke<[string, string[]][]>("importer_fields").then(setImporters);
  }, []);

  const fieldsOf = (name: string | undefined) =>
    importers.find(([n]) => n === name)?.[1] ?? [];
  const importerFields = fieldsOf(importer);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    // Keys the form doesn't manage pass through untouched.
    const meta: Record<string, string> = { ...editing?.meta };
    for (const k of [
      "description",
      "importer",
      ...fieldsOf(editing?.meta.importer),
    ])
      delete meta[k];
    // shortcut: trimming re-quotes an untouched value that has edge spaces; compare untrimmed if that matters.
    if (description.trim()) meta.description = description.trim();
    if (importer) {
      meta.importer = importer;
      for (const f of importerFields)
        if (fields[f]?.trim()) meta[f] = fields[f].trim();
    }
    const open: Open = {
      date,
      account: `${root}:${account.trim()}`,
      currencies: currency
        .split(",")
        .map((c) => c.trim())
        .filter(Boolean),
      meta,
    };
    try {
      props.onSaved(
        await invoke<Ledger>(
          editing ? "update_account" : "add_account",
          editing
            ? { project: props.project, before: editing, after: open }
            : { project: props.project, open },
        ),
      );
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <Modal show onHide={props.onClose}>
      <Form onSubmit={save}>
        <Modal.Header closeButton>
          <Modal.Title>
            {editing ? `Edit ${editing.account}` : "Add account"}
          </Modal.Title>
        </Modal.Header>
        <Modal.Body>
          {error && <Alert variant="danger">{error}</Alert>}
          <Form.Group className="mb-3">
            <Form.Label>Name</Form.Label>
            <InputGroup>
              <RootSelect
                roots={[
                  "Assets",
                  "Liabilities",
                  "Equity",
                  "Income",
                  "Expenses",
                ]}
                value={root}
                onChange={setRoot}
                disabled={!!editing}
              />
              <Form.Control
                required
                autoFocus={!editing}
                readOnly={!!editing}
                aria-label="Account name"
                placeholder="Bank:Chequing"
                value={account}
                onChange={(e) => setAccount(e.target.value)}
              />
            </InputGroup>
          </Form.Group>
          <Form.Group className="mb-3" controlId="account-currency">
            <Form.Label>Currency</Form.Label>
            <Form.Control
              placeholder="CAD"
              value={currency}
              onChange={(e) => setCurrency(e.target.value.toUpperCase())}
            />
          </Form.Group>
          <Form.Group className="mb-3" controlId="account-date">
            <Form.Label>Date</Form.Label>
            <Form.Control
              type="date"
              required
              value={date}
              onChange={(e) => setDate(e.target.value)}
            />
          </Form.Group>
          <Form.Group className="mb-3" controlId="account-description">
            <Form.Label>Description</Form.Label>
            <Form.Control
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
          </Form.Group>
          <Form.Group className="mb-3" controlId="account-importer">
            <Form.Label>Importer</Form.Label>
            <Form.Select
              value={importer}
              onChange={(e) => setImporter(e.target.value)}
            >
              <option value="">(none)</option>
              {importers.map(([n]) => (
                <option key={n}>{n}</option>
              ))}
            </Form.Select>
          </Form.Group>
          {importerFields.map((f) => (
            <Form.Group key={f} className="mb-3" controlId={`account-${f}`}>
              <Form.Label>{f}</Form.Label>
              <Form.Control
                value={fields[f] ?? ""}
                onChange={(e) => setFields({ ...fields, [f]: e.target.value })}
              />
            </Form.Group>
          ))}
        </Modal.Body>
        <Modal.Footer>
          <Button variant="secondary" onClick={props.onClose}>
            Cancel
          </Button>
          <Button type="submit">{editing ? "Save" : "Add account"}</Button>
        </Modal.Footer>
      </Form>
    </Modal>
  );
}
