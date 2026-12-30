// Writes src/tokens.css from src/tokens.json. `--check` fails when the committed file is stale.
import { readFileSync, writeFileSync } from "node:fs";

const file = (name) => new URL(`./src/${name}`, import.meta.url);
const tokens = JSON.parse(readFileSync(file("tokens.json"), "utf8"));

const themed = (theme) =>
  ["color", "shadow"].flatMap((group) =>
    Object.entries(tokens[group]).map(([name, value]) => `  --${name}: ${value[theme]};`),
  );
const plain = ["text", "radius", "size", "layer", "motion", "delay", "font"].flatMap((group) =>
  Object.entries(tokens[group]).map(([name, value]) => `  --${group}-${name}: ${value};`),
);
const css = [
  "/* Generated from tokens.json by `pnpm tokens`. Do not edit. */",
  ":root {",
  "  color-scheme: light;",
  ...plain,
  ...themed("light"),
  "}",
  "",
  ':root[data-theme="dark"] {',
  "  color-scheme: dark;",
  ...themed("dark"),
  "}",
  "",
].join("\n");

if (process.argv.includes("--check")) {
  const current = readFileSync(file("tokens.css"), "utf8").replaceAll("\r\n", "\n");
  if (current !== css) {
    process.stderr.write("tokens.css is out of date. Run `pnpm tokens`.\n");
    process.exit(1);
  }
} else {
  writeFileSync(file("tokens.css"), css);
}
