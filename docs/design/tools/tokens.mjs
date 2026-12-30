// 由 tokens.json 生成 prototypes/tokens.css。
// --check             检查 tokens.css 是否为最新
// --compare <文件>    与代码中的 tokens.json 比较名称和数值
import { readFileSync, writeFileSync } from "node:fs";

const file = (name) => new URL(`../${name}`, import.meta.url);
const read = (path) => readFileSync(path, "utf8").replaceAll("\r\n", "\n");
const tokens = JSON.parse(read(file("tokens.json")));
const themed = (theme) =>
  ["color", "shadow"].flatMap((group) =>
    Object.entries(tokens[group]).map(([name, value]) => `  --${name}: ${value[theme]};`),
  );
const plain = ["text", "radius", "size", "layer", "motion", "delay", "font"].flatMap((group) =>
  Object.entries(tokens[group]).map(([name, value]) => `  --${group}-${name}: ${value};`),
);
const css = [
  "/* 由 tokens.json 生成，请勿直接修改 */",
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
const target = file("prototypes/tokens.css");
const fail = (lines) => {
  process.stderr.write(`${lines.join("\n")}\n`);
  process.exit(1);
};

const [mode, path] = process.argv.slice(2);
if (mode === "--compare") {
  const code = JSON.parse(read(path));
  const plainText = (value) => String(value).toLowerCase().replaceAll(/\s+/g, "");
  const problems = [];
  for (const group of ["color", "shadow", "text", "radius", "size", "layer", "motion", "delay"]) {
    const [design, actual] = [tokens[group], code[group] ?? {}];
    for (const [name, value] of Object.entries(design)) {
      const pairs = value.light ? ["light", "dark"].map((t) => [t, value[t], actual[name]?.[t]]) : [["", value, actual[name]]];
      for (const [theme, expected, found] of pairs) {
        if (found === undefined) problems.push(`缺少 ${group}.${name} ${theme}`);
        else if (plainText(expected) !== plainText(found))
          problems.push(`不一致 ${group}.${name} ${theme}：设计 ${expected}，代码 ${found}`);
      }
    }
    for (const name of Object.keys(actual)) if (!(name in design)) problems.push(`设计中没有 ${group}.${name}`);
  }
  const steps = code.layout?.steps ?? [];
  if (tokens.layout.compactHeight !== code.layout?.compactHeight) problems.push("不一致 layout.compactHeight");
  for (const step of tokens.layout.steps) {
    const actual = steps.find((item) => item.min === step.min) ?? {};
    for (const [name, value] of Object.entries(step)) {
      if (actual[name] === undefined) problems.push(`缺少 layout ${step.min} ${name}`);
      else if (actual[name] !== value)
        problems.push(`不一致 layout ${step.min} ${name}：设计 ${value}，代码 ${actual[name]}`);
    }
  }
  if (problems.length) fail(problems);
  process.stdout.write("名称和数值一致\n");
} else if (mode === "--check") {
  if (read(target) !== css) fail(["tokens.css 不是最新，请运行 node docs/design/tools/tokens.mjs"]);
} else {
  writeFileSync(target, css);
}
