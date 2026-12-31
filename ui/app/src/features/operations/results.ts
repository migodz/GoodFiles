// What is said when an operation has ended: what was changed, or why it was not.
import type { ItemFailure, Operation, OperationKind, OperationStatus } from "@goodfiles/contracts";
import type { MessageValues } from "@goodfiles/i18n";
import { useEnvironment } from "../../core/environment";
import { useLocations } from "../../core/locations";
import type { Notice } from "../../core/notice";
import { verbOf } from "../transfers/model";
import { pathSteps } from "./paths";
import { shortName } from "./short-name";

export interface Text {
  text: string;
  values?: MessageValues;
  /** Message key of the reason. */
  detail?: string;
  adds?: Notice["adds"] & object;
}

/** An operation that has ended. */
export interface Ended {
  status: OperationStatus;
  /** Paths that did not exist before. */
  created: readonly string[];
}

const nameOf = (path: string) => path.slice(path.lastIndexOf("\\") + 1);
const folderName = (path: string | null) =>
  shortName(pathSteps(path ?? "", useLocations.getState().items).at(-1) ?? path ?? "");
export const sentence = (key: string, values: MessageValues = {}): Text => ({
  text: `operations.${key}`,
  values,
});

/** Several of them in a row are told as one. */
const adding = (text: Text, many: string, place = ""): Text => ({
  ...text,
  adds: { to: `${many} ${place.toLowerCase()}`, many: `operations.${many}` },
});

function transferredText(
  kind: "copy" | "move",
  { operation: { sample, chosenItems }, doneItems, skippedItems }: OperationStatus,
  target: string | null,
): Text {
  const count = chosenItems || doneItems;
  const verb = kind === "move" ? "moved" : "copied";
  const folder = folderName(target);
  if (skippedItems > 0) return sentence(`done.${verb}Partly`, { count: skippedItems, folder });
  return adding(
    count === 1 && sample
      ? sentence(`done.${verb}One`, { name: shortName(sample), folder })
      : sentence(`done.${verb}`, { count, folder }),
    `done.${verb}`,
    target ?? "",
  );
}

/** `null` for what is seen anyway, or told in another way. */
export function doneText(operation: Operation, { status, created }: Ended): Text | null {
  const { sample, chosenItems, target } = status.operation;
  const count = chosenItems || status.doneItems;
  const name = shortName(count === 1 ? (sample ?? "") : "");
  const made = shortName(nameOf(created[0] ?? sample ?? ""));
  const skipped = status.skippedItems;
  // Some of them can lie inside of the folders that were chosen.
  if (skipped > 0 && !status.hasChanges) return sentence("done.allSkipped", { count: skipped });
  switch (operation.kind) {
    case "move":
    case "copy":
      return transferredText(operation.kind, status, target ?? operation.target);
    case "rename": {
      const [only, ...more] = operation.changes;
      return only && more.length === 0
        ? sentence("done.renamedOne", { name: shortName(only.newName) })
        : sentence("done.renamed", { count: status.doneItems || operation.changes.length });
    }
    case "recycle":
      return adding(
        name ? sentence("done.recycledOne", { name }) : sentence("done.recycled", { count }),
        "done.recycled",
      );
    case "deletePermanently":
    case "purge":
      return adding(sentence("done.deleted", { count }), "done.deleted");
    case "emptyRecycleBin": {
      const size = useEnvironment.getState().translator.bytes(status.doneBytes);
      return sentence("done.emptied", { size });
    }
    case "restore":
    case "restoreAll":
    case "restoreVersion":
      if (skipped > 0) return sentence("done.restoredPartly", { count: skipped });
      return adding(sentence("done.restored", { count: count || 1 }), "done.restored");
    case "createFolder":
      return sentence("done.folder", { name: shortName(operation.name) });
    case "createFile":
    case "createFromClipboard":
      return made ? sentence("done.file", { name: made }) : null;
    case "createShortcut":
      return name ? sentence("done.shortcut", { name }) : null;
    case "compress":
      return sentence("done.compressed", {
        name: shortName(nameOf(created[0] ?? operation.archive)),
      });
    default:
      return null;
  }
}

/** While it goes on. `null` for quick changes, such as a new name. */
export function workingText({ operation, step, totalItems }: OperationStatus): Text | null {
  const { kind, sample, chosenItems } = operation;
  const verb = verbOf(kind, step);
  if (!verb) return null;
  return sample && chosenItems <= 1
    ? sentence(`working.${verb}One`, { name: shortName(sample) })
    : sentence(`working.${verb}`, { count: chosenItems || totalItems });
}

/** After files were transferred, for a reader who sees another app. */
export function transferText(status: OperationStatus): Text | null {
  const { kind, target, sample } = status.operation;
  const verb = verbOf(kind, status.step);
  if (!verb || verb === "delete" || verb === "restore") return null;
  if (status.state !== "done")
    return failureNotice(status, status.failures, status.failedItems, true);
  const { skippedItems, hasChanges } = status;
  if (skippedItems > 0 && !hasChanges) return sentence("done.allSkipped", { count: skippedItems });
  if (status.step !== "do") return reversedText(status);
  if (kind === "copy" || kind === "move") return transferredText(kind, status, target);
  if (kind === "extract") return sentence("archive.extracted", { folder: folderName(target) });
  if (kind !== "compress") return null;
  return sentence("done.compressed", { name: shortName(nameOf(target ?? sample ?? "")) });
}

const SAID: ReadonlySet<OperationKind> = new Set<OperationKind>([
  "move",
  "copy",
  "rename",
  "recycle",
  "create",
  "compress",
  "extract",
]);

/** After an operation was undone or repeated: what is there again. */
export function reversedText(status: OperationStatus): Text {
  const { kind, sample, sampleKind, chosenItems, target } = status.operation;
  // A folder is one item that was chosen and many that are done. When only some of what was
  // chosen had been done, as after a stop, there is less to undo.
  const count = Math.min(chosenItems || Infinity, status.doneItems || chosenItems || 1);
  const again = status.step === "redo";
  const way = again ? "redone" : "undone";
  // Taking back what was restored puts it into the recycle bin again.
  if (kind === "restore" && sample && nameOf(target ?? "") === sample) {
    // Either an earlier version of the folder, or one that went into a folder of the same name.
    if (sampleKind === "folder") return sentence(`${way}.other`);
    // An earlier version in the place of the file.
    return sentence(`${way}.version`, { name: shortName(sample) });
  }
  if (kind === "setAttributes") return sentence(`${way}.properties`, { count });
  if (kind === "restore") return sentence(again ? "redone.restore" : "redone.recycle", { count });
  if (!SAID.has(kind)) return sentence(`${way}.other`);
  if (kind === "extract") {
    return sentence(`${way}.extract`, again ? { folder: folderName(target) } : {});
  }
  if (kind === "create" || kind === "compress") {
    const name = shortName(nameOf((kind === "compress" && target) || (sample ?? "")));
    return name ? sentence(`${way}.${kind}`, { name }) : sentence(`${way}.other`);
  }
  return sentence(`${way}.${kind}`, { count });
}

/** Something is in the way that the recycle bin does not take, and nobody agreed to lose it. */
export const isNotReplaced = (
  { operation, step }: OperationStatus,
  { error }: ItemFailure,
): boolean =>
  error.code === "noRecycleBin" &&
  step !== "undo" &&
  !["recycle", "deletePermanently", "purge"].includes(operation.kind);

/** For `error.inUse`, which does not say what could not be done. */
const VERBS: Partial<Record<OperationKind, string>> = {
  move: "move",
  rename: "rename",
  recycle: "delete",
  deletePermanently: "delete",
};

/** The reason of the first failure, with the name of the item where that helps. */
export function failedText(status: OperationStatus, mayElevate = true): Text {
  const { operation, failures } = status;
  const [first] = failures;
  if (first && isNotReplaced(status, first)) return sentence("notReplaced");
  const { code, path } = first?.error ?? { code: "internal", path: null };
  const name = shortName(path ? nameOf(path) : (operation.sample ?? ""));
  if (name && code === "inUse") {
    return sentence(`inUse.${VERBS[operation.kind] ?? "other"}`, { name });
  }
  if (name && code === "accessDenied" && !mayElevate) return sentence("notAllowed", { name });
  return { text: `error.${code}` };
}

/** Which failures are counted when there are several. */
const COUNTED: Partial<Record<OperationKind, string>> = {
  move: "move",
  copy: "copy",
  compress: "compress",
  extract: "extract",
  recycle: "delete",
  deletePermanently: "delete",
  purge: "delete",
  restore: "restore",
};

/** `failedItems` can be more than the failures that are known here. */
export function failureNotice(
  status: OperationStatus,
  failures: readonly ItemFailure[],
  failedItems: number,
  mayElevate: boolean,
): Notice | null {
  const [first] = failures;
  if (!first || status.state === "cancelled") return null;
  const counted = COUNTED[status.operation.kind];
  if (failedItems > 1 && counted) {
    const values = { count: failedItems };
    const isKept = isNotReplaced(status, first);
    const detail = isKept ? "operations.notReplaced" : `error.${first.error.code}`;
    return { kind: "error", text: `transfers.not.${counted}`, values, detail };
  }
  return { kind: "error", ...failedText({ ...status, failures: [first] }, mayElevate) };
}
