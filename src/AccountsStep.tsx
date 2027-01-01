import { useState } from "react";
import Accordion from "react-bootstrap/Accordion";
import Button from "react-bootstrap/Button";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import ImporterFields from "./ImporterFields";
import { fileName } from "./ImportView";
import {
  balanceText,
  type Edit,
  type Edits,
  hasStartingBalance,
  isCurrency,
  isDebt,
  parseAmount,
} from "./setup";
import { describeStatement } from "./StatementsStep";
import type { Importer, Open, Statement } from "./types";
import type { HandAccount } from "./Wizard";

/** Second screen: one closed line per account, with what the files don't tell. */
export default function AccountsStep(props: {
  /** With the edits applied. */
  accounts: Statement[];
  byHand: HandAccount[];
  edits: Edits;
  nameErrors: Record<string, string>;
  hasErrors: boolean;
  /** Ids of the lines opened at least once. */
  seen: string[];
  importerOf: (open: Open) => Importer | undefined;
  /** Opened with the project for the fields. */
  newAccounts: string[];
  onOpen: (id: string) => void;
  onEdit: (id: string, change: Edit) => void;
  onNamed: (account: Statement) => void;
  onCreate: (account: string) => Promise<void>;
  /** Returns its id. */
  onAddByHand: () => string;
  onBack: () => void;
  onNext: () => void;
}) {
  const { accounts, edits, nameErrors } = props;
  const [openId, setOpenId] = useState<string | null>(null);

  function show(id: string | null) {
    setOpenId(id);
    if (id) props.onOpen(id);
  }

  const groups = [
    {
      label: "From your statements",
      accounts: accounts.map(({ open }) => open.account),
    },
    { label: "New, created with the project", accounts: props.newAccounts },
  ];

  return (
    <>
      <h1 className="h4">Check your accounts</h1>
      <p className="text-body-secondary">
        {accounts.length
          ? "Every account is a line. Open one to check what Beanbook filled in."
          : "No accounts yet."}
      </p>
      <Accordion
        activeKey={openId}
        onSelect={(key) => show(typeof key === "string" ? key : null)}
      >
        {accounts.map((account) => {
          const { id, open, files } = account;
          const importer = props.importerOf(open);
          const byHand = props.byHand.find((other) => other.id === id);
          const edit = edits[id];
          const fields = (importer?.fields ?? []).filter(
            ({ kind }) => kind !== "file",
          );
          const hasBalance = hasStartingBalance(open);
          const balance = balanceText(account, edit);
          const isBadBalance = hasBalance && parseAmount(balance) === null;
          const isBadCurrency = !!byHand && !isCurrency(open.currencies[0]);
          const toCheck = byHand
            ? 1
            : fields.length + (hasBalance && !account.starting_balance ? 1 : 0);
          const balanceLabel = `${isDebt(open) ? "Amount you owed" : "Balance"} before your first statement`;
          return (
            <Accordion.Item key={id} eventKey={id}>
              <Accordion.Header as="h2">
                <span className="flex-grow-1 pe-3 text-break">
                  <strong>{importer?.label ?? "Added by hand"}</strong>{" "}
                  <span className="text-body-secondary">
                    {byHand
                      ? fileName(byHand.file)
                      : describeStatement(account)}
                  </span>
                  <span className="d-block small text-body-secondary mt-1">
                    {open.account}
                  </span>
                </span>
                <span className="me-3 text-nowrap">
                  {nameErrors[id] || isBadBalance || isBadCurrency ? (
                    <span className="text-danger">To fix</span>
                  ) : toCheck && !props.seen.includes(id) ? (
                    <span className="text-warning-emphasis">
                      {toCheck} to check
                    </span>
                  ) : (
                    <span className="text-success">Ready</span>
                  )}
                </span>
              </Accordion.Header>
              <Accordion.Body>
                <p className="small text-body-secondary text-break">
                  {byHand
                    ? "Beanbook can't import statements for this account."
                    : files.map(({ path }) => fileName(path)).join(", ")}
                </p>
                <Form.Group className="mb-3" controlId={`${id}-name`}>
                  <Form.Label className="mb-0">
                    Account in your ledger
                  </Form.Label>
                  <Form.Control
                    value={edit?.typedName ?? open.account}
                    isInvalid={!!nameErrors[id]}
                    onChange={(e) =>
                      props.onEdit(id, { typedName: e.target.value })
                    }
                    onBlur={() => props.onNamed(account)}
                  />
                  <Form.Control.Feedback type="invalid">
                    {nameErrors[id]}
                  </Form.Control.Feedback>
                </Form.Group>
                {byHand && (
                  <Form.Group className="mb-3" controlId={`${id}-currency`}>
                    <Form.Label className="mb-0">Currency</Form.Label>
                    <Form.Control
                      value={open.currencies[0]}
                      isInvalid={isBadCurrency}
                      onChange={(e) =>
                        props.onEdit(id, {
                          currency: e.target.value.trim().toUpperCase(),
                        })
                      }
                    />
                    <Form.Control.Feedback type="invalid">
                      Enter a currency code such as CAD.
                    </Form.Control.Feedback>
                  </Form.Group>
                )}
                <ImporterFields
                  idPrefix={id}
                  fields={fields}
                  values={open.meta}
                  groups={groups}
                  onChange={(key, value) =>
                    props.onEdit(id, {
                      fields: { ...edit?.fields, [key]: value },
                    })
                  }
                  onCreate={props.onCreate}
                />
                {hasBalance && (
                  <Form.Group controlId={`${id}-balance`}>
                    <Form.Label className="mb-0">{balanceLabel}</Form.Label>
                    <Form.Text
                      as="div"
                      id={`${id}-balance-help`}
                      className="mt-0 mb-1"
                    >
                      {byHand
                        ? "Leave it empty to start from zero."
                        : account.starting_balance
                          ? "Calculated from the file."
                          : "This file doesn't say. Look at your previous statement, or leave it empty to start from zero."}
                    </Form.Text>
                    <InputGroup hasValidation>
                      <Form.Control
                        inputMode="decimal"
                        aria-describedby={`${id}-balance-help`}
                        value={balance}
                        isInvalid={isBadBalance}
                        onChange={(e) =>
                          props.onEdit(id, { balance: e.target.value })
                        }
                      />
                      <InputGroup.Text>{open.currencies[0]}</InputGroup.Text>
                      <Form.Control.Feedback type="invalid">
                        Enter a number such as 1,234.50.
                      </Form.Control.Feedback>
                    </InputGroup>
                  </Form.Group>
                )}
              </Accordion.Body>
            </Accordion.Item>
          );
        })}
      </Accordion>
      <Button
        size="sm"
        variant="outline-primary"
        className="mt-3"
        onClick={() => show(props.onAddByHand())}
      >
        Add an account by hand
      </Button>
      {props.hasErrors && (
        <p className="text-danger mt-3 mb-0" role="alert">
          Fix the accounts marked "To fix" to continue.
        </p>
      )}
      <div className="d-flex gap-2 mt-4">
        <Button variant="secondary" onClick={props.onBack}>
          Back
        </Button>
        <Button onClick={props.onNext}>Next: categories</Button>
      </div>
    </>
  );
}
