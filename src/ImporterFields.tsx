import { useState } from "react";
import Button from "react-bootstrap/Button";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import type { ImporterField } from "./types";

/** The accounts a field can point to, under a heading. */
export type AccountGroup = { label: string; accounts: string[] };

const CREATE = "+";

/** One explained input per metadata key of an importer. */
export default function ImporterFields(props: {
  idPrefix: string;
  fields: ImporterField[];
  values: Record<string, string>;
  groups: AccountGroup[];
  /** Offers "(none)" for the accounts. */
  canBeEmpty?: boolean;
  onChange: (key: string, value: string) => void;
  /** Makes the account available. Rejects with the reason when it can't. */
  onCreate: (account: string) => Promise<void>;
}) {
  return props.fields.map((field) => {
    const { key, label, help, kind } = field;
    const id = `${props.idPrefix}-${key}`;
    const value = props.values[key] ?? "";
    const onChange = (changed: string) => props.onChange(key, changed);
    return (
      <Form.Group key={id} className="mb-3" controlId={id}>
        <Form.Label className="mb-0">{label}</Form.Label>
        <Form.Text as="div" id={`${id}-help`} className="mt-0 mb-1">
          {help}
        </Form.Text>
        {kind === "account" ? (
          <AccountSelect
            field={field}
            describedBy={`${id}-help`}
            value={value}
            groups={props.groups}
            canBeEmpty={props.canBeEmpty}
            onChange={onChange}
            onCreate={props.onCreate}
          />
        ) : (
          <Form.Control
            aria-describedby={`${id}-help`}
            value={value}
            onChange={(e) => onChange(e.target.value)}
          />
        )}
      </Form.Group>
    );
  });
}

/** An account, or the inline form that creates one. Gets its id from the form group. */
function AccountSelect(props: {
  field: ImporterField;
  describedBy: string;
  value: string;
  groups: AccountGroup[];
  canBeEmpty?: boolean;
  onChange: (account: string) => void;
  onCreate: (account: string) => Promise<void>;
}) {
  const { value, groups } = props;
  // Null while choosing from the list.
  const [newName, setNewName] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [isBusy, setIsBusy] = useState(false);
  // The list takes the focus back from the inline form.
  const [hasClosed, setHasClosed] = useState(false);

  function close() {
    setNewName(null);
    setError("");
    setHasClosed(true);
  }

  async function create() {
    const account = (newName ?? "").trim();
    setIsBusy(true);
    try {
      await props.onCreate(account);
      props.onChange(account);
      close();
    } catch (e) {
      setError(String(e));
    } finally {
      setIsBusy(false);
    }
  }

  if (newName !== null)
    return (
      <InputGroup hasValidation>
        <Form.Control
          autoFocus
          aria-label={`New account: ${props.field.label}`}
          value={newName}
          isInvalid={!!error}
          onChange={(e) => setNewName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            // Not the form around it.
            e.preventDefault();
            if (!isBusy) create();
          }}
        />
        <Button disabled={isBusy} onClick={create}>
          Create
        </Button>
        <Button variant="outline-secondary" onClick={close}>
          Cancel
        </Button>
        <Form.Control.Feedback type="invalid">{error}</Form.Control.Feedback>
      </InputGroup>
    );

  const isListed = groups.some(({ accounts }) => accounts.includes(value));
  return (
    <Form.Select
      autoFocus={hasClosed}
      aria-describedby={props.describedBy}
      value={value}
      onChange={(e) => {
        if (e.target.value !== CREATE) return props.onChange(e.target.value);
        setNewName(`${(value || props.field.default).split(":")[0]}:`);
      }}
    >
      {(props.canBeEmpty || !value) && <option value="">(none)</option>}
      {value && !isListed && <option>{value}</option>}
      {groups.map(
        ({ label, accounts }) =>
          accounts.length > 0 && (
            <optgroup key={label} label={label}>
              {accounts.map((account) => (
                <option key={account}>{account}</option>
              ))}
            </optgroup>
          ),
      )}
      <option value={CREATE}>Create another account…</option>
    </Form.Select>
  );
}
