import { type ReactNode, useState } from "react";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Table from "react-bootstrap/Table";
import {
  isDone,
  monthAccounts,
  monthState,
  type MonthAccount,
  type MonthState,
} from "./importedMonths";
import { YearGrid } from "./MonthPicker";
import { currentMonth, dayName, monthName, shiftMonth } from "./months";
import type { Imports, Ledger } from "./types";

/** Drawn: the "◐" of some fonts is too small to see. */
const HalfCircle = () => (
  <span
    className="d-inline-block rounded-circle"
    style={{
      width: "0.75em",
      height: "0.75em",
      border: "1px solid",
      background: "linear-gradient(90deg, currentColor 50%, transparent 50%)",
    }}
  />
);

const LOOKS: Record<
  MonthState,
  { label: string; symbol: ReactNode; className: string }
> = {
  imported: {
    label: "Imported",
    symbol: "✓",
    className: "text-bg-success border-success",
  },
  partial: {
    label: "Partly imported",
    symbol: <HalfCircle />,
    className: "bg-body text-warning-emphasis border-warning",
  },
  missed: {
    label: "Missed",
    symbol: "!",
    className: "text-bg-warning border-warning",
  },
  neutral: {
    label: "Not imported",
    symbol: "–",
    className: "bg-body-tertiary text-body-secondary",
  },
};

function fileText({ record }: MonthAccount) {
  if (!record) return "Not imported";
  return record.files.join(", ") || "No file this month";
}

/** A year of months, coloured by whether each was imported, so that a skipped one stands out. */
export default function ImportCalendar(props: {
  /** Null until loaded. */
  ledger: Ledger | null;
  imports: Imports | null;
  error: string;
  onImport: (month: string) => void;
}) {
  const now = currentMonth();
  const [year, setYear] = useState(() =>
    Number(shiftMonth(now, -1).slice(0, 4)),
  );
  // Whose details are shown.
  const [opened, setOpened] = useState<string | null>(null);

  const { ledger, imports } = props;
  const isLoaded = ledger && imports;
  const stateOf = (month: string) =>
    monthState(month, imports ?? {}, ledger?.opens ?? [], now);

  return (
    <Card className="mb-4">
      <Card.Header>Imported months</Card.Header>
      <Card.Body>
        {props.error && <Alert variant="danger">{props.error}</Alert>}
        {isLoaded && (
          <>
            <YearGrid
              year={year}
              onChange={(newYear) => {
                setYear(newYear);
                setOpened(null);
              }}
            >
              {(month) => {
                const { label, symbol, className } = LOOKS[stateOf(month)];
                return (
                  <Button
                    key={month}
                    variant="outline-secondary"
                    className={`${className} ${month === opened ? "fw-bold text-decoration-underline" : ""}`}
                    disabled={month > now}
                    aria-label={`${monthName(month)}: ${label.toLowerCase()}`}
                    aria-expanded={month === opened}
                    onClick={() => setOpened(month === opened ? null : month)}
                  >
                    <span aria-hidden>{symbol}</span>{" "}
                    {monthName(month).slice(0, 3)}
                  </Button>
                );
              }}
            </YearGrid>
            <div className="d-flex flex-wrap gap-3 mt-3 small">
              {Object.values(LOOKS).map(({ label, symbol, className }) => (
                <span key={label}>
                  <span
                    aria-hidden
                    className={`d-inline-block border rounded text-center ${className}`}
                    style={{ width: "1.5rem" }}
                  >
                    {symbol}
                  </span>{" "}
                  {label}
                </span>
              ))}
            </div>
            {opened && (
              <section className="mt-3">
                <h3 className="h6">{monthName(opened)}</h3>
                <Table size="sm" responsive>
                  <thead>
                    <tr>
                      <th>Account</th>
                      <th>Importer</th>
                      <th>Files</th>
                    </tr>
                  </thead>
                  <tbody>
                    {monthAccounts(opened, imports, ledger.opens).map(
                      (item) => (
                        <tr key={item.account}>
                          <td>{item.account}</td>
                          <td className="text-body-secondary">
                            {item.importer}
                          </td>
                          <td className="text-break">
                            {fileText(item)}
                            {item.record && !isDone(item.record, opened) && (
                              <div className="text-warning-emphasis">
                                Imported {dayName(item.record.day)}, before the
                                month ended
                              </div>
                            )}
                          </td>
                        </tr>
                      ),
                    )}
                  </tbody>
                </Table>
                {stateOf(opened) !== "imported" && (
                  <Button size="sm" onClick={() => props.onImport(opened)}>
                    Import {monthName(opened)}
                  </Button>
                )}
              </section>
            )}
          </>
        )}
      </Card.Body>
    </Card>
  );
}
