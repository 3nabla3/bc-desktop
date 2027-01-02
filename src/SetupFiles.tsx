import Alert from "react-bootstrap/Alert";
import Button from "react-bootstrap/Button";
import { fileName } from "./ImportView";
import { monthName, monthRange } from "./months";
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
  const single = props.files.filter(({ months }) => months.length === 1);
  const wide = props.files.filter(({ months }) => months.length > 1);
  const months = unique(single.map((file) => file.months[0])).sort();
  if (!props.files.length) return null;
  return (
    <Alert variant="primary" dismissible onClose={props.onDismiss}>
      {months.length > 0 && (
        <>
          <p className="mb-2">
            {props.isFirst
              ? "Your project is ready. Now import the statements you dropped, oldest month first."
              : "More statements from setup are ready to import."}
          </p>
          <div className="d-flex flex-wrap gap-2">
            {months.map((month, position) => {
              const paths = single
                .filter((file) => file.months[0] === month)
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
        </>
      )}
      {wide.map((file, position) => (
        <p
          key={file.path}
          className={`small mb-0 text-break ${position || months.length ? "mt-2" : ""}`}
        >
          {fileName(file.path)} covers {monthRange(file.months)}. To import it,
          download one file per month.
        </p>
      ))}
    </Alert>
  );
}
