import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask, open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import CloseButton from "react-bootstrap/CloseButton";
import ListGroup from "react-bootstrap/ListGroup";
import Stack from "react-bootstrap/Stack";
import type { RecentProject } from "./types";

export default function StartScreen(props: {
  message?: string;
  onOpen: (project: string) => void;
  onNew: () => void;
}) {
  const [recentProjects, setRecentProjects] = useState<RecentProject[]>([]);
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
      filters: [{ name: "bc-desktop project", extensions: ["bc-desktop"] }],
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

  return (
    <Stack gap={2} className="col-md-4 mx-auto mt-5">
      {props.message && <Alert variant="danger">{props.message}</Alert>}
      <Button onClick={props.onNew}>New project</Button>
      <Button variant="secondary" onClick={pick}>
        Open project
      </Button>
      {loadError && <Alert variant="danger">{loadError}</Alert>}
      {removeError && <Alert variant="danger">{removeError}</Alert>}
      {recentProjects.length > 0 && (
        <>
          <h2 className="h5 mt-4 mb-0">Recent projects</h2>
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
        </>
      )}
    </Stack>
  );
}
