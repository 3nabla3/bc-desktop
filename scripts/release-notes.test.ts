import { expect, test } from "bun:test";
import { releaseNotes } from "./release-notes";

const changelog = `# Changelog

## 10.5.0

- Ten

## 0.6.0

## 0.5.0-beta

- Beta

## 0.5.0

- Import statements
- Match pay stubs

## 0.4.0

- Last
`;

test("prints the bullets of a section, without its heading", () => {
  expect(releaseNotes(changelog, "0.5.0")).toBe(
    "- Import statements\n- Match pay stubs",
  );
});

test("reads the last section", () => {
  expect(releaseNotes(changelog, "0.4.0")).toBe("- Last");
});

test("finds nothing for a missing, empty or only similar version", () => {
  expect(releaseNotes(changelog, "0.3.0")).toBe("");
  expect(releaseNotes(changelog, "0.6.0")).toBe("");
  expect(releaseNotes(changelog, "5.0")).toBe("");
  expect(releaseNotes(changelog, "0.5")).toBe("");
});

test("accepts CRLF and prints LF", () => {
  expect(releaseNotes(changelog.replaceAll("\n", "\r\n"), "0.5.0")).toBe(
    "- Import statements\n- Match pay stubs",
  );
});
