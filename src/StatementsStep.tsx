import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import CloseButton from "react-bootstrap/CloseButton";
import ListGroup from "react-bootstrap/ListGroup";
import Spinner from "react-bootstrap/Spinner";
import { fileName } from "./ImportView";
import { monthRange } from "./months";
import type { Importer, Inspected, Open, Statement } from "./types";
import type { HandAccount } from "./Wizard";

/** What tells an account from the others of the same kind. */
export function describeStatement({ open, files }: Statement) {
  const { meta, currencies, date } = open;
  switch (meta.importer) {
    case "scotia-chequing":
      return `Account ending in ${meta["account-last4"]}`;
    case "scotia-visa":
      return `Card ending in ${meta["card-last4"]}`;
    case "wealthsimple":
      return meta["account-id"];
    case "wise":
      return `${currencies[0]} balance`;
    case "adp-paystub":
      return files.length > 1 ? `${files.length} pay stubs` : `Paid ${date}`;
    default:
      return "";
  }
}

/** First screen: the files, one line per account. */
export default function StatementsStep(props: {
  importers: Importer[];
  inspected: Inspected;
  byHand: HandAccount[];
  isInspecting: boolean;
  error: string;
  onAdd: (paths: string[]) => void;
  onRemove: (paths: string[]) => void;
  onAddByHand: (path: string) => void;
  onRemoveByHand: (id: string) => void;
  onCancel: () => void;
  onNext: () => void;
}) {
  const { inspected, byHand, isInspecting } = props;
  const { statements, unrecognized, errors } = inspected;
  const [isOver, setIsOver] = useState(false);

  const onAdd = useRef(props.onAdd);
  onAdd.current = props.onAdd;
  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent(({ payload }) => {
      setIsOver(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") onAdd.current(payload.paths);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  async function pick() {
    const files = await open({ multiple: true });
    if (files) props.onAdd(files);
  }

  const labelOf = ({ meta }: Open) =>
    props.importers.find(({ name }) => name === meta.importer)?.label;
  const unusable = [
    ...errors,
    ...unrecognized.map((path) => ({
      path,
      message: "Not recognized. Beanbook can't read this bank's files yet.",
    })),
  ];
  const hasAccounts = statements.length + byHand.length > 0;

  return (
    <>
      <h1 className="h3">Welcome to Beanbook</h1>
      <p>
        Download your latest statements from your banks, cards, investments and
        payroll, one file per month, then drop them all here. Beanbook sets up
        your accounts from them.
      </p>
      <button
        type="button"
        className={`d-block w-100 rounded bg-body-tertiary text-body px-3 ${hasAccounts ? "py-3" : "py-5"}`}
        style={{
          border: `2px dashed var(${isOver ? "--bs-primary-text-emphasis" : "--bs-border-color"})`,
        }}
        onClick={pick}
      >
        <span className={`d-block ${hasAccounts ? "" : "fs-5"}`}>
          {hasAccounts ? "Drop more files here" : "Drop your statements here"}
        </span>
        <span className="text-body-secondary">or click to select files</span>
      </button>
      <p className="small text-body-secondary mt-2">
        The files stay on your computer. Don't rename them: some have the
        account number in their name.
      </p>
      <details className="mb-3">
        <summary>Which statements can Beanbook read?</summary>
        <ul className="mt-2 mb-0">
          {props.importers.map(({ name, label, format }) => (
            <li key={name}>
              {label} <span className="text-body-secondary">({format})</span>
            </li>
          ))}
        </ul>
      </details>
      {props.error && <Alert variant="danger">{props.error}</Alert>}
      <div role="status" className="mb-2">
        {isInspecting && (
          <>
            <Spinner size="sm" /> Reading your statements…
          </>
        )}
      </div>
      <ListGroup>
        {statements.map((statement) => (
          <Line
            key={statement.id}
            title={labelOf(statement.open) ?? ""}
            detail={describeStatement(statement)}
            files={statement.files.map(({ path }) => fileName(path)).join(", ")}
            warnings={statement.files
              .filter(({ months }) => months.length > 1)
              .map(
                ({ path, months }) =>
                  `${statement.files.length > 1 ? `${fileName(path)} covers` : "Covers"} ${monthRange(months)}. Beanbook sets up the account from it, but to import your transactions, download one file per month.`,
              )}
            isDisabled={isInspecting}
            onRemove={() =>
              props.onRemove(statement.files.map(({ path }) => path))
            }
          >
            <span className="text-success">Recognized</span>
          </Line>
        ))}
        {byHand.map(({ id, file }) => (
          <Line
            key={id}
            title="Added by hand"
            detail={fileName(file) ?? ""}
            onRemove={() => props.onRemoveByHand(id)}
          />
        ))}
        {unusable.map(({ path, message }) => (
          <Line
            key={path}
            files={fileName(path)}
            warnings={[message]}
            isDisabled={isInspecting}
            onRemove={() => props.onRemove([path])}
          >
            <Button
              size="sm"
              variant="outline-primary"
              disabled={isInspecting}
              onClick={() => props.onAddByHand(path)}
            >
              Add the account by hand
            </Button>
          </Line>
        ))}
      </ListGroup>
      <div className="d-flex gap-2 mt-4">
        <Button variant="secondary" onClick={props.onCancel}>
          Cancel
        </Button>
        <Button disabled={isInspecting} onClick={props.onNext}>
          {hasAccounts
            ? "Next: check your accounts"
            : "Continue without statements"}
        </Button>
      </div>
    </>
  );
}

function Line(props: {
  title?: string;
  detail?: string;
  files?: string;
  warnings?: string[];
  isDisabled?: boolean;
  onRemove: () => void;
  children?: React.ReactNode;
}) {
  const { title, detail, files } = props;
  return (
    <ListGroup.Item className="d-flex flex-wrap flex-sm-nowrap align-items-center gap-3">
      <div className="me-auto text-break">
        {title && <strong>{title}</strong>}{" "}
        <span className="text-body-secondary">{detail}</span>
        {files && (
          <div className={title ? "small text-body-secondary" : ""}>
            {files}
          </div>
        )}
        {props.warnings?.map((warning) => (
          <div key={warning} className="small text-warning-emphasis">
            {warning}
          </div>
        ))}
      </div>
      {props.children}
      <CloseButton
        aria-label={`Remove ${[title, detail].filter(Boolean).join(", ") || files}`}
        disabled={props.isDisabled}
        onClick={props.onRemove}
      />
    </ListGroup.Item>
  );
}
