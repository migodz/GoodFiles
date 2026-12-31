// Every icon of the package holds its drawing in six weights, about 3 kB in all. This keeps only
// the weights that the design uses for any icon, see "图标" in docs/design/foundations.md, and
// what docs/design/icons.json lists for this icon besides.
import { readFileSync } from "node:fs";
import type { Plugin } from "vite";

interface IconList {
  icons: Record<string, { weights: Record<string, unknown> }>;
}

const list = new URL("../../../docs/design/icons.json", import.meta.url);

const ALWAYS = ["regular", "fill", "bold"];

/** `ArrowUUpLeft` is `arrow-u-up-left` in the list. */
export const listedName = (name: string): string =>
  name
    .replace(/([a-z\d])([A-Z])/g, "$1-$2")
    .replace(/([A-Z])([A-Z][a-z])/g, "$1-$2")
    .toLowerCase();

/** Code of one icon without the weights that are not in `kept`. */
export function onlyWeights(code: string, kept: ReadonlySet<string>): string {
  const all = /^ {2}\[\n {4}"(\w+)",\n[\s\S]*?\n {2}\],?\n/gm;
  const weights = [...code.matchAll(all)].map(([, weight]) => weight);
  if (weights.length !== 6) throw new Error("The icons look different from what is expected here");
  return code.replace(all, (text, weight: string) => (kept.has(weight) ? text : ""));
}

const LOOKUP = "m.get(o != null ? o : f)";

/**
 * A weight that was left out must not leave a gap: the regular one stands in for it. With sample
 * data (`strict`) it is an error, so that tests and screenshots find it.
 */
export function withStandIn(code: string, strict: boolean): string {
  if (!code.includes(LOOKUP)) throw new Error("The icons are looked up in a different way now");
  const missing = strict
    ? `(() => { throw new Error("docs/design/icons.json does not list this icon in " + o); })()`
    : `m.get("regular")`;
  return code.replace(LOOKUP, `${LOOKUP} ?? ${missing}`);
}

export function icons({ strict }: { strict: boolean }): Plugin {
  let weights = new Map<string, ReadonlySet<string>>();
  return {
    name: "goodfiles:icons",
    apply: "build",
    buildStart() {
      const { icons: all }: IconList = JSON.parse(readFileSync(list, "utf8"));
      const kept = (icon: { weights: object }) =>
        new Set([...ALWAYS, ...Object.keys(icon.weights)]);
      weights = new Map(Object.entries(all).map(([name, icon]) => [name, kept(icon)]));
    },
    transform(code, id) {
      const [, file, name] = /\/react\/dist\/(lib\/IconBase|defs\/(\w+))\.es\.js/.exec(id) ?? [];
      if (!file || !id.includes("@phosphor-icons")) return null;
      if (!name) return { code: withStandIn(code, strict), map: null };
      const kept = weights.get(listedName(name)) ?? new Set(ALWAYS);
      return { code: onlyWeights(code, kept), map: null };
    },
  };
}
