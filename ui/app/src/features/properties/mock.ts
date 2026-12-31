import type { ItemRef } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";
import { select, useFolder } from "../folder/store";
import { effects } from "../operations/mock";
import { nameOf, samplePictures } from "../operations/mock-pictures";
import { chosen } from "../operations/selected";
import { calculate } from "./checksums";
import { change, openProperties, type Tab } from "./store";

const MB = 1024 ** 2;
const at = (day: number, hour: number, minute: number, month = 12) =>
  new Date(2026, month - 1, day, hour, minute).getTime();

const isFile = (item: ItemRef | undefined) => item !== undefined && /\.\w+$/.test(nameOf(item));

const state = startParams.state ?? "";

/** The state `properties`, with the name of a tab, `-folder`, `-many` or `-discard` after it. */
if (state.startsWith("properties")) {
  const detail = state.slice("properties-".length);
  const stop = useFolder.subscribe(({ listing }) => {
    if (!listing?.complete || listing.rows === 0) return;
    stop();
    setTimeout(async () => {
      const row = Array.from(listing.ids()).findIndex(
        (id) => listing.entry(id)?.name === "画册版式 V3.pdf",
      );
      select(detail === "folder" ? 0 : row);
      if (detail === "many") select(row + 2, "range");
      const isTab = ["permissions", "versions", "checksums"].includes(detail);
      await openProperties(chosen(), isTab ? (detail as Tab) : "general");
      if (detail === "checksums") void calculate({ kind: "path", path: "D:\\画册版式 V3.pdf" });
      if (detail === "discard") {
        change({ hidden: true });
        // The button that closes it.
        const press = () => document.querySelector<HTMLElement>("dialog[open] header > button");
        setTimeout(() => press()?.click(), 100);
      }
    }, 100);
  });
}

samplePictures.push(["画册版式 V3", "lake"]);

const inherited = { allow: true, inherited: true, here: true, contents: false };

const CHECKSUMS = {
  md5: "9e107d9d372bb6826bd81d3542a419d6",
  sha1: "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
  sha256: "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
  sha512:
    "07e547d9586f6a73f73fbac0435ed76951218fb7d0c8d788a309d785436bbb642e93a252a954f23912547d1e8a3b5ed6e1bfd7097821233fa0538f3db854fee6",
};

/** What was changed, by name. */
const attributes = new Map<string, { readOnly: boolean; hidden: boolean }>();
const attributesOf = (item: ItemRef | undefined) =>
  attributes.get(item ? nameOf(item) : "") ?? { readOnly: false, hidden: false };

// Before the names change.
effects.unshift((operation) => {
  if (operation.kind !== "setAttributes") return undefined;
  for (const item of operation.items) {
    const { readOnly, hidden } = attributesOf(item);
    attributes.set(operation.newName ?? nameOf(item), {
      readOnly: operation.readOnly ?? readOnly,
      hidden: operation.hidden ?? hidden,
    });
  }
  return undefined;
});

effects.push((operation, host, task) => {
  if (operation.kind !== "checksum") return undefined;
  const { algorithm } = operation;
  const items = [{ path: "", value: CHECKSUMS[algorithm] }];
  host.emit("ops.checksums", { task, algorithm, items });
  return {};
});

export default {
  ...(state === "properties" && {
    "shell.openWithApps": () => ({
      apps: [{ id: "a", name: "Adobe Acrobat", default: true, recommended: true, icon: null }],
    }),
    "browse.measure": ({ measure }) => ({
      measure,
      files: 1,
      folders: 0,
      bytes: 25_794_304,
      diskBytes: 25_796_608,
      unreadable: 0,
    }),
  }),
  "shell.facts": ({ items }) => ({
    typeName: null,
    createdMs: items.length > 1 ? null : at(16, 9, 20),
    modifiedMs: items.length > 1 ? null : at(28, 18, 30),
    accessedMs: at(30, 10, 47),
    ...attributesOf(items[0]),
    ...(items.length > 1 && !attributes.has(nameOf(items[0] as ItemRef)) && { readOnly: null }),
  }),
  "shell.fileDetails": ({ items }) => ({
    details: /\.(jpe?g|docx|m4a)$/.test(items[0] ? nameOf(items[0]) : "")
      ? [
          { field: "title", value: "秋季画册" },
          { field: "authors", value: ["编辑部"] },
          { field: "rating", value: 3 },
        ]
      : [],
    mixed: [],
  }),
  "shell.setFileDetails": async () => {
    const fails = state === "slow-failing-details";
    if (fails || state === "slow-details") await new Promise((resolve) => setTimeout(resolve, 200));
    return { failures: fails ? [{ code: "inUse" }] : [] };
  },
  "shell.permissions": () => {
    if (state === "properties-denied") throw new HostError({ code: "accessDenied" });
    return {
      owner: "STUDIO\\编辑部",
      entries: [
        { ...inherited, name: "SYSTEM", rights: "fullControl" },
        { ...inherited, name: "Administrators", rights: "fullControl" },
        { ...inherited, name: "Authenticated Users", rights: "modify" },
        { ...inherited, name: "Users", rights: "readAndExecute" },
      ],
      canChange: true,
    };
  },
  "shell.systemProperties": () => ({}),
  "shell.versions": ({ item }) => {
    const name = nameOf(item);
    if (!isFile(item)) return { versions: [] };
    const version = (path: string, takenMs: number, size: number) => ({
      path: `${path}\\${name}`,
      name,
      takenMs,
      modifiedMs: takenMs,
      size,
    });
    return {
      versions: [
        version("\\\\?\\Volume3\\工作", at(27, 21, 0), 24.1 * MB),
        version("\\\\?\\Volume2\\工作", at(24, 21, 0), 22.8 * MB),
        version("\\\\?\\Volume1\\工作", at(18, 21, 0), 19.6 * MB),
      ],
    };
  },
} satisfies MockHandlers;
