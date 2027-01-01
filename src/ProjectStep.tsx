import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Form from "react-bootstrap/Form";
import InputGroup from "react-bootstrap/InputGroup";

export type ProjectDetails = {
  title: string;
  /** The folder the project's own folder goes in. */
  parent: string;
  currency: string;
  startDate: string;
};

/** Last screen: where the project goes. */
export default function ProjectStep(props: {
  project: ProjectDetails;
  /** The date of the oldest transaction, if any: accounts must be open by then. */
  oldest: string | undefined;
  onChange: (change: Partial<ProjectDetails>) => void;
  onBack: () => void;
  onCancel: () => void;
  onCreate: () => Promise<void>;
}) {
  const { onChange } = props;
  const { title, parent, currency, startDate } = props.project;
  const [projectFolder, setProjectFolder] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [isBusy, setIsBusy] = useState(false);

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

  async function pickFolder() {
    const folder = await open({ directory: true });
    if (typeof folder === "string") onChange({ parent: folder });
  }

  async function create(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    setIsBusy(true);
    try {
      await props.onCreate();
    } catch (err) {
      setError(String(err));
      setIsBusy(false);
    }
  }

  return (
    <Form onSubmit={create}>
      <h1 className="h4 mb-3">Create your project</h1>
      <Form.Group className="mb-3" controlId="wizard-title">
        <Form.Label>Name</Form.Label>
        <Form.Control
          required
          value={title}
          onChange={(e) => onChange({ title: e.target.value })}
        />
      </Form.Group>
      <Form.Group className="mb-3" controlId="wizard-folder">
        <Form.Label>Folder</Form.Label>
        <InputGroup>
          <Form.Control readOnly value={parent} />
          <Button variant="outline-primary" onClick={pickFolder}>
            Choose folder
          </Button>
        </InputGroup>
        {projectFolder && (
          <Form.Text as="div" className="text-break">
            The project will be created in {projectFolder}
          </Form.Text>
        )}
      </Form.Group>
      <Form.Group className="mb-3" controlId="wizard-currency">
        <Form.Label>Main currency</Form.Label>
        <Form.Control
          required
          value={currency}
          onChange={(e) => onChange({ currency: e.target.value.toUpperCase() })}
        />
      </Form.Group>
      <Form.Group className="mb-3" controlId="wizard-start">
        <Form.Label>Accounts open on</Form.Label>
        <Form.Control
          type="date"
          required
          max={props.oldest}
          value={startDate}
          onChange={(e) => onChange({ startDate: e.target.value })}
        />
        {props.oldest && (
          <Form.Text>
            Your oldest transaction is on {props.oldest}: accounts can't open
            later.
          </Form.Text>
        )}
      </Form.Group>
      {error && <Alert variant="danger">{error}</Alert>}
      <div className="d-flex gap-2 mt-4">
        <Button variant="secondary" disabled={isBusy} onClick={props.onBack}>
          Back
        </Button>
        <Button variant="secondary" disabled={isBusy} onClick={props.onCancel}>
          Cancel
        </Button>
        <Button type="submit" disabled={!parent || isBusy}>
          Create project
        </Button>
      </div>
    </Form>
  );
}
