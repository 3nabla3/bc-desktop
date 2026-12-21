import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import StartScreen from "./StartScreen";
import Wizard from "./Wizard";
import ProjectView from "./ProjectView";
import "./App.css";

// Which screen is shown. `project` is the path of the open .bc-desktop file.
export type Screen =
  | { kind: "start"; message?: string }
  | { kind: "wizard" }
  | { kind: "project"; project: string };

function App() {
  const [version, setVersion] = useState("");
  const [screen, setScreen] = useState<Screen>({ kind: "start" });

  useEffect(() => {
    getVersion().then(setVersion);
  }, []);

  return (
    <main className="container">
      {screen.kind === "start" && <StartScreen message={screen.message} onOpen={(project) => setScreen({ kind: "project", project })} onNew={() => setScreen({ kind: "wizard" })} />}
      {screen.kind === "wizard" && <Wizard onCreated={(project) => setScreen({ kind: "project", project })} onCancel={() => setScreen({ kind: "start" })} />}
      {screen.kind === "project" && <ProjectView project={screen.project} onClose={() => setScreen({ kind: "start" })} />}
      <span className="app-version">v{version}</span>
    </main>
  );
}

export default App;
