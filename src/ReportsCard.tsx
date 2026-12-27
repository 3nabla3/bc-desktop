import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Card from "react-bootstrap/Card";
import Spinner from "react-bootstrap/Spinner";

// Clicks run one after the other, even across projects: downloads never overlap, and
// closing the Fava of a former project can't close the one opened after it.
let previousRun = Promise.resolve();

/** Opens the ledger in Fava, after downloading it on first use. */
export default function ReportsCard(props: {
  project: string;
  title: string;
  isProjectClosed: () => boolean;
}) {
  // Null when idle, empty while asking about the download.
  const [progress, setProgress] = useState<string | null>(null);
  const [error, setError] = useState("");

  async function openFava() {
    if (props.isProjectClosed()) return;
    if (!(await invoke<boolean>("fava_installed"))) {
      setProgress("");
      const agreed = await ask(
        "Fava isn't installed yet. Download it now? It needs an internet connection and about 175 MB of disk space.",
        { okLabel: "Download", cancelLabel: "Cancel" },
      );
      if (!agreed || props.isProjectClosed()) return;
      setProgress("Downloading Fava…");
      await invoke("install_fava");
      if (props.isProjectClosed()) return;
      setProgress("Starting Fava…");
    }
    await invoke("open_fava", { project: props.project, title: props.title });
    // Closed while Fava was starting: the close came too early to stop it.
    if (props.isProjectClosed()) await invoke("close_fava");
  }

  function start() {
    setError("");
    setProgress("Starting Fava…");
    previousRun = previousRun
      .then(openFava)
      .catch((e) => setError(String(e)))
      .finally(() => setProgress(null));
  }

  return (
    <Card className="mb-4">
      <Card.Header>Reports</Card.Header>
      <Card.Body>
        <Card.Text>
          Charts, reports and queries for this ledger, in Fava.
        </Card.Text>
        {error && (
          <Alert variant="danger" style={{ whiteSpace: "pre-wrap" }}>
            {error}
          </Alert>
        )}
        <Button onClick={start} disabled={progress !== null}>
          {progress ? (
            <>
              <Spinner size="sm" /> {progress}
            </>
          ) : (
            "Open Fava"
          )}
        </Button>
      </Card.Body>
    </Card>
  );
}
