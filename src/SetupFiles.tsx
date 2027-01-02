import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import { monthName } from "./months";
import { unique } from "./setup";
import type { StatementFile } from "./types";

/** Offers to import the statements dropped in the setup, one month at a time. */
export default function SetupFiles(props: {
  files: StatementFile[];
  /** Nothing was imported yet. */
  isFirst: boolean;
  onImport: (month: string, paths: string[]) => void;
  onDismiss: () => void;
}) {
  const months = unique(props.files.flatMap((file) => file.months)).sort();
  if (!props.files.length) return null;
  return (
    <Alert variant="primary" dismissible onClose={props.onDismiss}>
      <p className="mb-2">
        {props.isFirst
          ? "Your project is ready. Now import the statements you dropped, oldest month first."
          : "More statements from setup are ready to import."}
      </p>
      <div className="d-flex flex-wrap gap-2">
        {months.map((month, position) => {
          const paths = props.files
            .filter((file) => file.months.includes(month))
            .map((file) => file.path);
          return (
            <Button
              key={month}
              size="sm"
              variant={position ? "outline-primary" : "primary"}
              onClick={() => props.onImport(month, paths)}
            >
              Import {monthName(month)} ({paths.length}{" "}
              {paths.length === 1 ? "file" : "files"})
            </Button>
          );
        })}
      </div>
    </Alert>
  );
}
