import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import Modal from "react-bootstrap/Modal";
import ImporterFields from "./ImporterFields";
import RootSelect from "./RootSelect";
import { dayName } from "./months";
import { openingDate } from "./openings";
import { hasStartingBalance, isDebt, negate, parseAmount } from "./setup";
import type { Balance, Importer, Ledger, Open } from "./types";

const today = () => new Date().toLocaleDateString("sv"); // YYYY-MM-DD, local time

/** Add (editing null) or edit an account. Mounted while open, so closing resets it. */
export default function AccountModal(props: {
  project: string;
  editing: Open | null;
  /** Null until loaded. */
  ledger: Ledger | null;
  onClose: () => void;
  /** Another account was opened from here: the window stays. */
  onAccountAdded: (ledger: Ledger) => void;
  onSaved: (ledger: Ledger) => void;
}) {
  const { editing } = props;
  const [importers, setImporters] = useState<Importer[]>([]);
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
  const opening = props.ledger?.openings.find(
    (other) => other.account === editing?.account,
  );
  const [balance, setBalance] = useState(() => {
    const number = opening?.amount?.number ?? "";
    return number && editing && isDebt(editing) ? negate(number) : number;
  });
  const [error, setError] = useState("");

  useEffect(() => {
    invoke<Importer[]>("importer_fields").then(setImporters);
  }, []);

  const fieldsOf = (name: string | undefined) =>
    importers.find((known) => known.name === name)?.fields ?? [];
  const importerFields = fieldsOf(importer);

  const accounts = (props.ledger?.opens ?? []).map((open) => open.account);

  const currencies = currency
    .split(",")
    .map((c) => c.trim())
    .filter(Boolean);
  const named = { account: `${root}:${account.trim()}`, currencies };
  const hasBalance = hasStartingBalance(named) && currencies.length === 1;
  const isReadOnly = !!opening?.problem;
  const number = parseAmount(balance);
  const isBadBalance = hasBalance && !isReadOnly && number === null;
  const balanceDate = openingDate(props.ledger, editing?.account, date);

  /** Null leaves it as it is, and zero removes it. */
  function newOpening(): Balance | null {
    if (!hasBalance || isReadOnly || (!number && !opening)) return null;
    return {
      date: balanceDate,
      account: named.account,
      amount: {
        number: number ? (isDebt(named) ? negate(number) : number) : "0",
        currency: currencies[0],
      },
    };
  }

  async function createAccount(name: string) {
    if (accounts.includes(name)) return;
    props.onAccountAdded(
      await invoke<Ledger>("add_account", {
        project: props.project,
        open: { date, account: name, currencies: [], meta: {} },
        opening: null,
      }),
    );
  }

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    // Keys the form doesn't manage pass through untouched.
    const meta: Record<string, string> = { ...editing?.meta };
    for (const k of [
      "description",
      "importer",
      ...fieldsOf(editing?.meta.importer).map(({ key }) => key),
    ])
      delete meta[k];
    // shortcut: trimming re-quotes an untouched value that has edge spaces; compare untrimmed if that matters.
    if (description.trim()) meta.description = description.trim();
    if (importer) {
      meta.importer = importer;
      for (const { key } of importerFields)
        if (fields[key]?.trim()) meta[key] = fields[key].trim();
    }
    const open: Open = {
      date,
      ...named,
      meta,
    };
    try {
      props.onSaved(
        await invoke<Ledger>(
          editing ? "update_account" : "add_account",
          editing
            ? {
                project: props.project,
                before: editing,
                after: open,
                opening: newOpening(),
              }
            : { project: props.project, open, opening: newOpening() },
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
          {hasBalance && (
            <Form.Group className="mb-3" controlId="account-balance">
              <Form.Label>
                {isDebt(named) ? "Amount you owed" : "Opening balance"}
              </Form.Label>
              <InputGroup hasValidation>
                <Form.Control
                  inputMode="decimal"
                  aria-describedby="account-balance-help"
                  readOnly={isReadOnly}
                  value={balance}
                  isInvalid={isBadBalance}
                  onChange={(e) => setBalance(e.target.value)}
                />
                <InputGroup.Text>{currencies[0]}</InputGroup.Text>
                <Form.Control.Feedback type="invalid">
                  Enter a number such as 1,234.50.
                </Form.Control.Feedback>
              </InputGroup>
              <Form.Text id="account-balance-help">
                {balanceDate && `on ${dayName(balanceDate)}`}
                {isReadOnly && <div>{opening.problem}</div>}
              </Form.Text>
            </Form.Group>
          )}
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
              {importers.map(({ name, label }) => (
                <option key={name} value={name}>
                  {label}
                </option>
              ))}
            </Form.Select>
          </Form.Group>
          <ImporterFields
            idPrefix="account"
            fields={importerFields}
            values={fields}
            canBeEmpty
            groups={[{ label: "Your accounts", accounts }]}
            onChange={(key, value) => setFields({ ...fields, [key]: value })}
            onCreate={createAccount}
          />
        </Modal.Body>
        <Modal.Footer>
          <Button variant="secondary" onClick={props.onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={isBadBalance}>
            {editing ? "Save" : "Add account"}
          </Button>
        </Modal.Footer>
      </Form>
    </Modal>
  );
}
