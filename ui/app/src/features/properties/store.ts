// What the dialog is about, what it has read, and what the reader has changed in it.
import type { FileKind, ItemFacts, ItemRef, Operation, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { activeTab, placeOf } from "../../core/navigation";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { nameProblem } from "../operations/names";
import { parentPath } from "../operations/paths";
import { attempt, elevate, idsOf, type Outcome, selectCreated } from "../operations/perform";
import {
  countSelected,
  isTaken,
  openedFolder,
  selectedEntries,
  selectedKinds,
  selectedRefs,
} from "../operations/selected";
import { cancelTask } from "../operations/tasks";
import { clearChecksums } from "./checksums";
import { blankIn, changesOf, detailsOf, type Values, valuesOf } from "./model";

export type Tab = "general" | "permissions" | "versions" | "checksums";

/** The items, as they were when the dialog opened. */
export interface Subject {
  items: readonly ItemRef[];
  count: number;
  /** Of the first one; the only one as a rule. */
  name: string;
  path: string;
  kind: FileKind;
  modifiedMs: number;
  /** Folder that contains them. */
  folder: string;
  hasFolder: boolean;
  /** The place can be written to; the attribute of a file does not matter. */
  canWrite: boolean;
}

interface Properties {
  open: boolean;
  /** Grows with every opening. */
  session: number;
  subject: Subject | null;
  tab: Tab;
  facts: ItemFacts | null;
  /** As they are on the disk. */
  before: Values;
  now: Values;
  /** Also applies the attributes to everything in the folders. */
  recursive: boolean;
  saving: boolean;
  /** Operation that saves the attributes, which takes a while for a folder with its contents. */
  task: TaskId | null;
  /** Why it could not be saved. */
  error: HostError | null;
  /** Tries again with administrator rights what failed for the lack of them. */
  elevate: (() => Promise<void>) | null;
}

const NOTHING = valuesOf("", null, []);

export const useProperties = create<Properties>(() => ({
  open: false,
  session: 0,
  subject: null,
  tab: "general",
  facts: null,
  before: NOTHING,
  now: NOTHING,
  recursive: false,
  saving: false,
  task: null,
  error: null,
  elevate: null,
}));

const { getState, setState } = useProperties;

export const isDirty = ({ before, now }: Pick<Properties, "before" | "now">): boolean =>
  Object.keys(changesOf(before, now)).length > 0;

const lastPart = (path: string) => path.split("\\").findLast(Boolean) ?? path;

const folderSubject = (path: string, canWrite: boolean): Subject => ({
  items: [{ kind: "path", path }],
  count: 1,
  name: lastPart(path),
  path,
  kind: "folder",
  modifiedMs: 0,
  folder: parentPath(path),
  hasFolder: true,
  canWrite,
});

function subjectOf(): Subject | null {
  const folder = openedFolder();
  if (!folder) {
    // One that cannot be read still has properties, above all its permissions.
    const place = placeOf(activeTab());
    return place.kind === "folder" ? folderSubject(place.path, true) : null;
  }
  const [first] = selectedEntries(1);
  const { path, canWrite } = folder;
  if (first) {
    return {
      items: selectedRefs(),
      count: countSelected(),
      name: first.name,
      path: first.path,
      kind: first.kind,
      modifiedMs: first.modifiedMs ?? 0,
      folder: path,
      hasFolder: selectedKinds().has("folder"),
      canWrite,
    };
  }
  return folderSubject(path, canWrite);
}

/** For what is selected, or else for the folder on screen. */
export function openProperties(tab: Tab = "general"): void {
  const subject = subjectOf();
  if (subject) show(subject, tab);
}

function show(subject: Subject, tab: Tab): void {
  const before = valuesOf(subject.name, null, []);
  setState(({ session }) => ({
    open: true,
    session: session + 1,
    subject,
    tab,
    facts: null,
    before,
    now: before,
    recursive: false,
    saving: false,
    task: null,
    error: null,
    elevate: null,
  }));
  void read(subject).catch(showError);
}

/** Fills in what is known now, and leaves alone what the reader has changed meanwhile. */
async function read(subject: Subject): Promise<void> {
  const items = [...subject.items];
  const fill = (found: Partial<Values>, facts?: ItemFacts) =>
    setState((state) => {
      if (state.subject !== subject) return state;
      const changed = changesOf(state.before, state.now);
      const before = { ...state.before, ...found };
      return { before, now: { ...before, ...changed }, ...(facts && { facts }) };
    });
  const details = call("shell.fileDetails", { items })
    // Many types have none, and the rest does not depend on them.
    .catch(() => ({ details: [], mixed: [] }))
    .then(({ details: found, mixed }) => {
      if (subject.hasFolder) return;
      const { title, authors, rating } = valuesOf("", null, found.map(blankIn(mixed)));
      fill({ title, authors, rating });
    });
  const facts = await call("shell.facts", { items });
  fill({ readOnly: facts.readOnly, hidden: facts.hidden }, facts);
  await details;
}

/** After something outside of `save` has changed them. */
export async function readAgain(): Promise<void> {
  const { open, subject } = getState();
  if (open && subject) await read(subject);
}

export const change = (values: Partial<Values>): void =>
  // What is being saved is what was there when Save was pressed.
  setState(({ now, saving }) =>
    saving ? {} : { now: { ...now, ...values }, error: null, elevate: null },
  );

export const showTab = (tab: Tab): void => setState({ tab });
export const closeProperties = (): void => setState({ open: false });

/** Why the new name cannot be used; `null` also while it is the old one. */
export function problemOfName(name: string, { before, subject }: Properties) {
  if (name === before.name) return null;
  const problem = nameProblem(name);
  if (problem) return problem;
  const isOther = name.toLowerCase() !== before.name.toLowerCase();
  return isOther && subject?.folder === openedFolder()?.path && isTaken(name) ? "taken" : null;
}

export async function save(): Promise<void> {
  const state = getState();
  const { subject, before, now, recursive, saving } = state;
  if (!subject || saving) return;
  const changes = changesOf(before, now);
  if (Object.keys(changes).length === 0) return closeProperties();
  if (problemOfName(now.name, state)) return;
  await whileSaving(async () => {
    await saveDetails(subject, changes);
    await saveAttributes(subject, changes, recursive);
    if (getState().subject === subject) closeProperties();
  });
}

/** One thing at a time, and what went wrong stays in the dialog. */
async function whileSaving(work: () => Promise<void>): Promise<void> {
  setState({ saving: true, error: null, elevate: null });
  try {
    await work();
  } catch (error) {
    const reason = error instanceof HostError ? error : new HostError({ code: "internal" });
    // Declined or stopped, so that it is still open to change or give up.
    setState({ error: reason.info.code === "cancelled" ? null : reason });
  } finally {
    setState({ saving: false, task: null });
  }
}

export function stopSaving(): void {
  const { task } = getState();
  if (task !== null) void cancelTask(task);
}

/** The host takes at most so many at once. */
const PART = 100;

/** Before a new name: the items are known by the old one. */
async function saveDetails(subject: Subject, changes: Partial<Values>): Promise<void> {
  const details = detailsOf(changes);
  if (details.length === 0) return;
  for (let i = 0; i < subject.items.length; i += PART) {
    const items = subject.items.slice(i, i + PART);
    const { failures } = await call("shell.setFileDetails", { items, details });
    if (failures[0]) throw new HostError(failures[0]);
  }
  const saved = Object.fromEntries(details.map(({ field }) => [field, changes[field as "title"]]));
  setState(({ before }) => ({ before: { ...before, ...saved } }));
  // They are part of the file.
  clearChecksums();
}

async function saveAttributes(
  subject: Subject,
  { name, readOnly, hidden }: Partial<Values>,
  recursive: boolean,
): Promise<void> {
  const items = [...subject.items];
  const [item] = items;
  const attributes = readOnly !== undefined || hidden !== undefined;
  if (!item || (!attributes && name === undefined)) return;
  const operation: Operation = attributes
    ? {
        kind: "setAttributes",
        items,
        newName: name ?? null,
        readOnly: readOnly ?? null,
        hidden: hidden ?? null,
        recursive: recursive && subject.hasFolder,
      }
    : { kind: "rename", changes: [{ item, newName: name ?? subject.name }] };
  const outcome = await attempt(operation, (task) => setState({ task }));
  await finish(subject, outcome, name !== undefined);
}

/** `created` are to be selected: it has a new name. */
async function finish(subject: Subject, outcome: Outcome, isRenamed: boolean): Promise<void> {
  const { status } = outcome;
  const [first] = status.failures;
  if (status.state === "cancelled" || first) {
    // Some of it can have been changed all the same.
    if (status.hasChanges) await read(subject).catch(() => undefined);
    if (!first || status.state === "cancelled") throw new HostError({ code: "cancelled" });
    const denied = status.failures.filter(({ error }) => error.code === "accessDenied");
    const mayElevate = useSettings.getState()["settings.protectedFolders"] !== "never";
    if (mayElevate && denied.length > 0) {
      const again = async () => {
        setState({ task: status.task });
        const next = await elevate(status, idsOf(status, denied));
        if (!next) throw new HostError({ code: "cancelled" });
        await finish(subject, { ...outcome, status: next }, isRenamed);
        if (getState().subject === subject) closeProperties();
      };
      setState({ elevate: () => whileSaving(again) });
    }
    throw new HostError(first.error);
  }
  if (isRenamed) selectCreated(outcome);
}
