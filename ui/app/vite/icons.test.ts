import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { listedName, onlyWeights, withStandIn } from "./icons";

// The real files, so that a new version of the package that looks different is noticed.
const dist = fileURLToPath(new URL("../node_modules/@phosphor-icons/react/dist/", import.meta.url));
const read = (name: string) => readFileSync(`${dist}${name}.es.js`, "utf8");

/** The weights that the code holds, and the drawing of one of them. */
function drawings(code: string): Map<string, unknown> {
  const body = code.replace(/^import .*$/m, "").replace(/export \{[\s\S]*$/, "");
  const [, map] = /const (\w+) =/.exec(body) ?? [];
  const [, react] = /import \* as (\w+)/.exec(code) ?? [];
  const createElement = (...parts: unknown[]) => parts;
  return new Function(react ?? "", `${body}; return ${map};`)({ createElement, Fragment: "" });
}

test("only the weights of the list are kept, unchanged", () => {
  for (const name of ["Folder", "ArrowUUpLeft", "Hoodie"]) {
    const code = read(`defs/${name}`);
    const all = drawings(code);
    expect(all.size).toBe(6);
    const some = drawings(onlyWeights(code, new Set(["regular", "bold"])));
    expect([...some.keys()].toSorted()).toEqual(["bold", "regular"]);
    for (const [weight, drawing] of some) expect(drawing).toEqual(all.get(weight));
    // The last one has no comma behind it.
    expect([...drawings(onlyWeights(code, new Set(["thin"]))).keys()]).toEqual(["thin"]);
  }
});

test("a weight that was left out is replaced, or an error with sample data", () => {
  const code = read("lib/IconBase");
  expect(withStandIn(code, false)).toContain(`?? m.get("regular")`);
  expect(withStandIn(code, true)).toContain("does not list this icon in");
});

test("an unknown version of the package is an error", () => {
  expect(() => onlyWeights("const a = 1;", new Set(["regular"]))).toThrow("look different");
  expect(() => withStandIn("const a = 1;", true)).toThrow("different way");
});

test("names are written as in the list", () => {
  expect(listedName("ArrowUUpLeft")).toBe("arrow-u-up-left");
  expect(listedName("Folder")).toBe("folder");
  const list = JSON.parse(
    readFileSync(new URL("../../../docs/design/icons.json", import.meta.url), "utf8"),
  );
  const names = readFileSync(`${dist}index.es.js`, "utf8").match(/\b[A-Z]\w*/g);
  const known = new Set((names ?? []).map(listedName));
  expect(Object.keys(list.icons).filter((name) => !known.has(name))).toEqual([]);
});
