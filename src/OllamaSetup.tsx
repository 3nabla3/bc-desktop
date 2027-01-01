import { openUrl } from "@tauri-apps/plugin-opener";
import Button from "react-bootstrap/Button";
import ProgressBar from "react-bootstrap/ProgressBar";
import { downloadModel, type useModelDownload } from "./modelDownload";
import type { SuggestionStatus } from "./types";

const gigabytes = (bytes: number) => (bytes / 1e9).toFixed(1);

/** What is missing before the model can answer. Nothing once it is ready. */
export default function OllamaSetup(props: {
  status: SuggestionStatus | null;
  download: ReturnType<typeof useModelDownload>;
  check: () => void;
}) {
  const { status, download } = props;
  if (download.isRunning) {
    const { completed, total } = download.progress ?? {
      completed: 0,
      total: 0,
    };
    return (
      <>
        <p className="mb-1">
          Downloading the model
          {total > 0 && `: ${gigabytes(completed)} of ${gigabytes(total)} GB`}
        </p>
        <ProgressBar
          aria-label="Model download"
          now={total > 0 ? (completed / total) * 100 : 0}
        />
      </>
    );
  }
  if (status === "model_missing")
    return (
      <>
        {download.error && <p className="text-danger">{download.error}</p>}
        <Button size="sm" onClick={downloadModel}>
          Download model (4.6 GB)
        </Button>
      </>
    );
  if (status === "ollama_missing")
    return (
      <div>
        Install or start Ollama to get suggestions.{" "}
        <Button
          size="sm"
          variant="link"
          onClick={() => openUrl("https://ollama.com/download")}
        >
          Download Ollama
        </Button>{" "}
        <Button size="sm" variant="outline-primary" onClick={props.check}>
          Check again
        </Button>
      </div>
    );
  return null;
}
