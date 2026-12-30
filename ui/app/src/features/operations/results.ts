// What is said when an operation has ended: what was changed, or why it was not.
import type { Operation, OperationKind, OperationStatus } from "@goodfiles/contracts";
import type { MessageValues } from "@goodfiles/i18n";
import { useEnvironment } from "../../core/environment";
import { useLocations } from "../../core/locations";
import { showNotice } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { pathSteps } from "./paths";
import { shortName } from "./short-name";

export interface Text {
  text: string;
  values?: MessageValues;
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

/** `null` for what is seen anyway, or told in another way. */
export function doneText(operation: Operation, { status, created }: Ended): Text | null {
  const { sample, chosenItems, target } = status.operation;
  const count = chosenItems || status.doneItems;
  const name = shortName(count === 1 ? (sample ?? "") : "");
  const made = shortName(nameOf(created[0] ?? sample ?? ""));
  switch (operation.kind) {
    case "move":
    case "copy": {
      const verb = operation.kind === "move" ? "moved" : "copied";
      const folder = folderName(target ?? operation.target);
      return name
        ? sentence(`done.${verb}One`, { name, folder })
        : sentence(`done.${verb}`, { count, folder });
    }
    case "rename": {
      const [only, ...more] = operation.changes;
      return only && more.length === 0
        ? sentence("done.renamedOne", { name: shortName(only.newName) })
        : sentence("done.renamed", { count: status.doneItems || operation.changes.length });
    }
    case "recycle":
      return name ? sentence("done.recycledOne", { name }) : sentence("done.recycled", { count });
    case "deletePermanently":
    case "purge":
      return sentence("done.deleted", { count });
    case "emptyRecycleBin": {
      const size = useEnvironment.getState().translator.bytes(status.doneBytes);
      return sentence("done.emptied", { size });
    }
    case "restore":
    case "restoreAll":
    case "restoreVersion":
      return sentence("done.restored", { count: count || 1 });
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
  const { kind, sample, chosenItems, target } = status.operation;
  const count = chosenItems || status.doneItems || 1;
  const again = status.step === "redo";
  const way = again ? "redone" : "undone";
  // Taking back what was restored puts it into the recycle bin again.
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

/** For `error.inUse`, which does not say what could not be done. */
const VERBS: Partial<Record<OperationKind, string>> = {
  move: "move",
  rename: "rename",
  recycle: "delete",
  deletePermanently: "delete",
};

/** The reason of the first failure, with the name of the item where that helps. */
export function failedText({ operation, failures }: OperationStatus, mayElevate = true): Text {
  const [first] = failures;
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

export function tellFailure(status: OperationStatus): void {
  if (status.failures.length === 0 || status.state === "cancelled") return;
  const mayElevate = useSettings.getState()["settings.protectedFolders"] !== "never";
  const reason = failedText(status, mayElevate);
  const counted = COUNTED[status.operation.kind];
  if (status.failedItems > 1 && counted) {
    const values = { count: status.failedItems };
    const detail = `error.${status.failures[0]?.error.code ?? "internal"}`;
    showNotice({ kind: "error", text: `transfers.not.${counted}`, values, detail });
  } else showNotice({ kind: "error", ...reason });
}
