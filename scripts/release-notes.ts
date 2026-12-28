// Prints the notes of one version from CHANGELOG.md, for the GitHub release and
// the app's update dialog.
import { readFileSync } from "node:fs";
import { join } from "node:path";

export const releaseNotes = (changelog: string, version: string): string =>
  changelog
    .replaceAll("\r\n", "\n")
    .split(/^## /m)
    .map((section) => section.split("\n"))
    .find(([heading]) => heading.trim() === version)
    ?.slice(1)
    .join("\n")
    .trim() ?? "";

if (import.meta.main) {
  const version = process.argv[2] ?? "";
  const notes = releaseNotes(
    readFileSync(join(import.meta.dirname, "../CHANGELOG.md"), "utf8"),
    version,
  );
  if (!notes) {
    console.error(
      `release-notes: CHANGELOG.md has no notes for version "${version}"`,
    );
    process.exit(1);
  }
  console.log(notes);
}
