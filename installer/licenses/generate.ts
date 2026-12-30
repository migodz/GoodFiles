// Lists the licences of everything that ships with the application or is downloaded by it.
//
//   node installer/licenses/generate.ts --out <folder>   writes licenses.json, THIRD-PARTY-NOTICES.txt
//   node installer/licenses/generate.ts --check          only checks that nothing is missing
//
// Needs the packages of `pnpm install` and, on the first run, access to the crate registry.
import { execSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, extname, join, relative, resolve, sep } from "node:path";
import { parseArgs } from "node:util";
import { type Component, components, type MissingText, missingTexts } from "./entries.ts";

/** The parts of `cargo metadata` used here. */
export interface Metadata {
  packages: {
    id: string;
    name: string;
    version: string;
    license: string | null;
    source: string | null;
    manifest_path: string;
    targets: { kind: string[] }[];
  }[];
  resolve: {
    nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[];
  };
}

export interface Package {
  name: string;
  version: string;
  license: string | null;
  url: string;
  dir: string;
}

export interface Item {
  name: string;
  version: string;
  license: string;
  url: string;
  /** Positions in `texts`. */
  text: number[];
  /** Not in the installer, see `Component`. */
  onDemand?: true;
}

export interface Licenses {
  texts: string[];
  items: Item[];
}

/** Programs of the workspace that stay with the developers. */
const NOT_SHIPPED = ["gf-devtools"];

/**
 * The crates linked into the programs. Build dependencies and procedural macros run in the
 * compiler and are not part of its output; what a build script compiles into the program is in
 * the crate that has the script, see `OTHER_CONTENT`.
 */
export function shippedCrates({ packages, resolve }: Metadata) {
  const byId = new Map(packages.map((item) => [item.id, item]));
  const deps = new Map(resolve.nodes.map((node) => [node.id, node.deps]));
  const isKind = (id: string, kind: string) =>
    byId.get(id)?.targets.some((target) => target.kind.includes(kind)) ?? false;
  const found = new Set(
    packages
      .filter((item) => !item.source && isKind(item.id, "bin") && !NOT_SHIPPED.includes(item.name))
      .map((item) => item.id),
  );
  // A set can grow while it is read.
  for (const id of found) {
    for (const { pkg, dep_kinds } of deps.get(id) ?? []) {
      if (dep_kinds.some(({ kind }) => kind === null) && !isKind(pkg, "proc-macro")) found.add(pkg);
    }
  }
  return packages.filter((item) => found.has(item.id));
}

/** The packages of `pnpm licenses list --prod --json` that have code or files to ship. */
export function shippedPackages(found: Record<string, { paths: string[] }[]>): Package[] {
  const packages = new Map<string, Package>();
  for (const dir of Object.values(found).flatMap((list) => list.flatMap((item) => item.paths))) {
    const { name, version, license, main, types } = JSON.parse(read(join(dir, "package.json")));
    // The convention of packages that contain only type declarations.
    if (main === "" && types) continue;
    const url = `https://www.npmjs.com/package/${name}/v/${version}`;
    packages.set(url, { name, version, license: license ?? null, url, dir });
  }
  return [...packages.values()];
}

/** Without the differences that Git and packagers introduce. */
const read = (file: string) =>
  readFileSync(file, "utf8")
    .replace(/^\uFEFF/, "")
    .replaceAll("\r\n", "\n")
    .trim();

const LICENCE_NAME = /(^|[-_.])(licen[cs]es?|copying|copyright|notices?|unlicen[cs]e)([-_.]|$)/i;
const NOTICE_NAME = /(^|[-_.])(copyright|notices?)([-_.]|$)/i;
const SOURCE_CODE = /^\.(rs|[cm]?[jt]sx?|json|toml|html|css|py|sh|h)$/i;
const OTHER_CONTENT = /\.(c|cc|cpp|cxx|s|asm|a|o|lib|obj|dll|wasm|ttf|otf|pfb|woff2?|icc)$/i;
const NOT_COMPILED = new Set(["node_modules", "tests", "test", "benches", "examples", "fuzz"]);

/** All files of a package, as paths inside it, in a fixed order. */
function filesOf(dir: string) {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(dir, join(entry.parentPath, entry.name)).split(sep))
    .filter((path) => !path.slice(0, -1).some((folder) => NOT_COMPILED.has(folder)))
    .map((path) => path.join("/"))
    .sort();
}

/** In a folder LICENSES the files are named after the licences. */
const isLicence = (file: string) =>
  (LICENCE_NAME.test(basename(file)) || /^licen[cs]es?\//i.test(file)) &&
  !SOURCE_CODE.test(extname(file));

/** Next to the package's own code, as opposed to deeper, beside something it includes. */
const isOwn = (file: string) => /^(licen[cs]es?\/)?[^/]+$/i.test(file);

const PREFERRED: [string, RegExp][] = [
  ["MIT", /Permission is hereby granted, free of charge[\s\S]*THE SOFTWARE IS PROVIDED/],
  ["Apache-2.0", /Apache License\s+Version 2\.0[\s\S]*TERMS AND CONDITIONS/],
];
const HOLDER = /copyright\s+(\(c\)|©|\d{4})|^\s*\(c\)\s*\d{4}/im;

/** Of a choice of licences one is enough, but not one that hides who holds the copyright. */
function chosen(license: string, texts: string[]) {
  if (!/ OR /.test(license) || / AND /.test(license)) return texts;
  const options = PREFERRED.filter(([id]) => license.split(/[\s()]+/).includes(id))
    .map(([, pattern]) => texts.find((text) => pattern.test(text)))
    .filter((text) => text !== undefined);
  const named = options.find((text) => HOLDER.test(text));
  if (named) return [named];
  const [first] = options;
  return first === undefined || texts.some((text) => HOLDER.test(text)) ? texts : [first];
}

/** The licence texts in a package, or nothing when there is no full text. */
function textsOf({ dir }: Package, license: string, files: string[], hasEntry: boolean) {
  const texts = (list: string[]) => list.map((file) => read(join(dir, file)));
  const found = files.filter(isLicence);
  const own = found.filter(isOwn);
  const licence = chosen(license, texts(own.filter((file) => !NOTICE_NAME.test(basename(file)))));
  // Some packages contain only a line such as "MIT OR Apache-2.0", or a path.
  if (!licence.some((text) => text.length > 400)) return [];
  const notices = texts(own.filter((file) => NOTICE_NAME.test(basename(file))));
  // An entry decides which licence of the included code applies.
  const included = hasEntry ? [] : texts(found.filter((file) => !isOwn(file)));
  return [...licence, ...notices, ...included];
}

const covers = (range: string, version: string) =>
  version === range || version.startsWith(`${range}.`);

export interface Sources {
  /** The folder that the files of entries are in. */
  root: string;
  metadata: Metadata;
  packages: Package[];
  missingTexts: MissingText[];
  components: Component[];
}

/** Everything that ships, and what prevents a complete list. */
export function collect(sources: Sources): Licenses & { problems: string[] } {
  const problems: string[] = [];
  const found: (Omit<Item, "text"> & { texts: string[] })[] = [];

  const crates = shippedCrates(sources.metadata);
  const external = crates
    .filter((item) => item.source)
    .map(({ name, version, license, manifest_path }) => ({
      name,
      version,
      license,
      url: `https://crates.io/crates/${name}/${version}`,
      dir: dirname(manifest_path),
    }));

  for (const item of [...external, ...sources.packages]) {
    const { name, version, url } = item;
    const label = `${name} ${version}`;
    // The slash is an old way to write OR.
    const license = item.license?.replaceAll(/\s*\/\s*/g, " OR ");
    if (!license) {
      problems.push(`${label}: declares no licence`);
      continue;
    }
    const files = filesOf(item.dir);
    const hasEntry = sources.components.some((entry) => entry.crate === name);
    const included = files.filter((file) => OTHER_CONTENT.test(file));
    const explained = hasEntry || files.some((file) => isLicence(file) && !isOwn(file));
    if (external.includes(item) && included.length > 0 && !explained) {
      problems.push(`${label}: includes ${included[0]}, whose licence is not registered`);
    }
    let texts = textsOf(item, license, files, hasEntry);
    if (texts.length === 0) {
      const entry = sources.missingTexts.find(
        (entry) => entry.name === name && covers(entry.versions, version),
      );
      texts = entry?.files.map((file) => read(join(sources.root, file))) ?? [];
    }
    if (texts.length === 0) problems.push(`${label}: has no licence text`);
    found.push({ name, version, license, url, texts });
  }

  for (const entry of sources.components) {
    // Two versions of a crate contain two versions of the component.
    const owners = entry.crate ? crates.filter((item) => item.name === entry.crate) : [undefined];
    for (const owner of owners) {
      const path = (file: string) =>
        file.startsWith("<crate>/") && owner
          ? join(dirname(owner.manifest_path), file.slice("<crate>/".length))
          : join(sources.root, file);
      const { name, license, url, onDemand } = entry;
      const version =
        typeof entry.version === "string"
          ? entry.version
          : entry.version.match.exec(read(path(entry.version.file)))?.[1];
      if (!version) {
        problems.push(`${name}: version not found`);
        continue;
      }
      const checked = owner?.version ?? version;
      if (entry.versions && !covers(entry.versions, checked)) {
        const subject = owner ? `${owner.name} ${checked}` : checked;
        problems.push(`${name}: registered for ${entry.versions}, not for ${subject}`);
      }
      const texts = entry.files.map((file) => read(path(file)));
      found.push({ name, version, license, url, texts, ...(onDemand && { onDemand }) });
    }
  }

  // By character codes: the order must not depend on the language of the computer.
  const key = (item: { name: string; version: string; url: string }) =>
    [item.name.toLowerCase(), item.version, item.url].join("\0");
  found.sort((a, b) => (key(a) < key(b) ? -1 : 1));
  const texts = [...new Set(found.flatMap((item) => item.texts))];
  const items = found.map(({ texts: own, ...item }) => ({
    ...item,
    text: [...new Set(own.map((text) => texts.indexOf(text)))],
  }));
  return { texts, items, problems };
}

/** The same content for reading without the application. */
export function notices({ texts, items }: Licenses) {
  const line = "=".repeat(80);
  return [
    "GoodFiles 使用了以下第三方软件、字体和数据。方括号中的编号对应其后的许可证全文。",
    "GoodFiles includes the following third-party software, fonts and data. The numbers in",
    "brackets refer to the licence texts below.",
    "标有“按需下载”的项目不随安装包提供，仅在启用相应功能时下载。",
    "Items marked “downloaded on demand” are not in the installer. GoodFiles downloads them only",
    "when you turn on the feature that needs them.",
    "",
    ...items.flatMap(({ name, version, license, url, text, onDemand }) => [
      `${name} ${version} - ${license} ${text.map((index) => `[${index + 1}]`).join(" ")}`,
      ...(onDemand ? ["    按需下载 / downloaded on demand"] : []),
      `    ${url}`,
    ]),
    ...texts.flatMap((text, index) => [
      "",
      line,
      `[${index + 1}] ${items
        .filter((item) => item.text.includes(index))
        .map((item) => `${item.name} ${item.version}`)
        .join(", ")}`,
      line,
      "",
      text,
    ]),
    "",
  ].join("\n");
}

function main() {
  const { values: options } = parseArgs({
    options: { check: { type: "boolean", default: false }, out: { type: "string" } },
  });
  if (options.check === (options.out !== undefined)) {
    throw new Error("Give either --out <folder> or --check.");
  }
  const root = resolve(import.meta.dirname, "../..");
  const run = (command: string) =>
    JSON.parse(execSync(command, { cwd: root, encoding: "utf8", maxBuffer: 2 ** 28 }));
  const { problems, ...licenses } = collect({
    root,
    metadata: run(
      "cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc",
    ),
    packages: shippedPackages(run("pnpm licenses list --prod --json")),
    missingTexts,
    components,
  });
  if (problems.length > 0) {
    process.stderr.write(`${problems.join("\n")}\nSee installer/licenses/entries.ts.\n`);
    process.exitCode = 1;
    return;
  }

  const files = {
    "licenses.json": `${JSON.stringify(licenses)}\n`,
    "THIRD-PARTY-NOTICES.txt": notices(licenses),
  };
  const counts = new Map<string, number>();
  for (const { license } of licenses.items) counts.set(license, (counts.get(license) ?? 0) + 1);
  const unnamed = licenses.items.filter(
    (item) => !item.text.some((index) => HOLDER.test(licenses.texts[index] ?? "")),
  );
  const summary = [
    `${licenses.items.length} items, ${licenses.texts.length} texts`,
    ...[...counts].sort(([a], [b]) => (a < b ? -1 : 1)).map(([id, count]) => `  ${count}  ${id}`),
    ...Object.entries(files).map(([name, text]) => `${name}: ${Buffer.byteLength(text)} bytes`),
    `Published without the name of a copyright holder: ${unnamed.map((item) => item.name).join(", ")}`,
  ];
  process.stdout.write(`${summary.join("\n")}\n`);

  if (options.out) {
    mkdirSync(options.out, { recursive: true });
    for (const [name, text] of Object.entries(files)) writeFileSync(join(options.out, name), text);
  }
}

if (import.meta.main) main();
