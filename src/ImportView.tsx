import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";

type Amount = { number: string; currency: string };
type Posting = { account: string; amount: Amount | null; cost: Amount | null; price: Amount | null };
type Txn = {
  date: string;
  flag: string;
  payee: string | null;
  narration: string;
  meta: Record<string, string>;
  postings: Posting[];
};
type ImportFile = {
  path: string;
  account: string;
  importer: string;
  txns: Txn[];
  duplicates: number;
  balances: { date: string; account: string; amount: Amount }[];
  latest: string;
};
type Prepared = { files: ImportFile[]; unrecognized: string[]; errors: string[]; accounts: string[] };
type Committed = { errors: string[]; notes: string[] };

const fmt = (a: Amount | null) => (a ? `${a.number} ${a.currency}` : "");

export default function ImportView(props: { project: string }) {
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  // Chosen counter-account per single-posting row, keyed "file:row".
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [result, setResult] = useState<Committed | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type !== "drop") return;
      setError("");
      setResult(null);
      setChoices({});
      invoke<Prepared>("prepare_import", { project: props.project, paths: e.payload.paths })
        .then(setPrepared)
        .catch((err) => setError(String(err)));
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [props.project]);

  async function commit() {
    if (!prepared) return;
    const files = prepared.files.map((f, fi) => ({
      ...f,
      txns: f.txns.map((t, ti) => {
        const acc = choices[`${fi}:${ti}`];
        return t.postings.length === 1 && acc
          ? { ...t, postings: [...t.postings, { account: acc, amount: null, cost: null, price: null }] }
          : t;
      }),
    }));
    try {
      setResult(await invoke<Committed>("commit_import", { project: props.project, files }));
      setPrepared(null);
    } catch (err) {
      setError(String(err));
    }
  }

  return (
    <div>
      <h2>Import</h2>
      <p>Drop CSV files onto the window.</p>
      {error && <p role="alert">{error}</p>}
      {result && (
        <div>
          <h3>Committed</h3>
          <ul>
            {result.notes.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
          {result.errors.length > 0 && (
            <>
              <h4>Ledger errors</h4>
              <ul>
                {result.errors.map((e) => (
                  <li key={e}>{e}</li>
                ))}
              </ul>
            </>
          )}
        </div>
      )}
      {prepared && (
        <div>
          {prepared.unrecognized.length > 0 && (
            <>
              <h3>Unrecognized (skipped)</h3>
              <ul>
                {prepared.unrecognized.map((p) => (
                  <li key={p}>{p}</li>
                ))}
              </ul>
            </>
          )}
          {prepared.errors.length > 0 && (
            <>
              <h3>Errors</h3>
              <ul>
                {prepared.errors.map((e) => (
                  <li key={e}>{e}</li>
                ))}
              </ul>
            </>
          )}
          {prepared.files.map((f, fi) => (
            <div key={f.path}>
              <h3>
                {f.path} → {f.account} ({f.importer})
              </h3>
              <p>
                {f.txns.length} new, {f.duplicates} duplicates hidden
                {f.balances.map((b) => `; balance ${b.date} ${fmt(b.amount)}`).join("")}
              </p>
              <table>
                <thead>
                  <tr>
                    <th>Date</th>
                    <th>Payee / narration</th>
                    <th>Amount</th>
                    <th>Account</th>
                  </tr>
                </thead>
                <tbody>
                  {f.txns.map((t, ti) => (
                    <tr key={ti}>
                      <td>{t.date}</td>
                      <td>{[t.payee, t.narration].filter(Boolean).join(" / ")}</td>
                      <td>{fmt(t.postings[0]?.amount ?? null)}</td>
                      <td>
                        {t.postings.length === 1 ? (
                          <select
                            aria-label="Account"
                            value={choices[`${fi}:${ti}`] ?? ""}
                            onChange={(e) => setChoices({ ...choices, [`${fi}:${ti}`]: e.target.value })}
                          >
                            <option value="">(uncategorized)</option>
                            {prepared.accounts
                              .filter((a) => a !== f.account)
                              .map((a) => (
                                <option key={a}>{a}</option>
                              ))}
                          </select>
                        ) : (
                          t.postings
                            .slice(1)
                            .map((p) => `${p.account} ${fmt(p.amount)}`.trim())
                            .join(", ")
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ))}
          {prepared.files.length > 0 && <button onClick={commit}>Commit</button>}
        </div>
      )}
    </div>
  );
}
