// Builds a .deb to test, versioned as a pre-release of the next patch: 15 commits after
// v0.4.2 is 0.4.3-dev.15. Nothing is stored: Cargo.toml keeps the released version.
import { $ } from "bun";

/** From `git describe --long`, such as v0.4.2-15-gf21537f. */
export function devVersion(described: string): string {
  const match = /^v(\d+\.\d+)\.(\d+)-(\d+)-g[0-9a-f]+$/.exec(described.trim());
  if (!match) throw new Error(`build-dev: cannot read "${described}"`);
  const [, minor, patch, commits] = match;
  return `${minor}.${Number(patch) + 1}-dev.${commits}`;
}

if (import.meta.main) {
  const version = devVersion(
    await $`git describe --tags --long --match ${"v*"}`.text(),
  );
  // Updater artifacts need the release signing key.
  const config = JSON.stringify({
    version,
    bundle: { createUpdaterArtifacts: false },
  });
  await $`bun run tauri build --bundles deb --config ${config}`;
}
