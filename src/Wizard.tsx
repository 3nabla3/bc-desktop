import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import CloseButton from "react-bootstrap/CloseButton";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";
import Stack from "react-bootstrap/Stack";
import Table from "react-bootstrap/Table";
import RootSelect from "./RootSelect";

type Row = {
  type: string;
  account: string;
  currency: string;
  importer: string;
  meta: Record<string, string>;
};
type Category = {
  type: string;
  account: string;
  description: string;
  checked: boolean;
};

const DEFAULT_CATEGORIES: [string, string, string][] = [
  ["Expenses", "Groceries", "Supermarket and food shopping"],
  ["Expenses", "Restaurants", "Eating out, coffee, delivery"],
  ["Expenses", "Housing", "Rent, mortgage, home maintenance"],
  ["Expenses", "Utilities", "Electricity, water, internet, phone"],
  ["Expenses", "Transportation", "Transit, fuel, car, taxis"],
  ["Expenses", "Health", "Pharmacy, doctor, dentist"],
  ["Expenses", "Entertainment", "Movies, games, subscriptions"],
  ["Expenses", "Shopping", "Clothes and household goods"],
  ["Expenses", "Travel", "Flights, hotels"],
  ["Expenses", "Fees", "Bank fees and interest"],
  ["Income", "Salary", "Pay from employer"],
  ["Income", "Interest", "Bank interest"],
];

export default function Wizard(props: {
  onCreated: (project: string) => void;
  onCancel: () => void;
}) {
  const [parent, setParent] = useState("");
  const [projectFolder, setProjectFolder] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [currency, setCurrency] = useState("CAD");
  const [startDate, setStartDate] = useState(
    `${new Date().getFullYear()}-01-01`,
  );
  const [others, setOthers] = useState("");
  const [rows, setRows] = useState<Row[]>([]);
  const [categories, setCategories] = useState<Category[]>(
    DEFAULT_CATEGORIES.map(([type, account, description]) => ({
      type,
      account,
      description,
      checked: true,
    })),
  );
  const [importers, setImporters] = useState<[string, string[]][]>([]);
  const [error, setError] = useState("");

  useEffect(() => {
    invoke<[string, string[]][]>("importer_fields").then(setImporters);
  }, []);

  useEffect(() => {
    let current = true;
    if (parent)
      invoke<string | null>("project_folder", { parent, title }).then(
        (path) => current && setProjectFolder(path),
      );
    return () => {
      current = false;
    };
  }, [parent, title]);

  const fieldsOf = (importer: string) =>
    importers.find(([n]) => n === importer)?.[1] ?? [];
  const setRow = (i: number, r: Partial<Row>) =>
    setRows(rows.map((x, j) => (j === i ? { ...x, ...r } : x)));
  const setCat = (i: number, c: Partial<Category>) =>
    setCategories(categories.map((x, j) => (j === i ? { ...x, ...c } : x)));

  async function pickFolder() {
    const dir = await open({ directory: true });
    if (typeof dir === "string") setParent(dir);
  }

  async function create(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    const accounts = rows
      .filter((r) => r.account.trim())
      .map((r) => {
        const meta: Record<string, string> = {};
        if (r.importer) {
          meta.importer = r.importer;
          for (const f of fieldsOf(r.importer))
            if (r.meta[f]) meta[f] = r.meta[f];
        }
        return {
          date: startDate,
          account: `${r.type}:${r.account.trim()}`,
          currencies: r.currency ? [r.currency] : [],
          meta,
        };
      });
    const cats = categories
      .filter((c) => c.checked && c.account.trim())
      .map((c) => ({
        date: startDate,
        account: `${c.type}:${c.account.trim()}`,
        currencies: [],
        meta: c.description ? { description: c.description } : {},
      }));
    try {
      const file = await invoke<string>("create_project", {
        parent,
        title,
        currency,
        startDate,
        currencies: others.split(/[\s,]+/).filter(Boolean),
        accounts,
        categories: cats,
      });
      props.onCreated(file);
    } catch (err) {
      setError(String(err));
    }
  }

  return (
    <Form onSubmit={create}>
      <h2 className="h4 mb-3">New project</h2>

      <Card className="mb-3">
        <Card.Header>1. Parent folder</Card.Header>
        <Card.Body>
          <Button variant="outline-primary" onClick={pickFolder}>
            Choose folder
          </Button>{" "}
          {parent || "(none)"}
          {projectFolder && (
            <Form.Text as="div" className="text-break">
              The project will be created in {projectFolder}
            </Form.Text>
          )}
        </Card.Body>
      </Card>

      <Card className="mb-3">
        <Card.Header>2. Ledger</Card.Header>
        <Card.Body>
          <Form.Group className="mb-3" controlId="wizard-title">
            <Form.Label>Title</Form.Label>
            <Form.Control
              required
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </Form.Group>
          <Form.Group className="mb-3" controlId="wizard-currency">
            <Form.Label>Operating currency</Form.Label>
            <Form.Control
              required
              value={currency}
              onChange={(e) => setCurrency(e.target.value.toUpperCase())}
            />
          </Form.Group>
          <Form.Group controlId="wizard-start">
            <Form.Label>Start date</Form.Label>
            <Form.Control
              type="date"
              required
              value={startDate}
              onChange={(e) => setStartDate(e.target.value)}
            />
          </Form.Group>
        </Card.Body>
      </Card>

      <Card className="mb-3">
        <Card.Header>3. Other currencies</Card.Header>
        <Card.Body>
          <Form.Group controlId="wizard-others">
            <Form.Label>Comma-separated, e.g. USD, EUR</Form.Label>
            <Form.Control
              value={others}
              onChange={(e) => setOthers(e.target.value.toUpperCase())}
            />
          </Form.Group>
        </Card.Body>
      </Card>

      <Card className="mb-3">
        <Card.Header>4. Asset and liability accounts</Card.Header>
        <Card.Body>
          <Table size="sm">
            <thead>
              <tr>
                <th>Account</th>
                <th>Currency</th>
                <th>Importer</th>
                <th>Importer fields</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {rows.map((r, i) => (
                <tr key={i}>
                  <td>
                    <InputGroup size="sm">
                      <RootSelect
                        roots={["Assets", "Liabilities"]}
                        value={r.type}
                        onChange={(type) => setRow(i, { type })}
                      />
                      <Form.Control
                        aria-label="Account name"
                        placeholder="Bank:Chequing"
                        value={r.account}
                        onChange={(e) => setRow(i, { account: e.target.value })}
                      />
                    </InputGroup>
                  </td>
                  <td>
                    <Form.Control
                      size="sm"
                      htmlSize={5}
                      aria-label="Currency"
                      value={r.currency}
                      onChange={(e) =>
                        setRow(i, { currency: e.target.value.toUpperCase() })
                      }
                    />
                  </td>
                  <td>
                    <Form.Select
                      size="sm"
                      aria-label="Importer"
                      value={r.importer}
                      onChange={(e) => setRow(i, { importer: e.target.value })}
                    >
                      <option value="">(none)</option>
                      {importers.map(([n]) => (
                        <option key={n}>{n}</option>
                      ))}
                    </Form.Select>
                  </td>
                  <td>
                    {fieldsOf(r.importer).map((f) => (
                      <Form.Control
                        key={f}
                        size="sm"
                        className="mb-1"
                        aria-label={f}
                        placeholder={f}
                        value={r.meta[f] ?? ""}
                        onChange={(e) =>
                          setRow(i, {
                            meta: { ...r.meta, [f]: e.target.value },
                          })
                        }
                      />
                    ))}
                  </td>
                  <td className="align-middle">
                    <CloseButton
                      aria-label="Remove"
                      onClick={() => setRows(rows.filter((_, j) => j !== i))}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </Table>
          <Button
            variant="outline-primary"
            size="sm"
            onClick={() =>
              setRows([
                ...rows,
                {
                  type: "Assets",
                  account: "",
                  currency,
                  importer: "",
                  meta: {},
                },
              ])
            }
          >
            Add account
          </Button>
        </Card.Body>
      </Card>

      <Card className="mb-3">
        <Card.Header>5. Expense and income categories</Card.Header>
        <Card.Body>
          <Card.Text className="text-body-secondary">
            Equity:Opening-Balances and Expenses:Uncategorized are always
            created.
          </Card.Text>
          <Table size="sm">
            <tbody>
              {categories.map((c, i) => (
                <tr key={i}>
                  <td className="align-middle">
                    <Form.Check
                      aria-label="Include"
                      checked={c.checked}
                      onChange={(e) => setCat(i, { checked: e.target.checked })}
                    />
                  </td>
                  <td>
                    <InputGroup size="sm">
                      <RootSelect
                        roots={["Expenses", "Income"]}
                        value={c.type}
                        onChange={(type) => setCat(i, { type })}
                      />
                      <Form.Control
                        aria-label="Category name"
                        value={c.account}
                        onChange={(e) => setCat(i, { account: e.target.value })}
                      />
                    </InputGroup>
                  </td>
                  <td>
                    <Form.Control
                      size="sm"
                      aria-label="Description"
                      value={c.description}
                      onChange={(e) =>
                        setCat(i, { description: e.target.value })
                      }
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </Table>
          <Button
            variant="outline-primary"
            size="sm"
            onClick={() =>
              setCategories([
                ...categories,
                {
                  type: "Expenses",
                  account: "",
                  description: "",
                  checked: true,
                },
              ])
            }
          >
            Add category
          </Button>
        </Card.Body>
      </Card>

      {error && <Alert variant="danger">{error}</Alert>}
      <Stack direction="horizontal" gap={2}>
        <Button type="submit" disabled={!parent}>
          Create project
        </Button>
        <Button variant="secondary" onClick={props.onCancel}>
          Cancel
        </Button>
      </Stack>
    </Form>
  );
}
