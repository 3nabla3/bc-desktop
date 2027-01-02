import Badge from "react-bootstrap/Badge";
import ListGroup from "react-bootstrap/ListGroup";
import { fmt } from "./ImportView";
import type { Entry, Section } from "./recap";

const title = ({ kind, account }: Section) =>
  kind === "uncategorized"
    ? "Uncategorized"
    : kind === "complete"
      ? "Already complete"
      : account;

/** What the import writes, by picked account. Clicking a row opens it to change its pick. */
export default function ImportRecap(props: {
  sections: Section[];
  /** Keys of the sections showing only their heading. */
  collapsed: string[];
  isDisabled: boolean;
  onToggle: (key: string) => void;
  onOpen: (number: number) => void;
}) {
  return props.sections.map((section) => {
    const { kind, account, entries, totals } = section;
    const key = account ?? kind;
    const isCollapsed = props.collapsed.includes(key);
    const isSkipped = kind === "uncategorized";
    return (
      <section key={key} className="mb-4">
        <h3 className={`h6 ${isSkipped ? "text-warning-emphasis" : ""}`}>
          <button
            type="button"
            className="bg-transparent border-0 p-0 text-start text-reset fw-medium"
            aria-expanded={!isCollapsed}
            onClick={() => props.onToggle(key)}
          >
            <span aria-hidden>{isCollapsed ? "▸" : "▾"} </span>
            {[
              title(section),
              `${entries.length} transaction${entries.length > 1 ? "s" : ""}`,
              ...totals.map(fmt),
            ].join(" · ")}
          </button>
        </h3>
        {isSkipped && (
          <p className="text-warning-emphasis">
            These go to Expenses:Uncategorized.
          </p>
        )}
        {!isCollapsed && (
          <ListGroup>
            {entries.map((entry, position) => {
              const { number } = entry;
              return number === null ? (
                <ListGroup.Item key={position}>
                  <EntryLine entry={entry} />
                </ListGroup.Item>
              ) : (
                <ListGroup.Item
                  key={position}
                  action
                  variant={isSkipped ? "warning" : undefined}
                  disabled={props.isDisabled}
                  onClick={() => props.onOpen(number)}
                >
                  <EntryLine entry={entry} />
                </ListGroup.Item>
              );
            })}
          </ListGroup>
        )}
      </section>
    );
  });
}

function EntryLine({ entry }: { entry: Entry }) {
  const { number, transaction, account, other, isByRule } = entry;
  const accounts =
    number === null
      ? transaction.postings.map((posting) => posting.account)
      : [account];
  return (
    <span className="d-flex gap-3">
      <span className="text-nowrap">{transaction.date}</span>
      <span className="flex-grow-1 text-break">
        {[transaction.payee, transaction.narration].filter(Boolean).join(" / ")}
        {isByRule && (
          <Badge bg="secondary" className="ms-2">
            Rule
          </Badge>
        )}
        <small className="d-block opacity-75">
          {[...new Set(accounts)].join(", ")}
        </small>
        {other && (
          <small className="d-block opacity-75">
            Transfer with {other.account}, {other.date}
          </small>
        )}
      </span>
      <span className="text-nowrap">
        {fmt(transaction.postings[0]?.amount ?? null)}
      </span>
    </span>
  );
}
