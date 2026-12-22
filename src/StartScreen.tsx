import { open } from "@tauri-apps/plugin-dialog";
import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import Stack from "react-bootstrap/Stack";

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
    <Stack gap={2} className="col-md-4 mx-auto mt-5">
      {props.message && <Alert variant="danger">{props.message}</Alert>}
      <Button onClick={props.onNew}>New project</Button>
      <Button variant="secondary" onClick={pick}>
        Open project
      </Button>
    </Stack>
  );
}
