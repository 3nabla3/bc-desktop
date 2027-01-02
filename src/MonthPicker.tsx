import { type ReactNode, useState } from "react";
import Button from "react-bootstrap/Button";
import ButtonGroup from "react-bootstrap/ButtonGroup";
import Dropdown from "react-bootstrap/Dropdown";
import { currentMonth, monthName, shiftMonth } from "./months";

/** One month or year back or forward. */
function Arrow(props: {
  label: string;
  symbol: string;
  size?: "sm";
  isDisabled?: boolean;
  onClick: () => void;
}) {
  return (
    <Button
      variant="outline-secondary"
      size={props.size}
      aria-label={props.label}
      // Not `disabled`: that would drop the keyboard focus when the last month is reached.
      aria-disabled={props.isDisabled}
      className={`text-body ${props.isDisabled ? "disabled" : ""}`}
      onClick={() => {
        if (!props.isDisabled) props.onClick();
      }}
    >
      {props.symbol}
    </Button>
  );
}

/** The months of a year in 4 columns, under arrows to change the year, up to the current one. */
export function YearGrid(props: {
  year: number;
  onChange: (year: number) => void;
  children: (month: string) => ReactNode;
}) {
  const { year, onChange } = props;
  return (
    <>
      <div className="d-flex align-items-center justify-content-between mb-2">
        <Arrow
          label="Previous year"
          symbol="‹"
          size="sm"
          onClick={() => onChange(year - 1)}
        />
        <strong aria-live="polite">{year}</strong>
        <Arrow
          label="Next year"
          symbol="›"
          size="sm"
          isDisabled={year >= Number(currentMonth().slice(0, 4))}
          onClick={() => onChange(year + 1)}
        />
      </div>
      <div
        className="d-grid gap-1"
        style={{ gridTemplateColumns: "repeat(4, 1fr)" }}
      >
        {Array.from({ length: 12 }, (_, index) =>
          props.children(shiftMonth(`${year}-01`, index)),
        )}
      </div>
    </>
  );
}

/** Picks a month ("YYYY-MM") up to the current one. */
export default function MonthPicker(props: {
  value: string;
  onChange: (month: string) => void;
}) {
  const { value, onChange } = props;
  // The year shown in the menu.
  const [year, setYear] = useState(Number(value.slice(0, 4)));
  const now = currentMonth();

  return (
    <Dropdown
      as={ButtonGroup}
      onToggle={(isOpen) => {
        if (isOpen) setYear(Number(value.slice(0, 4)));
      }}
    >
      <Arrow
        label="Previous month"
        symbol="‹"
        onClick={() => onChange(shiftMonth(value, -1))}
      />
      <Dropdown.Toggle
        variant="outline-secondary"
        aria-label={`Month: ${monthName(value)}`}
        className="text-body rounded-0"
        style={{ width: "12rem" }}
      >
        {monthName(value)}
      </Dropdown.Toggle>
      {/* Before the last arrow: Bootstrap only rounds the group's last child. */}
      <Dropdown.Menu className="p-2" style={{ width: "19rem" }}>
        <YearGrid year={year} onChange={setYear}>
          {(month) => (
            <Dropdown.Item
              key={month}
              as="button"
              type="button"
              active={month === value}
              disabled={month > now}
              aria-label={monthName(month)}
              aria-pressed={month === value}
              className="rounded text-center px-0"
              onClick={() => onChange(month)}
            >
              {monthName(month).slice(0, 3)}
            </Dropdown.Item>
          )}
        </YearGrid>
      </Dropdown.Menu>
      <Arrow
        label="Next month"
        symbol="›"
        isDisabled={value >= now}
        onClick={() => onChange(shiftMonth(value, 1))}
      />
    </Dropdown>
  );
}
