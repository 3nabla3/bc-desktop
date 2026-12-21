import { open } from "@tauri-apps/plugin-dialog";

export default function StartScreen(props: {
  message?: string;
  onOpen: (project: string) => void;
  onNew: () => void;
}) {
  async function pick() {
    const path = await open({
      filters: [{ name: "bc-desktop project", extensions: ["bc-desktop"] }],
    });
    if (path) props.onOpen(path);
  }
  return (
    <div>
      {props.message && <p>{props.message}</p>}
      <button onClick={props.onNew}>New project</button>
      <button onClick={pick}>Open project</button>
    </div>
  );
}
