import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import type { Amount, Balance, Txn } from "./types";

type ImportFile = {
  path: string;
  account: string;
  importer: string;
  txns: Txn[];
  duplicates: number;
  needs_account: boolean[];
  balances: Balance[];
  latest: string;
};
type Prepared = {
  files: ImportFile[];
  unrecognized: string[];
  errors: string[];
  accounts: string[];
};
type Committed = { errors: string[]; notes: string[] };

const fmt = (a: Amount | null) => (a ? `${a.number} ${a.currency}` : "");

export default function ImportView(props: { project: string }) {
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  // Chosen counter-account per unbalanced row, keyed "path:row".
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [result, setResult] = useState<Committed | null>(null);
  const [error, setError] = useState("");
  // Files and folders given so far; a ref so the drop listener sees the latest.
  const given = useRef<string[]>([]);

  // Re-prepares old paths first, so dedup leaves the rows already shown unchanged.
  function add(paths: string[]) {
    const fresh = paths.filter((p) => !given.current.includes(p));
    if (!fresh.length) return;
    given.current = [...given.current, ...fresh];
    setError("");
    setResult(null);
    invoke<Prepared>("prepare_import", {
      project: props.project,
      paths: given.current,
    })
      .then(setPrepared)
      .catch((err) => {
        given.current = given.current.filter((p) => !fresh.includes(p));
        setError(String(err));
      });
  }

  function clear() {
    given.current = [];
    setPrepared(null);
    setChoices({});
  }

  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop") add(e.payload.paths);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [props.project]);

  async function pick() {
    const files = await open({ directory: false, multiple: true });
    if (files) add(files);
  }

  async function commit() {
    if (!prepared) return;
    // Clear first: a second click (or a failed retry) must never append twice.
    clear();
    const files = prepared.files.map((f) => ({
      ...f,
      txns: f.txns.map((t, ti) => {
        const acc = choices[`${f.path}:${ti}`];
        return f.needs_account[ti] && acc
          ? {
              ...t,
              postings: [
                ...t.postings,
                { account: acc, amount: null, cost: null, price: null },
              ],
            }
          : t;
      }),
    }));
    try {
      setResult(
        await invoke<Committed>("commit_import", {
          project: props.project,
          files,
        }),
      );
    } catch (err) {
      setError(String(err));
    }
  }

  return (
    <div>
      <h2>Import</h2>
      <p>
        Drop CSV files or folders onto the window, or{" "}
        <button onClick={pick}>Select files</button>
        {prepared && <button onClick={clear}>Clear</button>}
      </p>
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
          {prepared.files.map((f) => (
            <div key={f.path}>
              <h3>
                {f.path} → {f.account} ({f.importer})
              </h3>
              <p>
                {f.txns.length} new, {f.duplicates} duplicates hidden
                {f.balances
                  .map((b) => `; balance ${b.date} ${fmt(b.amount)}`)
                  .join("")}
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
                      <td>
                        {[t.payee, t.narration].filter(Boolean).join(" / ")}
                      </td>
                      <td>{fmt(t.postings[0]?.amount ?? null)}</td>
                      <td>
                        {f.needs_account[ti] ? (
                          <select
                            aria-label="Account"
                            value={choices[`${f.path}:${ti}`] ?? ""}
                            onChange={(e) =>
                              setChoices({
                                ...choices,
                                [`${f.path}:${ti}`]: e.target.value,
                              })
                            }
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
          {prepared.files.length > 0 && (
            <button onClick={commit}>Commit</button>
          )}
        </div>
      )}
    </div>
  );
}
