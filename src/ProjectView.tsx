import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import ImportView from "./ImportView";
import RootSelect from "./RootSelect";
import type { Ledger, Open } from "./types";

const today = () => new Date().toLocaleDateString("sv"); // YYYY-MM-DD, local time

export default function ProjectView(props: {
  project: string;
  onClose: () => void;
}) {
  const [ledger, setLedger] = useState<Ledger | null>(null);
  const [error, setError] = useState("");
  const [importers, setImporters] = useState<[string, string[]][]>([]);
  const [root, setRoot] = useState("Assets");
  const [account, setAccount] = useState("");
  const [currency, setCurrency] = useState("");
  const [date, setDate] = useState(today());
  const [description, setDescription] = useState("");
  const [importer, setImporter] = useState("");
  const [fields, setFields] = useState<Record<string, string>>({});

  useEffect(() => {
    invoke<Ledger>("load_ledger", { project: props.project }).then(
      setLedger,
      (e) => setError(String(e)),
    );
    invoke<[string, string[]][]>("importer_fields").then(setImporters);
  }, [props.project]);

  const importerFields = importers.find(([n]) => n === importer)?.[1] ?? [];

  async function addAccount(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    const meta: Record<string, string> = {};
    if (description.trim()) meta.description = description.trim();
    if (importer) {
      meta.importer = importer;
      for (const f of importerFields)
        if (fields[f]?.trim()) meta[f] = fields[f].trim();
    }
    const open: Open = {
      date,
      account: `${root}:${account.trim()}`,
      currencies: currency.trim() ? [currency.trim()] : [],
      meta,
    };
    try {
      setLedger(
        await invoke<Ledger>("add_account", { project: props.project, open }),
      );
      setAccount("");
      setDescription("");
      setImporter("");
      setFields({});
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <div>
      <button onClick={props.onClose}>Close project</button>
      <h1>{ledger?.title ?? "Untitled ledger"}</h1>
      {error && <p role="alert">{error}</p>}
      {!!ledger?.errors.length && (
        <ul role="alert">
          {ledger.errors.map((e, i) => (
            <li key={i}>{e}</li>
          ))}
        </ul>
      )}

      <h2>Accounts</h2>
      <table>
        <thead>
          <tr>
            <th>Account</th>
            <th>Currency</th>
            <th>Opened</th>
            <th>Importer</th>
          </tr>
        </thead>
        <tbody>
          {ledger?.opens.map((o) => (
            <tr key={o.account}>
              <td>{o.account}</td>
              <td>{o.currencies.join(", ")}</td>
              <td>{o.date}</td>
              <td>{o.meta.importer ?? ""}</td>
            </tr>
          ))}
        </tbody>
      </table>

      <h2>Add account</h2>
      <form onSubmit={addAccount}>
        <label>
          Name{" "}
          <RootSelect
            roots={["Assets", "Liabilities", "Equity", "Income", "Expenses"]}
            value={root}
            onChange={setRoot}
          />
          <input
            required
            aria-label="Account name"
            placeholder="Bank:Chequing"
            value={account}
            onChange={(e) => setAccount(e.target.value)}
          />
        </label>
        <label>
          Currency{" "}
          <input
            placeholder="CAD"
            value={currency}
            onChange={(e) => setCurrency(e.target.value.toUpperCase())}
          />
        </label>
        <label>
          Date{" "}
          <input
            type="date"
            required
            value={date}
            onChange={(e) => setDate(e.target.value)}
          />
        </label>
        <label>
          Description{" "}
          <input
            value={description}
            onChange={(e) => setDescription(e.target.value)}
          />
        </label>
        <label>
          Importer{" "}
          <select
            value={importer}
            onChange={(e) => setImporter(e.target.value)}
          >
            <option value="">(none)</option>
            {importers.map(([n]) => (
              <option key={n}>{n}</option>
            ))}
          </select>
        </label>
        {importerFields.map((f) => (
          <label key={f}>
            {f}{" "}
            <input
              value={fields[f] ?? ""}
              onChange={(e) => setFields({ ...fields, [f]: e.target.value })}
            />
          </label>
        ))}
        <button type="submit">Add account</button>
      </form>

      <ImportView project={props.project} />
    </div>
  );
}
