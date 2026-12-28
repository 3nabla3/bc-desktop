# Beanbook

A desktop app for [Beancount](https://beancount.github.io/) ledgers. It creates
projects, imports bank statements, manages accounts, and opens the ledger's
reports in Fava.

## Bundled uv

The app ships [uv](https://docs.astral.sh/uv/), which installs Fava on first use.
The binary isn't committed, and every cargo build needs it, so run this once
before `cargo build` or `cargo test`:

```
bun install
bun run fetch-uv
```

`bun run tauri dev` and `bun run tauri build` run it for you. It does nothing if
the right version is already there. Only x86_64 Linux and Windows are supported.
