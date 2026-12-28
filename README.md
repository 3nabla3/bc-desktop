# Beanbook

A desktop app for [Beancount](https://beancount.github.io/) ledgers. It creates
projects, imports statements, manages accounts, and opens the ledger's reports in
Fava.

## Importing

Imports are monthly: pick a month and drop its files. Nothing is written until every
account with an importer has its file, or is ticked "No file this month".

- CSV: Scotiabank chequing and Visa, Wise, Wealthsimple
- PDF, in French: ADP Canada pay stubs ("Bulletin de paie") and Desjardins group
  retirement statements ("Votre relevé")

A transfer between two of your accounts, such as a credit card payment, is in both
statements. When the amounts match and the dates are at most 3 days apart, it becomes one
transaction, with the later date in `transfer-date`. Keep that metadata: it is how the
later side is recognized as a duplicate.

The PDFs in `src-tauri/tests/fixtures` hold invented data. To write them again, run
`cargo run --example make_pdf_fixtures` in `src-tauri`.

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

## Checks

```
bun run check
```

It formats the code, then runs clippy, the tests and the frontend build at the same
time. To run one alone:

- `bun run format`: Prettier and cargo fmt (`format:frontend` or `format:rust` for one)
- `bun run format:check`: the same, but only reports, as CI does
- `bun run lint`: clippy, where any warning is an error, as for releases
- `bun run test`: cargo test (not `bun test`, which is Bun's own test runner)
- `bun run test:scripts`: the tests of `scripts`

## Release notes

`CHANGELOG.md` has one `## <version>` section per release, newest first, with plain
`- ` bullets. The section must be in the tagged commit: the release build puts it on
the GitHub release and in the app's update dialog, and fails without it.
`bun run release-notes <version>` prints it.
