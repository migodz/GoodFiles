// What the dialog is about, what it has read, and what the reader has changed in it.
import type {
  ErrorInfo,
  FileKind,
  ItemFacts,
  ItemRef,
  Operation,
  TaskId,
} from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { hasGoneOn } from "../operations/attention";
import { nameProblem } from "../operations/names";
import { drawn, FEW } from "../operations/pace";
import { parentPath } from "../operations/paths";
import { attempt, elevate, idsOf, type Outcome, selectCreated } from "../operations/perform";
import {
  type Chosen,
  isTaken,
  openedFolder,
  selectedEntries,
  selectedItems,
  selectedKinds,
  selectedRefs,
} from "../operations/selected";
import { cancelTask } from "../operations/tasks";
import { useAskedFor } from "./asked";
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
  /** Lies in the recycle bin. */
  inBin?: true;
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
  /** Attributes that did not reach everything they were meant for, though the items have them. */
  unfinished: Partial<Values>;
  saving: boolean;
  /** Operation that saves the attributes, which takes a while for a folder with its contents. */
  task: TaskId | null;
  /** The same for the details of several files, which are saved in parts. */
  parts: { done: number; total: number; stopped: boolean } | null;
  /** Why it could not be saved. */
  error: HostError | null;
  /** So many of several files could not be saved; the error is that of the first one. */
  failedFiles: number;
  /** Tries again with administrator rights what failed for the lack of them. */
  elevate: (() => Promise<void>) | null;
}

const NOTHING = valuesOf("", null, []);
const INITIAL = {
  recursive: false,
  unfinished: {},
  saving: false,
  task: null,
  parts: null,
  error: null,
  failedFiles: 0,
  elevate: null,
};

export const useProperties = create<Properties>(() => ({
  open: false,
  session: 0,
  subject: null,
  tab: "general",
  facts: null,
  before: NOTHING,
  now: NOTHING,
  ...INITIAL,
}));

const { getState, setState } = useProperties;

type Edited = Pick<Properties, "before" | "now" | "unfinished">;

/** What there is to save. */
const toSave = ({ before, now, unfinished }: Edited): Partial<Values> => ({
  ...Object.fromEntries(
    Object.entries(unfinished).filter(([key, value]) => now[key as keyof Values] === value),
  ),
  ...changesOf(before, now),
});

export const isDirty = (state: Edited): boolean => Object.keys(toSave(state)).length > 0;

/** Only the name and the attributes come back with undoing. */
export const changesDetails = (state: Edited): boolean => detailsOf(toSave(state)).length > 0;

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

async function subjectOf(of: Chosen): Promise<Subject | null> {
  const { folder, place } = of;
  if (!folder) {
    // One that cannot be read still has properties, above all its permissions.
    return place.kind === "folder" ? folderSubject(place.path, true) : null;
  }
  const { path, canWrite, isVirtual } = folder;
  const about = { items: selectedRefs(of), count: of.selection.size };
  const hasFolder = selectedKinds(of).has("folder");
  // Without a path when the host knows of none.
  const [listed] = selectedEntries(of, 1);
  const [first = listed && { ...listed, path: "" }] = await selectedItems(of, 1);
  if (first) {
    return {
      ...about,
      name: first.name,
      path: first.path,
      kind: first.kind,
      modifiedMs: first.modifiedMs ?? 0,
      folder: isVirtual ? parentPath(first.path) : path,
      hasFolder,
      canWrite,
    };
  }
  return folderSubject(path, canWrite);
}

/** For what is selected, or else for the folder on screen. */
export async function openProperties(of: Chosen, tab: Tab = "general"): Promise<void> {
  // The dialog is read before it opens, so that it does not appear in the middle of something else.
  const [subject] = await Promise.all([subjectOf(of), import("./properties-dialog")]);
  if (subject && !hasGoneOn(of.since)) showProperties(subject, tab);
}

export function showProperties(subject: Subject, tab: Tab = "general"): void {
  const before = valuesOf(subject.name, null, []);
  useAskedFor.setState({ once: true });
  setState(({ session }) => ({
    open: true,
    session: session + 1,
    subject,
    tab,
    facts: null,
    before,
    now: before,
    ...INITIAL,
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
  // Long messages would hold up the dialog.
  if (items.length > FEW) await drawn();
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
  const { subject, now, recursive, saving } = state;
  if (!subject || saving) return;
  const changes = toSave(state);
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
  setState({ saving: true, error: null, failedFiles: 0, elevate: null });
  try {
    await work();
  } catch (error) {
    const reason = error instanceof HostError ? error : new HostError({ code: "internal" });
    // Declined or stopped, so that it is still open to change or give up.
    setState({ error: reason.info.code === "cancelled" ? null : reason });
  } finally {
    setState({ saving: false, task: null, parts: null });
  }
}

export function stopSaving(): void {
  const { task, parts } = getState();
  if (task !== null) void cancelTask(task);
  if (parts) setState({ parts: { ...parts, stopped: true } });
}

/** Few enough to stop soon, because each file is written. */
const PART = 10;

/** Before a new name: the items are known by the old one. */
async function saveDetails(subject: Subject, changes: Partial<Values>): Promise<void> {
  const details = detailsOf(changes);
  if (details.length === 0) return;
  const total = subject.items.length;
  const failed: ErrorInfo[] = [];
  if (total > 1) setState({ parts: { done: 0, total, stopped: false } });
  for (let done = 0; done < total; done += PART) {
    const items = subject.items.slice(done, done + PART);
    const { failures } = await call("shell.setFileDetails", { items, details });
    // One that is in use does not keep the others from being saved.
    failed.push(...failures);
    const { parts } = getState();
    if (parts?.stopped) {
      // What went wrong before that is still told.
      if (failed[0]) break;
      throw new HostError({ code: "cancelled" });
    }
    if (parts) setState({ parts: { ...parts, done: Math.min(done + PART, total) } });
  }
  if (failed[0]) {
    setState({ failedFiles: failed.length });
    throw new HostError(failed[0]);
  }
  const saved = Object.fromEntries(details.map(({ field }) => [field, changes[field as "title"]]));
  setState(({ before }) => ({ before: { ...before, ...saved }, parts: null }));
  // They are part of the file.
  clearChecksums();
}

async function saveAttributes(
  subject: Subject,
  changes: Partial<Values>,
  recursive: boolean,
): Promise<void> {
  const { name, readOnly, hidden } = changes;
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
  const outcome = await attempt(operation, { onStart: (task) => setState({ task }) });
  await finish(subject, outcome, changes);
}

async function finish(subject: Subject, outcome: Outcome, changes: Partial<Values>): Promise<void> {
  const { status } = outcome;
  const [first] = status.failures;
  if (status.state === "cancelled" || first) {
    // Some of it can have been changed all the same, but not everything.
    if (status.hasChanges) {
      const { readOnly, hidden } = changes;
      const unfinished = {
        ...(readOnly !== undefined && { readOnly }),
        ...(hidden !== undefined && { hidden }),
      };
      if (getState().subject === subject) setState({ unfinished });
      await read(subject).catch(() => undefined);
    }
    if (!first || status.state === "cancelled") throw new HostError({ code: "cancelled" });
    const denied = status.failures.filter(({ error }) => error.code === "accessDenied");
    const mayElevate = useSettings.getState()["settings.protectedFolders"] !== "never";
    if (mayElevate && denied.length > 0) {
      const again = async () => {
        setState({ task: status.task });
        const next = await elevate(status, idsOf(status, denied));
        if (!next) throw new HostError({ code: "cancelled" });
        await finish(subject, { ...outcome, status: next }, changes);
        if (getState().subject === subject) closeProperties();
      };
      setState({ elevate: () => whileSaving(again) });
    }
    throw new HostError(first.error);
  }
  // It has a new name.
  if (changes.name !== undefined) selectCreated(outcome);
}
