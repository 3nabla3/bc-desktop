import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import Button from "react-bootstrap/Button";
import ButtonGroup from "react-bootstrap/ButtonGroup";
import Card from "react-bootstrap/Card";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import ListGroup from "react-bootstrap/ListGroup";
import ProgressBar from "react-bootstrap/ProgressBar";
import {
  CATALOGUE,
  type Category,
  type Choices,
  isSelected,
  isSuggested,
  type Merchant,
} from "./categories";
import OllamaSetup from "./OllamaSetup";
import { unique } from "./setup";
import type { useCategorySuggestions } from "./useCategorySuggestions";

/** With its name after Rename. */
type Offered = Category & { account: string };

const nameOf = ({ account }: Offered) =>
  account.slice(account.indexOf(":") + 1);
const rootOf = (category: Offered) => category.id.split(":")[0];

const BAD_NAME =
  "Start with a capital letter or number, use - instead of spaces, and pick a new name.";

/** Third screen: the categories found in the statements, and the others. */
export default function CategoriesStep(props: {
  /** Without those already opened by the accounts. */
  categories: Offered[];
  /** Accounts already opened. */
  taken: string[];
  /** Merchants by category id, null before the first answer. */
  found: Record<string, Merchant[]> | null;
  choices: Choices;
  merchantCount: number;
  suggestions: ReturnType<typeof useCategorySuggestions>;
  onChange: (change: (old: Choices) => Choices) => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const { categories, found, choices } = props;
  const [renaming, setRenaming] = useState<string | null>(null);
  const [isAdding, setIsAdding] = useState(false);

  const isOn = (category: Offered) =>
    isSelected(category, choices.touched, found);
  const toggle = (id: string, isChecked: boolean) =>
    props.onChange((old) => ({
      ...old,
      touched: { ...old.touched, [id]: isChecked },
    }));

  /** Whether `account` can be the name of the category `id`. */
  const isFree = (account: string, id?: string) =>
    !props.taken.includes(account) &&
    !categories.some((other) => other.id !== id && other.account === account)
      ? invoke<boolean>("valid_account", { name: account })
      : Promise.resolve(false);

  async function rename(category: Offered, name: string) {
    const account = `${rootOf(category)}:${name.trim()}`;
    if (!(await isFree(account, category.id))) return false;
    props.onChange((old) => ({
      ...old,
      names: { ...old.names, [category.id]: account },
      touched: { ...old.touched, [category.id]: true },
    }));
    setRenaming(null);
    return true;
  }

  async function add(account: string, description: string) {
    // The id of a renamed category isn't free either.
    const isKnown = [...CATALOGUE, ...choices.own].some(
      ({ id }) => id === account,
    );
    if (isKnown || !(await isFree(account))) return false;
    props.onChange((old) => ({
      ...old,
      // Instead of a copy, when Enter is pressed twice.
      own: [
        ...old.own.filter(({ id }) => id !== account),
        { id: account, description, isCommon: false },
      ],
      touched: { ...old.touched, [account]: true },
    }));
    setIsAdding(false);
    return true;
  }

  const isListed = (category: Offered) =>
    isSuggested(category, found) ||
    choices.own.some(({ id }) => id === category.id);
  const others = (root: string) =>
    categories.filter(
      (category) => !isListed(category) && rootOf(category) === root,
    );
  const listed = categories.filter(isListed);
  const taken = unique(props.taken).filter((account) =>
    /^(Expenses|Income):/.test(account),
  );

  const renameBox = (category: Offered) => (
    <RenameBox
      name={nameOf(category)}
      onSave={(name) => rename(category, name)}
      onCancel={() => setRenaming(null)}
    />
  );
  const renameButton = (category: Offered, look: string) => (
    <Button
      size="sm"
      variant={look}
      className={look === "link" ? "p-0" : undefined}
      aria-label={`Rename ${nameOf(category)}`}
      onClick={() => setRenaming(category.id)}
    >
      Rename
    </Button>
  );

  return (
    <>
      <h1 className="h4">Choose your categories</h1>
      <Situation
        suggestions={props.suggestions}
        merchantCount={props.merchantCount}
        hasFound={!!found}
      />
      {listed.length > 0 && (
        <h2 className="h6 mt-4">
          {found ? "Found in your statements" : "Common"}
        </h2>
      )}
      <ListGroup>
        {listed.map((category) => {
          const { id, description } = category;
          const merchants = found?.[id] ?? [];
          const count = merchants.reduce((sum, { count }) => sum + count, 0);
          return (
            <ListGroup.Item key={id} className="d-flex gap-3 align-items-start">
              {renaming === id ? (
                renameBox(category)
              ) : (
                <>
                  <Form.Check
                    id={`category-${id}`}
                    className="mb-0 me-auto text-break"
                    checked={isOn(category)}
                    onChange={(e) => toggle(id, e.target.checked)}
                    label={
                      <>
                        {nameOf(category)}
                        {rootOf(category) === "Income" && (
                          <span className="text-body-secondary"> (income)</span>
                        )}{" "}
                        <span className="small text-body-secondary">
                          {description}
                        </span>
                        {count > 0 && (
                          <span className="d-block small text-body-secondary">
                            {count} transaction{count > 1 && "s"}:{" "}
                            {merchants
                              .slice(0, 3)
                              .map(({ name }) => name)
                              .join(", ")}
                          </span>
                        )}
                      </>
                    }
                  />
                  {isOn(category) && renameButton(category, "link")}
                </>
              )}
            </ListGroup.Item>
          );
        })}
      </ListGroup>
      {[
        { title: "Other expenses", root: "Expenses" },
        { title: "Other income", root: "Income" },
      ].map(
        ({ title, root }) =>
          others(root).length > 0 && (
            <section key={root}>
              <h2 className="h6 mt-4">{title}</h2>
              <div className="d-flex flex-wrap gap-2">
                {others(root).map((category) =>
                  renaming === category.id ? (
                    <div key={category.id}>{renameBox(category)}</div>
                  ) : (
                    <ButtonGroup key={category.id} size="sm">
                      <Button
                        variant={
                          isOn(category) ? "primary" : "outline-secondary"
                        }
                        aria-pressed={isOn(category)}
                        title={category.description}
                        onClick={() => toggle(category.id, !isOn(category))}
                      >
                        {nameOf(category)}
                      </Button>
                      {isOn(category) &&
                        renameButton(category, "outline-primary")}
                    </ButtonGroup>
                  ),
                )}
              </div>
            </section>
          ),
      )}
      {isAdding ? (
        <NewCategory onAdd={add} onCancel={() => setIsAdding(false)} />
      ) : (
        <Button
          size="sm"
          variant="outline-primary"
          className="mt-3"
          onClick={() => setIsAdding(true)}
        >
          Add your own category
        </Button>
      )}
      {taken.length > 0 && (
        <p className="small text-body-secondary mt-3 mb-0 text-break">
          Already added with your accounts: {taken.join(", ")}.
        </p>
      )}
      <div className="d-flex gap-2 mt-4">
        <Button variant="secondary" onClick={props.onBack}>
          Back
        </Button>
        <Button onClick={props.onNext}>Next: create the project</Button>
      </div>
    </>
  );
}

/** Where the selection comes from, and how far the model is. */
function Situation(props: {
  suggestions: ReturnType<typeof useCategorySuggestions>;
  merchantCount: number;
  hasFound: boolean;
}) {
  const { suggestions, merchantCount, hasFound } = props;
  const { status, failure, answeredCount, download } = suggestions;
  const common = !hasFound && "A few common ones are selected. ";
  if (!merchantCount)
    return (
      <p className="text-body-secondary">{common}Change anything you like.</p>
    );
  if (answeredCount === merchantCount)
    return (
      <p className="text-body-secondary">
        The selected ones come from your statements, sorted by AI on your
        computer. Change anything you like.
      </p>
    );
  if (download.isRunning || (status && status !== "ready"))
    return (
      <>
        <p className="text-body-secondary mb-2">
          {common}Ollama runs AI on your computer, to suggest categories from
          your statements.
        </p>
        <OllamaSetup
          status={status}
          download={download}
          check={suggestions.check}
        />
      </>
    );
  if (failure)
    return (
      <p className="text-danger">
        {failure}{" "}
        <Button size="sm" variant="outline-primary" onClick={suggestions.retry}>
          Retry
        </Button>
      </p>
    );
  return (
    <>
      <p className="text-body-secondary mb-1">
        Reading your statements: {answeredCount} of {merchantCount} merchants.
        You don't have to wait, and what you change stays that way.
      </p>
      <ProgressBar
        aria-label="Merchants read"
        style={{ height: ".4rem" }}
        now={(answeredCount / merchantCount) * 100}
      />
    </>
  );
}

function RenameBox(props: {
  name: string;
  /** False when the name is refused. */
  onSave: (name: string) => Promise<boolean>;
  onCancel: () => void;
}) {
  const [name, setName] = useState(props.name);
  const [isRefused, setIsRefused] = useState(false);
  return (
    <Form
      style={{ maxWidth: "24rem" }}
      onSubmit={async (e) => {
        e.preventDefault();
        setIsRefused(!(await props.onSave(name)));
      }}
    >
      <InputGroup size="sm" hasValidation>
        <Form.Control
          autoFocus
          onFocus={(e) => e.target.select()}
          aria-label={`New name for ${props.name}`}
          value={name}
          isInvalid={isRefused}
          onChange={(e) => setName(e.target.value)}
        />
        <Button type="submit">Save</Button>
        <Button variant="outline-secondary" onClick={props.onCancel}>
          Cancel
        </Button>
        <Form.Control.Feedback type="invalid">{BAD_NAME}</Form.Control.Feedback>
      </InputGroup>
    </Form>
  );
}

function NewCategory(props: {
  /** False when the name is refused. */
  onAdd: (account: string, description: string) => Promise<boolean>;
  onCancel: () => void;
}) {
  const [root, setRoot] = useState("Expenses");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [isRefused, setIsRefused] = useState(false);
  return (
    <Card className="mt-3">
      <Card.Body>
        <Form
          onSubmit={async (e) => {
            e.preventDefault();
            setIsRefused(
              !(await props.onAdd(
                `${root}:${name.trim()}`,
                description.trim(),
              )),
            );
          }}
        >
          <div className="row g-2">
            <Form.Group className="col-sm-3" controlId="new-category-type">
              <Form.Label>Type</Form.Label>
              <Form.Select
                size="sm"
                value={root}
                onChange={(e) => setRoot(e.target.value)}
              >
                <option>Expenses</option>
                <option>Income</option>
              </Form.Select>
            </Form.Group>
            <Form.Group className="col-sm-4" controlId="new-category-name">
              <Form.Label>Name</Form.Label>
              <Form.Control
                size="sm"
                autoFocus
                value={name}
                isInvalid={isRefused}
                onChange={(e) => setName(e.target.value)}
              />
              <Form.Control.Feedback type="invalid">
                {BAD_NAME}
              </Form.Control.Feedback>
            </Form.Group>
            <Form.Group
              className="col-sm-5"
              controlId="new-category-description"
            >
              <Form.Label>Description, helps the AI</Form.Label>
              <Form.Control
                size="sm"
                value={description}
                onChange={(e) => setDescription(e.target.value)}
              />
            </Form.Group>
          </div>
          <div className="mt-3 d-flex gap-2">
            <Button size="sm" type="submit">
              Add
            </Button>
            <Button
              size="sm"
              variant="outline-secondary"
              onClick={props.onCancel}
            >
              Cancel
            </Button>
          </div>
        </Form>
      </Card.Body>
    </Card>
  );
}
