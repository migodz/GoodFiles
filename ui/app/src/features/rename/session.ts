// What one page of new names knows: the items, the rules, and what is wrong with the names.
import type { ErrorCode, FileKind, ItemRef, TaskId } from "@goodfiles/contracts";
import type { Reveal } from "@goodfiles/kit";
import { createStore, type StoreApi } from "zustand";
import type { NameProblem } from "../operations/names";
import {
  type NewName,
  type Rule,
  type RuleKind,
  type RuleSpec,
  renamed,
  type Source,
} from "./rules";

export interface RenameItem {
  item: ItemRef;
  /** Full path. */
  path: string;
  name: string;
  kind: FileKind;
  modifiedMs: number | null;
  /** When a picture was taken. */
  takenMs?: number | null;
}

/**
 * `taken`: another item in the folder has this name, or gets it as well. `unreadable`: the name on
 * the disk is not valid text. The rest is what the host says about the item itself.
 */
export type Mark = NameProblem | "taken" | "unreadable" | `error.${ErrorCode}`;

/** It lies in the item and not in its new name, so other rules do not help. */
export const isAboutItem = (mark: Mark): boolean =>
  mark === "unreadable" || mark.startsWith("error.");

export interface Session {
  items: readonly RenameItem[];
  /** 1 for each item that gets its new name. */
  chosen: Uint8Array;
  rules: readonly Rule[];
  /** Rules whose options can be seen. */
  open: ReadonlySet<number>;
  /** Row that the keyboard is at. */
  current: number;
  /** Of the names as they were at the last check, by row. */
  /** To be scrolled to. */
  reveal: Reveal | null;
  marks: ReadonlyMap<number, Mark>;
  /** How many names change. */
  changes: number;
  /** Items that were left out because they are not there any more. */
  gone: number;
  applying: boolean;
  /** The operation that applies them, once the host has taken it. */
  task: TaskId | null;
  /** The host could not be asked about the names. */
  unchecked: boolean;
}

export type SessionStore = StoreApi<Session>;

const NEW_RULES: Record<RuleKind, RuleSpec> = {
  replace: { kind: "replace", find: "", replacement: "" },
  text: { kind: "text", text: "", at: "start" },
  date: { kind: "date", format: "20261018", at: "start" },
  number: { kind: "number", start: 1, digits: 2, at: "start" },
  case: { kind: "case", part: "name", to: "lower" },
  remove: { kind: "remove", at: "start", count: 1 },
};
export const RULE_KINDS = Object.keys(NEW_RULES) as RuleKind[];

let lastRule = 0;
const newRule = (spec: RuleSpec): Rule => ({ ...spec, id: ++lastRule });

export function createSession(items: readonly RenameItem[], specs?: readonly RuleSpec[]) {
  const rules = (specs ?? [NEW_RULES.replace]).map(newRule);
  return createStore<Session>(() => ({
    items,
    chosen: new Uint8Array(items.length).fill(1),
    rules,
    open: new Set(rules.slice(0, 1).map(({ id }) => id)),
    current: 0,
    reveal: null,
    marks: new Map(),
    changes: 0,
    gone: 0,
    applying: false,
    task: null,
    unchecked: false,
  }));
}

export const allImages = (items: readonly RenameItem[]): boolean =>
  items.every(({ kind }) => kind === "image");

const taken = new WeakMap<readonly RenameItem[], boolean>();

/** Whether the date is the one when they were taken: only when it is known for all of them. */
export function usesTaken(items: readonly RenameItem[]): boolean {
  let known = taken.get(items);
  if (known === undefined) {
    known = items.every(({ takenMs }) => typeof takenMs === "number");
    taken.set(items, known);
  }
  return known;
}

export function sourceOf({ items }: Pick<Session, "items">, row: number): Source {
  const item = items[row];
  if (!item) throw new RangeError(`No row ${row}`);
  return {
    name: item.name,
    isFolder: item.kind === "folder",
    dateMs: (usesTaken(items) ? item.takenMs : null) ?? item.modifiedMs,
  };
}

const places = new WeakMap<Uint8Array, Uint32Array>();

/** How many chosen items stand above each row. */
export function placesOf(chosen: Uint8Array): Uint32Array {
  let known = places.get(chosen);
  if (!known) {
    known = new Uint32Array(chosen.length + 1);
    let count = 0;
    chosen.forEach((on, row) => {
      count += on;
      known?.set([count], row + 1);
    });
    places.set(chosen, known);
  }
  return known;
}

export const countChosen = (chosen: Uint8Array): number => placesOf(chosen).at(-1) ?? 0;

export const newNameOf = (session: Session, row: number): NewName =>
  renamed(sourceOf(session, row), session.rules, placesOf(session.chosen)[row] ?? 0);

export const actionsOf = ({ getState, setState: set }: SessionStore) => {
  /** Nothing changes any more once the names are being applied. */
  const setState: typeof set = (change) => {
    if (!getState().applying) set(change);
  };
  return {
    toggle(row: number) {
      const { chosen } = getState();
      setState({ chosen: chosen.with(row, chosen[row] ? 0 : 1), current: row });
    },
    /** All of them, or none when all are chosen already. */
    toggleAll() {
      const { chosen } = getState();
      const all = countChosen(chosen) === chosen.length;
      setState({ chosen: new Uint8Array(chosen.length).fill(all ? 0 : 1) });
    },
    chooseAll() {
      setState(({ chosen }) => ({ chosen: new Uint8Array(chosen.length).fill(1) }));
    },
    goTo(row: number, isSeen = false) {
      const last = getState().items.length - 1;
      const current = Math.max(0, Math.min(row, last));
      setState({ current, ...(!isSeen && { reveal: { row: current } }) });
    },
    /** The next one whose new name cannot be used, and after the last the first again. */
    goToProblem() {
      const { marks, current } = getState();
      const rows = [...marks.keys()].sort((a, b) => a - b);
      const row = rows.find((each) => each > current) ?? rows[0];
      if (row !== undefined) setState({ current: row, reveal: { row } });
    },
    add(kind: RuleKind): number {
      const rule = newRule(NEW_RULES[kind]);
      setState(({ rules, open }) => ({
        rules: [...rules, rule],
        open: new Set([...open, rule.id]),
      }));
      return rule.id;
    },
    change(id: number, spec: RuleSpec) {
      setState(({ rules }) => ({
        rules: rules.map((rule) => (rule.id === id ? { ...spec, id } : rule)),
      }));
    },
    remove(id: number) {
      setState(({ rules }) => ({ rules: rules.filter((rule) => rule.id !== id) }));
    },
    /** Returns the new position, or `null` when it is at the end already. */
    move(id: number, by: number): number | null {
      const { rules } = getState();
      const from = rules.findIndex((rule) => rule.id === id);
      const to = Math.max(0, Math.min(from + by, rules.length - 1));
      const rule = rules[from];
      if (!rule || to === from) return null;
      setState({ rules: rules.toSpliced(from, 1).toSpliced(to, 0, rule) });
      return to;
    },
    setOpen(ids: Iterable<number>) {
      setState({ open: new Set(ids) });
    },
    /** Without these rows. */
    leaveOut(rows: ReadonlySet<number>) {
      const stays = (_: unknown, row: number) => !rows.has(row);
      set(({ items, chosen, gone, current }) => ({
        items: items.filter(stays),
        chosen: chosen.filter(stays),
        gone: gone + rows.size,
        // The keyboard stays with its item.
        current: Math.max(
          0,
          Math.min(
            current - [...rows].filter((row) => row < current).length,
            items.length - rows.size - 1,
          ),
        ),
        marks: new Map(),
      }));
    },
  };
};
export type SessionActions = ReturnType<typeof actionsOf>;
