# Beanbook

A desktop app for [Beancount](https://beancount.github.io/) ledgers. It creates
projects, imports statements, manages accounts, and opens the ledger's reports in
Fava.

## Setting up a project

"New project" starts from your statements: drop them, check the accounts Beanbook
recognized, choose your categories, then create the project. Each recognized account gets
its importer fields and, when the file has a running balance, its starting balance, written
against `Equity:Opening-Balances` in `accounts.beancount`. Accounts can also be added by
hand, and statements are optional. With no recent projects, the start screen takes the
statements directly: drop them there.

With Ollama (see [Suggested categories](#suggested-categories)), the model sorts the
merchants of your statements into a fixed list of categories, and those it is sure about are
selected. It can't invent a category. Without Ollama, a few common ones are selected.

The project then offers to import the files you dropped, one month at a time.

## Importing

Imports are monthly: pick a month and drop its files. Nothing is written until every
account with an importer has its file, or is ticked "No file this month".

A file can cover several months: each import takes only its month from it, and skips the
files with nothing for that month. You can drop your whole statements folder every month.

- CSV: Scotiabank chequing and Visa, Wise, Wealthsimple
- PDF, in French: ADP Canada pay stubs ("Bulletin de paie") and Desjardins group
  retirement statements ("Votre relevé")

A transfer between two of your accounts, such as a credit card payment, is in both
statements. When the amounts match and the dates are at most 3 days apart, it becomes one
transaction, with the later date in `transfer-date`. Keep that metadata: it is how the
later side is recognized as a duplicate.

### Imported months

The project page shows a calendar of the months you imported:

- Imported: every account with an importer was imported, after the month ended.
- Partly imported: an account is missing, or was imported before the month ended.
- Missed: nothing was imported, but an older month was.
- Not imported: before the first imported month, or not over yet.

Click a month to see the files used for each account, or to import what is missing. The
import doesn't ask again for the accounts already imported.

Each import records its month in the project's `.beanbook` file: for each account, the day
and the names of its files, or that it had none. Only this record counts, so transactions
you add or delete by hand change nothing in the calendar.

Months imported with Beanbook 0.6.3 or older aren't recorded. To record one, drop its
files again and click "Mark as imported": no transactions are written.

### Opening balances

An account's opening balance is right under its `open` in `accounts.beancount`. One in a
journal is read there, and moves only when it changes. To change or remove one, edit the
account. One written in another way than Beanbook's must be changed in its file.

The import compares each closing balance with what the ledger will have on that day:

- First import of an account: start that month with the balance it should have, or import
  the earlier months first. Visa files have no balance, so you type the amount you owed.
- Month older than the ledger: the opening balance moves back to it, once you confirm.
  Import older months from the most recent to the oldest.
- Otherwise, a difference is a warning: months are probably missing.

Accounts used by an import and opened later than its month have their `open` moved back to
the first of that month.

The PDFs in `src-tauri/tests/fixtures` hold invented data. To write them again, run
`cargo run --example make_pdf_fixtures` in `src-tauri`.

## Suggested categories

While you categorize an import, Beanbook can suggest an account for each transaction. It
asks the `tev1:4b` model in your own [Ollama](https://ollama.com/download), 0.35.0 or
later, so transactions stay on your computer. Beanbook offers to download the model
(4.6 GB) if it is missing. Everything else works without Ollama.

The model sees the transaction, the description of its statement's account, the accounts
you can pick with their `description`, and what you picked before for the same payee and
description. Descriptions make better suggestions.

A transaction whose suggestion was ready when you picked keeps it in `category-guess` and
`category-confidence`, to compare with what you picked.

## Rules

While you categorize, tick "Always use this account for …" (or press Alt+A) before you
pick, and the pick becomes a rule. Other rows with exactly the same payee and description,
in this import and the next ones, are filed without asking. The recap marks them "Rule",
and you can open them there to change them.

Rules are saved when you click Import, in the project's `.beanbook` file. The project page
lists them. Removing one there doesn't change transactions already imported.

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
- `bun run test:scripts`: the tests of `scripts` and `src`

## Test builds

`bun run build:dev` builds a `.deb` with a pre-release version: `0.4.3-dev.15` is 15
commits after `v0.4.2`. Don't tag these: pushing a `v*` tag starts a release.

To install a release over a test build of the same version, `apt` needs
`--allow-downgrades`, because Debian sorts `0.4.3-dev.15` after `0.4.3`.

## Release notes

`CHANGELOG.md` has one `## <version>` section per release, newest first, with plain
`- ` bullets. The section must be in the tagged commit: the release build puts it on
the GitHub release and in the app's update dialog, and fails without it.
`bun run release-notes <version>` prints it.
