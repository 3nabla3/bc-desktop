import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Dropdown from "react-bootstrap/Dropdown";
import Navbar from "react-bootstrap/Navbar";
import SplitButton from "react-bootstrap/SplitButton";
import Table from "react-bootstrap/Table";
import AccountModal from "./AccountModal";
import CategorizeView from "./CategorizeView";
import ImportView from "./ImportView";
import ReportsCard from "./ReportsCard";
import RulesCard from "./RulesCard";
import SetupFiles from "./SetupFiles";
import type {
  Committed,
  ImportFile,
  Ledger,
  Open,
  Prepared,
  StatementFile,
} from "./types";

type ProjectViewProps = {
  project: string;
  /** Dropped in the setup, if the project was just created. */
  setupFiles: StatementFile[];
  onClose: () => void;
};

/** Keyed, so switching projects closes the old one completely and starts afresh. */
export default function ProjectView(props: ProjectViewProps) {
  return <OpenProject key={props.project} {...props} />;
}

function OpenProject(props: ProjectViewProps) {
  const [ledger, setLedger] = useState<Ledger | null>(null);
  const [error, setError] = useState("");
  // Why the folder or terminal didn't open.
  const [openError, setOpenError] = useState("");
  // The account modal: null when closed, `editing: null` when adding.
  const [modal, setModal] = useState<{ editing: Open | null } | null>(null);
  // Set while the categorize page is shown instead of the dashboard.
  const [importing, setImporting] = useState<Prepared | null>(null);
  const [notes, setNotes] = useState<string[]>([]);
  // Those still to import.
  const [setupFiles, setSetupFiles] = useState(props.setupFiles);
  // What the Import card starts with. A new `key` starts it again.
  const [importStart, setImportStart] = useState<{
    key: number;
    month: string;
    paths: string[];
  } | null>(null);
  // How many times a rule was removed here.
  const [removedRules, setRemovedRules] = useState(0);
  const importCard = useRef<HTMLDivElement>(null);

  const projectClosed = useRef(false);
  // Goes up on each load and each new ledger, so a slow load can't replace a newer ledger.
  const ledgerVersion = useRef(0);

  function showLedger(newLedger: Ledger) {
    ledgerVersion.current += 1;
    setLedger(newLedger);
    setError("");
  }

  useEffect(() => {
    projectClosed.current = false;
    return () => {
      projectClosed.current = true;
      invoke("close_fava").catch((e) =>
        console.warn("Closing Fava failed:", e),
      );
    };
  }, []);

  // Loads again on focus, to pick up edits made in Fava or a text editor.
  useEffect(() => {
    function loadLedger() {
      ledgerVersion.current += 1;
      const version = ledgerVersion.current;
      const isLatest = () => version === ledgerVersion.current;
      invoke<Ledger>("load_ledger", { project: props.project }).then(
        (loaded) => {
          if (isLatest()) showLedger(loaded);
        },
        (e) => {
          if (isLatest()) setError(String(e));
        },
      );
    }
    loadLedger();
    const unlisten = getCurrentWindow().onFocusChanged(
      ({ payload: focused }) => {
        if (focused) loadLedger();
      },
    );
    return () => {
      unlisten.then((f) => f());
    };
  }, [props.project]);

  function startImport(month: string, paths: string[]) {
    setImportStart((old) => ({ key: (old?.key ?? 0) + 1, month, paths }));
    importCard.current?.scrollIntoView();
  }

  function committed(c: Committed, files: ImportFile[]) {
    setImporting(null);
    setImportStart(null);
    const imported = new Set(files.map((file) => file.path));
    const months = setupFiles
      .filter((file) => file.months.length === 1 && imported.has(file.path))
      .map((file) => file.months[0]);
    setSetupFiles(
      setupFiles.filter(
        (file) => file.months.length > 1 || !months.includes(file.months[0]),
      ),
    );
    showLedger(c.ledger);
    setNotes(c.notes);
  }

  function reportOpening(opening: Promise<void>) {
    opening.then(
      () => setOpenError(""),
      (e) => setOpenError(String(e)),
    );
  }

  const title = ledger?.title ?? "Untitled ledger";

  // Only hidden while importing: the key keeps it mounted, with its progress and error.
  const reportsCard = (
    <div key="reports" hidden={!!importing}>
      <ReportsCard
        project={props.project}
        title={title}
        isProjectClosed={() => projectClosed.current}
      />
    </div>
  );

  if (importing)
    return (
      <>
        <CategorizeView
          project={props.project}
          prepared={importing}
          opens={ledger?.opens ?? []}
          onDone={(c) => committed(c, importing.files)}
          onCancel={() => setImporting(null)}
        />
        {reportsCard}
      </>
    );

  return (
    <>
      <Navbar className="mb-4 border-bottom">
        <Navbar.Brand>{title}</Navbar.Brand>
        <SplitButton
          id="open-project-folder"
          title="Open folder"
          toggleLabel="More ways to open the folder"
          variant="outline-secondary"
          size="sm"
          align="end"
          className="ms-auto me-2"
          onClick={() => reportOpening(revealItemInDir(props.project))}
        >
          <Dropdown.Item
            as="button"
            onClick={() =>
              reportOpening(
                invoke<void>("open_terminal", { project: props.project }),
              )
            }
          >
            Open terminal
          </Dropdown.Item>
        </SplitButton>
        <Button variant="outline-secondary" size="sm" onClick={props.onClose}>
          Close project
        </Button>
      </Navbar>
      {error && <Alert variant="danger">{error}</Alert>}
      {openError && <Alert variant="danger">{openError}</Alert>}
      {!!ledger?.errors.length && (
        <Alert variant="danger">
          <ul className="mb-0">
            {ledger.errors.map((e, i) => (
              <li key={i}>{e}</li>
            ))}
          </ul>
        </Alert>
      )}
      {notes.length > 0 && (
        <Alert variant="success" dismissible onClose={() => setNotes([])}>
          <ul className="mb-0">
            {notes.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
        </Alert>
      )}

      <SetupFiles
        files={setupFiles}
        isFirst={setupFiles.length === props.setupFiles.length}
        onImport={startImport}
        onDismiss={() => setSetupFiles([])}
      />

      {reportsCard}

      <Card className="mb-4">
        <Card.Header className="d-flex align-items-center">
          Accounts
          <Button
            size="sm"
            className="ms-auto"
            onClick={() => setModal({ editing: null })}
          >
            Add account
          </Button>
        </Card.Header>
        <Table size="sm" hover className="mb-0">
          <thead>
            <tr>
              <th>Account</th>
              <th>Currency</th>
              <th>Opened</th>
              <th>Importer</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {ledger?.opens.map((o) => (
              <tr key={o.account}>
                <td>{o.account}</td>
                <td>{o.currencies.join(", ")}</td>
                <td>{o.date}</td>
                <td>{o.meta.importer ?? ""}</td>
                <td className="text-end">
                  <Button
                    size="sm"
                    variant="link"
                    className="py-0"
                    onClick={() => setModal({ editing: o })}
                  >
                    Edit
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </Table>
      </Card>

      <RulesCard
        project={props.project}
        ledger={ledger}
        onRemoved={() => setRemovedRules((count) => count + 1)}
      />

      <div ref={importCard}>
        <ImportView
          key={importStart?.key}
          project={props.project}
          ledger={ledger}
          removedRules={removedRules}
          start={importStart}
          onImport={setImporting}
          onCommitted={committed}
        />
      </div>

      {modal && (
        <AccountModal
          project={props.project}
          editing={modal.editing}
          opens={ledger?.opens ?? []}
          onAccountAdded={showLedger}
          onClose={() => setModal(null)}
          onSaved={(l) => {
            showLedger(l);
            setModal(null);
          }}
        />
      )}
    </>
  );
}
