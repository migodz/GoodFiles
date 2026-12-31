import type { ChangeKind, McpApproval } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { nameParts, pathForms, shortName, titleOf, widthOf } from "./texts";

const approval = (...kinds: ChangeKind["kind"][]): McpApproval => {
  const kindOf = (kind: ChangeKind["kind"]): ChangeKind =>
    kind === "move"
      ? { kind, target: "D:\\A" }
      : kind === "rename"
        ? { kind, newName: "b" }
        : { kind };
  return {
    id: "1",
    client: {
      id: "app",
      name: "App",
      kind: "other",
      program: null,
      access: "readOnly",
      folders: [],
      lastUsedMs: null,
    },
    plan: {
      id: "1",
      model: "App",
      rules: [],
      kept: [],
      changes: kinds.map((kind, id) => ({
        id,
        path: `C:\\${id}`,
        change: kindOf(kind),
        kind: "other",
        size: null,
        takenMs: null,
        modifiedMs: null,
        label: null,
        reason: null,
        renumbered: null,
        problem: null,
      })),
    },
    expiresMs: 0,
  };
};

test("the title says what is asked for, and counts the items", () => {
  expect(titleOf({ ...approval(), plan: null })).toEqual({ text: "mcp.requestConnectTitle" });
  expect(titleOf(approval("createFolder", "move", "move"))).toEqual({
    text: "mcp.requestMoveTitle",
    count: 2,
  });
  expect(titleOf(approval("rename"))).toEqual({ text: "mcp.requestRenameTitle", count: 1 });
  expect(titleOf(approval("createFolder", "createFolder"))).toEqual({
    text: "mcp.requestCreateTitle",
    count: 2,
  });
});

test("a long name leaves room in a notice for what is asked", () => {
  expect(shortName("Claude Desktop")).toBe("Claude Desktop");
  expect(shortName("Catalogue and Correspondence Assistant for Small Studios")).toBe(
    "Catalogue and Correspondence Assistant…",
  );
  expect(shortName("画册资料与往来信函整理助手画册资料与往来信函整理助手")).toBe(
    "画册资料与往来信函整理助手画册资料与往…",
  );
});

test("a path loses as little of its middle as possible", () => {
  expect(pathForms("C:\\Program Files\\A\\bin\\x.exe")).toEqual([
    "C:\\Program Files\\A\\bin\\x.exe",
    "C:\\…\\A\\bin\\x.exe",
    "C:\\…\\bin\\x.exe",
    "C:\\…\\x.exe",
  ]);
  expect(pathForms("C:\\x.exe")).toEqual(["C:\\x.exe"]);
  expect(pathForms("D:\\")).toEqual(["D:\\"]);
});

test("a name that is cut keeps its extension and what comes before it", () => {
  expect(nameParts("2026-10-22_湖湾_01.jpg", false)).toEqual(["2026-10-22_湖湾_", "01", ".jpg"]);
  expect(nameParts("a.txt", false)).toEqual(["", "a", ".txt"]);
  expect(nameParts("README", false)).toEqual(["READ", "ME", ""]);
  expect(nameParts(".gitignore", false)).toEqual([".gitigno", "re", ""]);
  // A folder has no extension.
  expect(nameParts("v1.2", true)).toEqual(["v1", ".2", ""]);
  // Not between the halves of a character.
  expect(nameParts("山谷🏔🏔.jpg", false)).toEqual(["山谷", "🏔🏔", ".jpg"]);
});

test("Chinese characters count twice", () => {
  expect(widthOf("D:\\Work")).toBe(7);
  expect(widthOf("D:\\工作")).toBe(7);
});
