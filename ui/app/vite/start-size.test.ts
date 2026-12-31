import { expect, test } from "vitest";
import { largestParts, startChunks, startSize } from "./start-size";

const chunk = (fileName: string, imports: string[] = [], modules: Record<string, number> = {}) => ({
  fileName,
  facadeModuleId: `/x/ui/app/src/${fileName}`,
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

test("a start that is too large fails the build and names the largest parts", () => {
  const build = (limit: number) => {
    const said: string[] = [];
    const { generateBundle } = startSize({ limit });
    if (typeof generateBundle !== "object") throw new Error("not an object");
    const context = {
      info: (text: string) => said.push(text),
      error: (text: string) => {
        throw new Error(text);
      },
    };
    const code = "é".repeat(500);
    const entry = { ...chunk("index.js", [], { "/x/ui/app/src/features/tags/a.tsx": 1000 }), code };
    const later = { ...chunk("later.js"), code };
    const text = { ...chunk("messages/en.json"), code: "x".repeat(250) };
    const bundle = Object.fromEntries(
      [entry, later, text].map((file) => [file.fileName, { type: "chunk", ...file }]),
    );
    Reflect.apply(generateBundle.handler, context, [{}, bundle, true]);
    return said.join();
  };
  expect(build(1000)).toContain("1.0 kB of at most 1.0 kB");
  expect(build(1000)).toContain("zh-CN 0.0 kB, en 0.3 kB");
  expect(() => build(999)).toThrow(/1\.0 kB {2}features\/tags/);
});
