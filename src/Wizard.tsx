import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { documentDir } from "@tauri-apps/api/path";
import AccountsStep from "./AccountsStep";
import {
  CATALOGUE,
  foundIn,
  isSelected,
  merchantsIn,
  NO_CHOICES,
} from "./categories";
import CategoriesStep from "./CategoriesStep";
import ProjectStep, { type ProjectDetails } from "./ProjectStep";
import {
  balanceText,
  type Edit,
  type Edits,
  hasStartingBalance,
  isCurrency,
  isDebt,
  negate,
  parseAmount,
  renameAccount,
  unique,
  withEdits,
} from "./setup";
import StatementsStep from "./StatementsStep";
import type {
  Importer,
  Inspected,
  Open,
  Statement,
  StatementFile,
} from "./types";
import { useCategorySuggestions } from "./useCategorySuggestions";

type Step = "statements" | "accounts" | "categories" | "project";

const NOTHING: Inspected = { statements: [], unrecognized: [], errors: [] };

/** An account whose statements can't be read. `file` is the one that made the user add it. */
export type HandAccount = Statement & { file: string };

/** Creates a project from the user's statements, in four screens. */
export default function Wizard(props: {
  /** Files and folders to read at once. */
  paths: string[];
  /** The first screen shown. */
  step: "statements" | "accounts";
  onCreated: (project: string, setupFiles: StatementFile[]) => void;
  onCancel: () => void;
}) {
  const [step, setStep] = useState<Step>(props.step);
  const [importers, setImporters] = useState<Importer[]>([]);

  const [inspected, setInspected] = useState(NOTHING);
  const [isInspecting, setIsInspecting] = useState(false);
  const [inspectError, setInspectError] = useState("");
  // Every file given so far, and how many times they were read.
  const paths = useRef<string[]>([]);
  const inspection = useRef(0);

  const [byHand, setByHand] = useState<HandAccount[]>([]);
  const handCount = useRef(0);
  const [edits, setEdits] = useState<Edits>({});
  // Created from a field.
  const [created, setCreated] = useState<string[]>([]);
  // Ids of the accounts opened once on the second screen.
  const [seen, setSeen] = useState<string[]>([]);
  const [nameErrors, setNameErrors] = useState<Record<string, string>>({});

  const [choices, setChoices] = useState(NO_CHOICES);

  const [documents, setDocuments] = useState("");
  // Only what the user changed.
  const [details, setDetails] = useState<Partial<ProjectDetails>>({});

  const suggested = useMemo(
    () => [...inspected.statements, ...byHand],
    [inspected, byHand],
  );
  const accounts = useMemo(
    () => withEdits(suggested, edits),
    [suggested, edits],
  );
  const merchants = useMemo(() => merchantsIn(accounts), [accounts]);
  const suggestions = useCategorySuggestions(merchants, step === "project");

  useEffect(() => {
    invoke<Importer[]>("importer_fields").then(setImporters);
    // Not every computer has one.
    documentDir().then(setDocuments, () => {});
    if (props.paths.length) inspect(props.paths);
  }, []);

  const page = useRef<HTMLDivElement>(null);
  useEffect(() => {
    window.scrollTo(0, 0);
    page.current?.focus();
  }, [step]);

  async function inspect(given: string[]) {
    paths.current = given;
    const count = ++inspection.current;
    setIsInspecting(true);
    setInspectError("");
    try {
      const found = await invoke<Inspected>("inspect_statements", {
        paths: given,
      });
      if (count !== inspection.current) return;
      // Folders became their files, which can be removed one by one.
      paths.current = [
        ...found.statements.flatMap(({ files }) => files.map((f) => f.path)),
        ...found.unrecognized,
        ...found.errors.map((e) => e.path),
      ];
      setInspected(found);
    } catch (e) {
      if (count === inspection.current) setInspectError(String(e));
    }
    if (count === inspection.current) setIsInspecting(false);
  }

  const remove = (removed: string[]) =>
    inspect(paths.current.filter((path) => !removed.includes(path)));

  const edit = (id: string, change: Edit) =>
    setEdits((old) => ({ ...old, [id]: { ...old[id], ...change } }));

  const open = (id: string) => setSeen((old) => unique([...old, id]));

  function addByHand(file: string) {
    const number = ++handCount.current;
    const id = `hand ${number}`;
    const account: HandAccount = {
      id,
      file,
      files: [],
      open: {
        date: "",
        account: `Assets:Bank${number}`,
        currencies: ["CAD"],
        meta: {},
      },
      starting_balance: null,
      txns: [],
    };
    setByHand((old) => [...old, account]);
    return id;
  }

  /** Checks the name typed for an account, then uses it. False when it can't be. */
  async function commitName({ id, open }: Statement) {
    const name = edits[id]?.typedName?.trim();
    if (name === undefined) {
      setNameErrors((old) => ({ ...old, [id]: "" }));
      return true;
    }
    const isTaken = accounts.some(
      (other) => other.id !== id && other.open.account === name,
    );
    const error = isTaken
      ? "Another account has this name."
      : (await invoke<boolean>("valid_account", { name }))
        ? ""
        : NAME_HELP;
    setNameErrors((old) => ({ ...old, [id]: error }));
    if (!error)
      setEdits((old) =>
        // Typed again since.
        old[id]?.typedName?.trim() === name
          ? renameAccount(old, id, open.account, name)
          : old,
      );
    return !error;
  }

  /** An account for a field, opened with the project. */
  async function createAccount(name: string) {
    if (!(await invoke<boolean>("valid_account", { name }))) throw NAME_HELP;
    setCreated((old) => unique([...old, name]));
  }

  const importerOf = (open: Open) =>
    importers.find(({ name }) => name === open.meta.importer);
  const own = accounts.map(({ open }) => open.account);
  const inFields = unique(
    accounts.flatMap(({ open }) =>
      (importerOf(open)?.fields ?? [])
        .filter(({ kind }) => kind === "account")
        .map(({ key }) => open.meta[key])
        .filter(Boolean),
    ),
  ).filter((account) => !own.includes(account));

  const balances = accounts.map((account) => ({
    account,
    number: hasStartingBalance(account.open)
      ? parseAmount(balanceText(account, edits[account.id]))
      : "",
  }));
  const hasBadValue = accounts.some(
    ({ open }, position) =>
      balances[position].number === null ||
      open.currencies.some((currency) => !isCurrency(currency)),
  );

  async function leaveAccounts() {
    const areNamed = await Promise.all(accounts.map(commitName));
    // Names typed without leaving the field can also repeat each other.
    const names = accounts.map(
      ({ id, open }) => edits[id]?.typedName?.trim() ?? open.account,
    );
    const repeated = accounts.filter(
      (_, position) => names.indexOf(names[position]) !== position,
    );
    setNameErrors((old) => ({
      ...old,
      ...Object.fromEntries(
        repeated.map(({ id }) => [id, "Another account has this name."]),
      ),
    }));
    if (areNamed.every(Boolean) && !repeated.length && !hasBadValue)
      setStep("categories");
  }

  // Already opened by the second screen.
  const taken = [...own, ...inFields];
  const categories = [...CATALOGUE, ...choices.own].map((category) => ({
    ...category,
    account: choices.names[category.id] ?? category.id,
  }));
  const offered = categories.filter(({ account }) => !taken.includes(account));
  const found = foundIn(merchants, suggestions.answers);

  const dates = inspected.statements.map(({ open }) => open.date).sort();
  const currencies = accounts.flatMap(({ open }) => open.currencies);
  const uses = (currency: string) =>
    currencies.filter((other) => other === currency).length;
  const project: ProjectDetails = {
    title: "Personal finances",
    parent: documents,
    currency: unique(currencies).sort((a, b) => uses(b) - uses(a))[0] ?? "CAD",
    startDate: dates.length
      ? `${dates[0].slice(0, 7)}-01`
      : `${new Date().getFullYear()}-01-01`,
    ...details,
  };

  async function create() {
    const date = project.startDate;
    const toOpen = (
      account: string,
      description?: string,
      currencies: string[] = [],
    ): Open => ({
      date,
      account,
      currencies,
      meta: description ? { description } : {},
    });
    const file = await invoke<string>("create_project", {
      ...project,
      accounts: [
        ...accounts.map(({ open }) => ({
          ...open,
          date,
          meta: Object.fromEntries(
            Object.entries(open.meta)
              .map(([key, value]) => [key, value.trim()])
              .filter(([, value]) => value),
          ),
        })),
        ...inFields.map((account) =>
          toOpen(
            account,
            categories.find((category) => category.account === account)
              ?.description,
          ),
        ),
      ],
      categories: offered
        .filter((category) => isSelected(category, choices.touched, found))
        .map(({ account, description }) => toOpen(account, description)),
      balances: balances
        .filter(({ number }) => number)
        .map(({ account: { open }, number }) => ({
          date,
          account: open.account,
          amount: {
            number: isDebt(open) ? negate(number!) : number,
            currency: open.currencies[0],
          },
        })),
    });
    props.onCreated(
      file,
      inspected.statements.flatMap(({ files }) => files),
    );
  }

  return (
    <div ref={page} tabIndex={-1} style={{ outline: "none" }}>
      {step === "statements" && (
        <StatementsStep
          importers={importers}
          inspected={inspected}
          byHand={byHand}
          isInspecting={isInspecting}
          error={inspectError}
          onAdd={(added) => inspect(unique([...paths.current, ...added]))}
          onRemove={remove}
          onAddByHand={(path) => {
            addByHand(path);
            remove([path]);
          }}
          onRemoveByHand={(id) =>
            setByHand(byHand.filter((account) => account.id !== id))
          }
          onCancel={props.onCancel}
          onNext={() => setStep("accounts")}
        />
      )}
      {step === "accounts" && (
        <AccountsStep
          accounts={accounts}
          byHand={byHand}
          edits={edits}
          nameErrors={nameErrors}
          hasErrors={hasBadValue || accounts.some(({ id }) => nameErrors[id])}
          seen={seen}
          importerOf={importerOf}
          newAccounts={unique([...created, ...inFields]).filter(
            (account) => !own.includes(account),
          )}
          onOpen={open}
          onEdit={edit}
          onNamed={commitName}
          onCreate={createAccount}
          onAddByHand={() => addByHand("")}
          onBack={() => setStep("statements")}
          onNext={leaveAccounts}
        />
      )}
      {step === "categories" && (
        <CategoriesStep
          categories={offered}
          taken={taken}
          found={found}
          choices={choices}
          merchantCount={merchants.length}
          suggestions={suggestions}
          onChange={setChoices}
          onBack={() => setStep("accounts")}
          onNext={() => setStep("project")}
        />
      )}
      {step === "project" && (
        <ProjectStep
          project={project}
          oldest={dates[0]}
          onChange={(change) => setDetails({ ...details, ...change })}
          onBack={() => setStep("categories")}
          onCancel={props.onCancel}
          onCreate={create}
        />
      )}
    </div>
  );
}

export const NAME_HELP =
  "Start with Assets, Liabilities, Equity, Income or Expenses, then a colon and a name. Start each part with a capital letter or number, and use - instead of spaces.";
