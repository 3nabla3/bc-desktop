import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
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
  const [folder, setFolder] = useState("");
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

  const fieldsOf = (importer: string) =>
    importers.find(([n]) => n === importer)?.[1] ?? [];
  const setRow = (i: number, r: Partial<Row>) =>
    setRows(rows.map((x, j) => (j === i ? { ...x, ...r } : x)));
  const setCat = (i: number, c: Partial<Category>) =>
    setCategories(categories.map((x, j) => (j === i ? { ...x, ...c } : x)));

  async function pickFolder() {
    const dir = await open({ directory: true });
    if (typeof dir === "string") setFolder(dir);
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
        folder,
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
    <form onSubmit={create}>
      <h2>New project</h2>

      <h3>1. Folder</h3>
      <p>
        <button type="button" onClick={pickFolder}>
          Choose folder
        </button>{" "}
        {folder || "(none)"}
        <br />
        Must be empty or new.
      </p>

      <h3>2. Ledger</h3>
      <p>
        <label>
          Title{" "}
          <input
            required
            value={title}
            onChange={(e) => setTitle(e.target.value)}
          />
        </label>
        <br />
        <label>
          Operating currency{" "}
          <input
            required
            value={currency}
            onChange={(e) => setCurrency(e.target.value.toUpperCase())}
          />
        </label>
        <br />
        <label>
          Start date{" "}
          <input
            type="date"
            required
            value={startDate}
            onChange={(e) => setStartDate(e.target.value)}
          />
        </label>
      </p>

      <h3>3. Other currencies</h3>
      <p>
        <label>
          Comma-separated, e.g. USD, EUR{" "}
          <input
            value={others}
            onChange={(e) => setOthers(e.target.value.toUpperCase())}
          />
        </label>
      </p>

      <h3>4. Asset and liability accounts</h3>
      <table>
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
                <RootSelect
                  roots={["Assets", "Liabilities"]}
                  value={r.type}
                  onChange={(type) => setRow(i, { type })}
                />
                <input
                  aria-label="Account name"
                  placeholder="Bank:Chequing"
                  value={r.account}
                  onChange={(e) => setRow(i, { account: e.target.value })}
                />
              </td>
              <td>
                <input
                  size={5}
                  value={r.currency}
                  onChange={(e) =>
                    setRow(i, { currency: e.target.value.toUpperCase() })
                  }
                />
              </td>
              <td>
                <select
                  value={r.importer}
                  onChange={(e) => setRow(i, { importer: e.target.value })}
                >
                  <option value="">(none)</option>
                  {importers.map(([n]) => (
                    <option key={n}>{n}</option>
                  ))}
                </select>
              </td>
              <td>
                {fieldsOf(r.importer).map((f) => (
                  <label key={f}>
                    {f}{" "}
                    <input
                      value={r.meta[f] ?? ""}
                      onChange={(e) =>
                        setRow(i, { meta: { ...r.meta, [f]: e.target.value } })
                      }
                    />{" "}
                  </label>
                ))}
              </td>
              <td>
                <button
                  type="button"
                  onClick={() => setRows(rows.filter((_, j) => j !== i))}
                >
                  Remove
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <button
        type="button"
        onClick={() =>
          setRows([
            ...rows,
            { type: "Assets", account: "", currency, importer: "", meta: {} },
          ])
        }
      >
        Add account
      </button>

      <h3>5. Expense and income categories</h3>
      <p>
        Equity:Opening-Balances and Expenses:Uncategorized are always created.
      </p>
      <table>
        <tbody>
          {categories.map((c, i) => (
            <tr key={i}>
              <td>
                <input
                  type="checkbox"
                  checked={c.checked}
                  onChange={(e) => setCat(i, { checked: e.target.checked })}
                />
              </td>
              <td>
                <RootSelect
                  roots={["Expenses", "Income"]}
                  value={c.type}
                  onChange={(type) => setCat(i, { type })}
                />
                <input
                  aria-label="Category name"
                  value={c.account}
                  onChange={(e) => setCat(i, { account: e.target.value })}
                />
              </td>
              <td>
                <input
                  size={40}
                  value={c.description}
                  onChange={(e) => setCat(i, { description: e.target.value })}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <button
        type="button"
        onClick={() =>
          setCategories([
            ...categories,
            { type: "Expenses", account: "", description: "", checked: true },
          ])
        }
      >
        Add category
      </button>

      {error && <p role="alert">{error}</p>}
      <p>
        <button type="submit" disabled={!folder}>
          Create project
        </button>{" "}
        <button type="button" onClick={props.onCancel}>
          Cancel
        </button>
      </p>
    </form>
  );
}
