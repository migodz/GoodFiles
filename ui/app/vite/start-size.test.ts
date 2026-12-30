import { expect, test } from "vitest";
import { largestParts, startChunks } from "./start-size";

const chunk = (fileName: string, imports: string[] = [], modules: Record<string, number> = {}) => ({
  fileName,
  isEntry: fileName === "index.js",
  code: "",
  imports,
  modules: Object.fromEntries(
    Object.entries(modules).map(([id, renderedLength]) => [id, { renderedLength }]),
  ),
});

test("the start has everything that the entry imports, but not what comes later", () => {
  const chunks = [
    chunk("index.js", ["react.js", "missing.js"]),
    chunk("dialog.js", ["index.js", "zip.js"]),
    chunk("react.js", ["shared.js"]),
    chunk("shared.js", ["react.js"]),
    chunk("zip.js"),
  ];
  expect(startChunks(chunks).map(({ fileName }) => fileName)).toEqual([
    "index.js",
    "react.js",
    "shared.js",
  ]);
});

test("the largest parts are named after features, packages and dependencies", () => {
  const chunks = [
    chunk("index.js", [], {
      "/home/x/ui/app/src/features/folder/a.tsx": 10,
      "/home/x/ui/app/src/features/folder/b.tsx": 25,
      "/home/x/ui/app/src/core/app.tsx": 5,
      "/home/x/ui/packages/kit/src/button.tsx": 7,
      "/home/x/node_modules/.pnpm/@a+b@1/node_modules/@a/b/index.js": 30,
      "\0rolldown/runtime.js": 1,
    }),
    chunk("react.js", [], { "/x/node_modules/.pnpm/react@19/node_modules/react/index.js": 20 }),
  ];
  expect(largestParts(chunks, 5)).toEqual([
    ["features/folder", 35],
    ["@a/b", 30],
    ["react", 20],
    ["packages/kit", 7],
    ["core", 5],
  ]);
});
