import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Table from "react-bootstrap/Table";
import type { Ledger, Rule } from "./types";

const title = (rule: Rule) =>
  [rule.payee, rule.description].filter(Boolean).join(" / ");

/** The project's rules, to remove them. Hidden when there are none. */
export default function RulesCard(props: {
  project: string;
  /** Null until loaded. Each new one loads the rules again. */
  ledger: Ledger | null;
  onRemoved: () => void;
}) {
  const [rules, setRules] = useState<Rule[]>([]);
  const [error, setError] = useState("");

  function showRules(newRules: Rule[]) {
    setRules(newRules);
    setError("");
  }

  useEffect(() => {
    if (!props.ledger) return;
    let isLatest = true;
    invoke<Rule[]>("load_rules", { project: props.project }).then(
      (loaded) => {
        if (isLatest) showRules(loaded);
      },
      (e) => {
        if (isLatest) setError(String(e));
      },
    );
    return () => {
      isLatest = false;
    };
  }, [props.project, props.ledger]);

  function remove(rule: Rule) {
    invoke<Rule[]>("remove_rule", { project: props.project, rule }).then(
      (left) => {
        showRules(left);
        props.onRemoved();
      },
      (e) => setError(String(e)),
    );
  }

  if (!rules.length && !error) return null;

  return (
    <Card className="mb-4">
      <Card.Header>Rules</Card.Header>
      {error && (
        <Alert variant="danger" className="m-3">
          {error}
        </Alert>
      )}
      {rules.length > 0 && (
        <Table size="sm" hover className="mb-0">
          <thead>
            <tr>
              <th>Description</th>
              <th>Account</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {rules.map((rule, i) => (
              <tr key={i}>
                <td>{title(rule)}</td>
                <td>{rule.account}</td>
                <td className="text-end">
                  <Button
                    size="sm"
                    variant="link"
                    className="py-0"
                    aria-label={`Remove the rule for ${title(rule)}`}
                    onClick={() => remove(rule)}
                  >
                    Remove
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </Card>
  );
}
