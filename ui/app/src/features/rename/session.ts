// What one page of new names knows: the items, the rules, and what is wrong with the names.
import type { FileKind, ItemRef } from "@goodfiles/contracts";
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
  modifiedMs: number;
  /** When a picture was taken. */
  takenMs?: number | null;
}

/** `taken`: another item in the folder has this name, or gets it as well. */
export type Mark = NameProblem | "taken";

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
  marks: ReadonlyMap<number, Mark>;
  /** How many names change. */
  changes: number;
  /** Items that were left out because they are not there any more. */
  gone: number;
  applying: boolean;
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
    marks: new Map(),
    changes: 0,
    gone: 0,
    applying: false,
  }));
}

/** Only then is the date the one when they were taken. */
export const allImages = (items: readonly RenameItem[]): boolean =>
  items.every(({ kind }) => kind === "image");

const imagesOnly = new WeakMap<readonly RenameItem[], boolean>();

export function sourceOf({ items }: Pick<Session, "items">, row: number): Source {
  const item = items[row];
  if (!item) throw new RangeError(`No row ${row}`);
  let images = imagesOnly.get(items);
  if (images === undefined) {
    images = allImages(items);
    imagesOnly.set(items, images);
  }
  return {
    name: item.name,
    isFolder: item.kind === "folder",
    dateMs: (images && item.takenMs) || item.modifiedMs,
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

export const actionsOf = ({ getState, setState }: SessionStore) => ({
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
  goTo(row: number) {
    const last = getState().items.length - 1;
    setState({ current: Math.max(0, Math.min(row, last)) });
  },
  add(kind: RuleKind): number {
    const rule = newRule(NEW_RULES[kind]);
    setState(({ rules, open }) => ({ rules: [...rules, rule], open: new Set([...open, rule.id]) }));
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
    setState(({ items, chosen, gone, current }) => ({
      items: items.filter(stays),
      chosen: chosen.filter(stays),
      gone: gone + rows.size,
      current: Math.min(current, Math.max(items.length - rows.size - 1, 0)),
      marks: new Map(),
    }));
  },
});
export type SessionActions = ReturnType<typeof actionsOf>;
