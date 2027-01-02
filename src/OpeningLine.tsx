import Button from "react-bootstrap/Button";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import { dayName, monthName } from "./months";
import { chosenOpening, type OpeningChoices, shownAmount } from "./openings";
import { isDebt, parseAmount } from "./setup";
import type { Balance, ChecklistItem } from "./types";

/** What the import found about an account's opening balance, with the choices it needs. */
export default function OpeningLine(props: {
  item: ChecklistItem;
  /** The month of the import. */
  month: string;
  choices: OpeningChoices;
  onConfirm: (opening: Balance) => void;
  onType: (text: string) => void;
  onChangeMonth: (month: string) => void;
}) {
  const { item, choices } = props;
  const { account, opening } = item;
  if (!opening) return null;
  const month = monthName(props.month);
  const isChosen = !!chosenOpening(item, choices);
  const confirmButton = (balance: Balance, label: string) => (
    <Button
      size="sm"
      variant={isChosen ? "primary" : "outline-primary"}
      aria-pressed={isChosen}
      onClick={() => props.onConfirm(balance)}
    >
      {label}
    </Button>
  );

  switch (opening.kind) {
    case "move": {
      const { date, amount } = opening.opening;
      return (
        <>
          <p className="mb-2">
            The opening balance will become {shownAmount(account, amount)} on{" "}
            {dayName(date)}.
          </p>
          {confirmButton(opening.opening, "Confirm")}
        </>
      );
    }
    case "start": {
      const amount = shownAmount(account, opening.opening.amount);
      const earlier = opening.earlier_month;
      return (
        <>
          <p className="mb-2">
            This account should have {amount} before {month}, but your ledger
            has {shownAmount(account, opening.current)}.
          </p>
          <div className="d-flex flex-wrap gap-2">
            {confirmButton(
              opening.opening,
              `Start in ${month.split(" ")[0]} with ${amount}`,
            )}
            {earlier && (
              <Button
                size="sm"
                variant="outline-primary"
                onClick={() => props.onChangeMonth(earlier)}
              >
                Import the earlier months first
              </Button>
            )}
          </div>
          {!earlier && (
            <p className="small text-body-secondary mt-2 mb-0">
              To import the earlier months first, add their files.
            </p>
          )}
        </>
      );
    }
    case "ask": {
      const text = choices.typed[account] ?? "";
      return (
        <Form.Group controlId={`opening-${account}`}>
          <Form.Label className="mb-1">
            {isDebt(item) ? "Amount you owed" : "Balance"} on{" "}
            {dayName(opening.date)}
          </Form.Label>
          <InputGroup size="sm" hasValidation>
            <Form.Control
              required
              inputMode="decimal"
              value={text}
              isInvalid={parseAmount(text) === null}
              onChange={(e) => props.onType(e.target.value)}
            />
            <InputGroup.Text>{opening.currency}</InputGroup.Text>
            <Form.Control.Feedback type="invalid">
              Enter a number such as 1,234.50.
            </Form.Control.Feedback>
          </InputGroup>
        </Form.Group>
      );
    }
    case "differs": {
      const difference = shownAmount(account, opening.difference);
      return (
        <div className="text-warning-emphasis">
          The closing balance is {difference.replace("-", "")}{" "}
          {difference.startsWith("-") ? "less" : "more"} than your ledger will
          have.{" "}
          {opening.last &&
            `The last transaction before ${month} is from ${dayName(opening.last)}. `}
          If months are missing, import them first.
        </div>
      );
    }
  }
}
