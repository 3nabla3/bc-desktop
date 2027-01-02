import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ask } from "@tauri-apps/plugin-dialog";
import StartScreen from "./StartScreen";
import Wizard from "./Wizard";
import ProjectView from "./ProjectView";
import Container from "react-bootstrap/Container";
import type { StatementFile } from "./types";

// Which screen is shown. `project` is the path of the open .beanbook file.
export type Screen =
  | { kind: "start"; message?: string }
  | { kind: "wizard"; paths: string[]; step: "statements" | "accounts" }
  | { kind: "project"; project: string; setupFiles: StatementFile[] };

function App() {
  const [version, setVersion] = useState("");
  const [screen, setScreen] = useState<Screen>({ kind: "start" });

  const screenRef = useRef(screen);
  screenRef.current = screen;

  // Validates and remembers the project; on error, back to the start screen with the message.
  async function openProject(path: string, setupFiles: StatementFile[] = []) {
    try {
      await invoke("open_project", { path });
      setScreen({ kind: "project", project: path, setupFiles });
    } catch (e) {
      setScreen({ kind: "start", message: String(e) });
    }
  }

  async function closeProject() {
    await invoke("close_project");
    setScreen({ kind: "start" });
  }

  useEffect(() => {
    getVersion().then(setVersion);
    invoke<string | null>("startup_project").then(
      (path) => {
        if (path) openProject(path);
      },
      (message) => setScreen({ kind: "start", message: String(message) }),
    );
    // A second launch (e.g. double-clicking another .beanbook file) lands here.
    const unlisten = listen<string>("open-project", async ({ payload }) => {
      const current = screenRef.current;
      const name = (p: string) => p.split(/[\\/]/).pop();
      if (current.kind === "project" && current.project === payload) return;
      if (
        current.kind !== "start" &&
        !(await ask(
          `Close ${current.kind === "project" ? name(current.project) : "the new project wizard"} and open ${name(payload)}?`,
        ))
      )
        return;
      openProject(payload);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  return (
    <div className="d-flex flex-column min-vh-100">
      <Container
        as="main"
        className={`py-4 flex-grow-1 ${screen.kind === "start" ? "d-flex flex-column" : ""}`}
      >
        {screen.kind === "start" && (
          <StartScreen
            message={screen.message}
            onOpen={(path) => openProject(path)}
            onNew={(paths, step) => setScreen({ kind: "wizard", paths, step })}
          />
        )}
        {screen.kind === "wizard" && (
          <Wizard
            paths={screen.paths}
            step={screen.step}
            onCreated={openProject}
            onCancel={() => setScreen({ kind: "start" })}
          />
        )}
        {screen.kind === "project" && (
          <ProjectView
            project={screen.project}
            setupFiles={screen.setupFiles}
            onClose={closeProject}
          />
        )}
      </Container>
      <footer className="mt-auto px-2 pb-2 small text-body-secondary">
        v{version}
      </footer>
    </div>
  );
}

export default App;
