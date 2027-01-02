import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask, open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import CloseButton from "react-bootstrap/CloseButton";
import ListGroup from "react-bootstrap/ListGroup";
import Stack from "react-bootstrap/Stack";
import icon from "../src-tauri/icons/icon.svg";
import type { RecentProject } from "./types";
import { useFileDrop } from "./useFileDrop";

type OnNew = (paths: string[], step: "statements" | "accounts") => void;

export default function StartScreen(props: {
  message?: string;
  onOpen: (project: string) => void;
  onNew: OnNew;
}) {
  // Undefined until loaded.
  const [recentProjects, setRecentProjects] = useState<RecentProject[]>();
  const [loadError, setLoadError] = useState("");
  const [removeError, setRemoveError] = useState("");
  const latestLoad = useRef(0);

  async function loadRecentProjects() {
    // Only the latest request counts: replies can arrive out of order.
    const load = ++latestLoad.current;
    try {
      const projects = await invoke<RecentProject[]>("recent_projects");
      if (load !== latestLoad.current) return;
      setRecentProjects(projects);
      setLoadError("");
    } catch (error) {
      if (load === latestLoad.current) setLoadError(String(error));
    }
  }

  useEffect(() => {
    loadRecentProjects();
    // A drive may have been plugged back in while the window was in the background.
    window.addEventListener("focus", loadRecentProjects);
    return () => window.removeEventListener("focus", loadRecentProjects);
  }, [props.message]);

  async function pick() {
    const path = await open({
      filters: [{ name: "Beanbook project", extensions: ["beanbook"] }],
    });
    if (path) props.onOpen(path);
  }

  async function remove(project: RecentProject) {
    setRemoveError("");
    try {
      const agreed = await ask(
        `Remove ${project.title} from the recent projects? Its files are kept.`,
        { okLabel: "Remove", cancelLabel: "Cancel" },
      );
      if (!agreed) return;
      await invoke("remove_recent_project", { path: project.path });
      await loadRecentProjects();
    } catch (error) {
      setRemoveError(String(error));
    }
  }

  const hasProjects = !!recentProjects?.length;
  const isFirstRun = recentProjects?.length === 0 && !loadError;

  return (
    <Stack gap={4} className="col-12 col-lg-10 col-xl-8 mx-auto">
      <header className="d-flex flex-wrap align-items-center gap-2">
        <img src={icon} alt="" width={40} height={40} />
        <h1 className="h4 mb-0 me-auto">Beanbook</h1>
        <div className="d-flex flex-wrap gap-2">
          <Button variant="secondary" onClick={pick}>
            Open project
          </Button>
          {(hasProjects || loadError) && (
            <Button onClick={() => props.onNew([], "statements")}>
              New project
            </Button>
          )}
        </div>
      </header>
      {[props.message, loadError, removeError].filter(Boolean).map((error) => (
        <Alert key={error} variant="danger" className="mb-0">
          {error}
        </Alert>
      ))}
      {isFirstRun && <DropArea onNew={props.onNew} />}
      {hasProjects && (
        <section>
          <h2 className="h5">Recent projects</h2>
          <ListGroup>
            {recentProjects.map((project) => (
              <ListGroup.Item
                key={project.path}
                title={project.path}
                className="d-flex align-items-center p-0 pe-3"
              >
                <ListGroup.Item
                  as="button"
                  type="button"
                  action
                  disabled={!project.found}
                  className={`border-0 bg-transparent text-break ${project.found ? "" : "opacity-50"}`}
                  onClick={() => props.onOpen(project.path)}
                >
                  {project.title}
                  {!project.found && <small> (Not found)</small>}
                  <small className="d-block text-body-secondary">
                    {project.folder}
                  </small>
                </ListGroup.Item>
                <CloseButton
                  aria-label={`Remove ${project.title} from recent projects`}
                  onClick={() => remove(project)}
                />
              </ListGroup.Item>
            ))}
          </ListGroup>
        </section>
      )}
    </Stack>
  );
}

/** Starts a project from the dropped statements. */
function DropArea({ onNew }: { onNew: OnNew }) {
  const isOver = useFileDrop((paths) => onNew(paths, "statements"));

  async function pick() {
    const files = await open({ multiple: true });
    if (files) onNew(files, "statements");
  }

  return (
    <section
      className="flex-grow-1 d-flex flex-column align-items-center justify-content-center text-center rounded bg-body-tertiary p-4"
      style={{
        border: `2px dashed var(${isOver ? "--bs-primary-text-emphasis" : "--bs-border-color"})`,
      }}
    >
      <svg
        className="text-primary-emphasis mb-3"
        width="48"
        height="48"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.75"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        <path d="M12 4v11M7 10l5 5 5-5M4 19h16" />
      </svg>
      <h2 className="h3">Drop your bank statements here</h2>
      <p className="text-body-secondary">
        Beanbook finds the accounts in them and sets up a project. CSV and PDF
        files work.
      </p>
      <div className="d-flex flex-wrap justify-content-center gap-2">
        <Button onClick={pick}>Choose files</Button>
        <Button variant="secondary" onClick={() => onNew([], "accounts")}>
          Start without statements
        </Button>
      </div>
    </section>
  );
}
