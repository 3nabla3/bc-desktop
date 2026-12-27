# Tauri + React + Typescript

This template should help get you started developing with Tauri, React and Typescript in Vite.

## Recommended IDE Setup

- [VS Code](https://code.visualstudio.com/) + [Tauri](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer)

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
