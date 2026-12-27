// Downloads the uv binary that Tauri bundles as a resource, for this computer.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";

const version = "0.14.0";

// To upgrade: `archiveSha256` is in the release's `<archive>.sha256` file,
// `binarySha256` is the hash of the uv binary inside that archive.
const targets = {
  "linux-x64": {
    archive: "uv-x86_64-unknown-linux-gnu.tar.gz",
    archiveSha256:
      "5ef099434875a9c9178db4c6d058b829f9b0619aaf9258ee38dec848acc216b9",
    binary: "uv-x86_64-unknown-linux-gnu/uv",
    binarySha256:
      "e930174cfb1365088be3adfe0c11fc34bf7416696210a38d696fc028c9b0d001",
    extension: "",
    tar: "tar",
  },
  "win32-x64": {
    archive: "uv-x86_64-pc-windows-msvc.zip",
    archiveSha256:
      "4599e5fcab7f4eb1c1524c2ead0a95f825971b5d32015cdc22477193b4b7e27f",
    binary: "uv.exe",
    binarySha256:
      "6f6a56ca3972fb9cee588969bb47ae8578c8a19e484eb3cb6bea3aeaca8f4646",
    extension: ".exe",
    // Windows' own tar reads zip files. Git's, often first on the PATH, doesn't.
    tar: `${process.env.SystemRoot}\\System32\\tar.exe`,
  },
};

const sha256 = (content: Uint8Array) =>
  createHash("sha256").update(content).digest("hex");

const fail = (message: string): never => {
  console.error(`fetch-uv: ${message}`);
  process.exit(1);
};

const host = `${process.platform}-${process.arch}`;
const target =
  targets[host as keyof typeof targets] ??
  fail(`no uv for ${host}. Supported: ${Object.keys(targets).join(", ")}.`);

const binariesFolder = join(import.meta.dirname, "../src-tauri/binaries");
const destination = join(binariesFolder, `uv${target.extension}`);

if (
  existsSync(destination) &&
  sha256(readFileSync(destination)) === target.binarySha256
) {
  console.log(`uv ${version} is already there`);
  process.exit(0);
}

const url = `https://github.com/astral-sh/uv/releases/download/${version}/${target.archive}`;
console.log(`Downloading ${url}`);
const response = await fetch(url);
if (!response.ok) fail(`the download failed with HTTP ${response.status}`);
const archive = new Uint8Array(await response.arrayBuffer());
if (sha256(archive) !== target.archiveSha256)
  fail(`${target.archive} has the wrong SHA-256: ${sha256(archive)}`);

// Inside the destination folder, so that the final rename is atomic.
mkdirSync(binariesFolder, { recursive: true });
const temporaryFolder = mkdtempSync(join(binariesFolder, "download-"));
try {
  writeFileSync(join(temporaryFolder, target.archive), archive);
  execFileSync(target.tar, ["-xf", target.archive, target.binary], {
    cwd: temporaryFolder,
    stdio: "inherit",
  });
  const extracted = join(temporaryFolder, target.binary);
  chmodSync(extracted, 0o755);
  renameSync(extracted, destination);
} finally {
  rmSync(temporaryFolder, { recursive: true, force: true });
}
console.log(`Wrote ${destination}`);
