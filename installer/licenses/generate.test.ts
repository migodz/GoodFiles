import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { afterEach, beforeEach, expect, test } from "vitest";
import type { Component } from "./entries.ts";
import { components, missingTexts } from "./entries.ts";
import { collect, type Metadata, notices, type Sources, shippedPackages } from "./generate.ts";

const mit = (holder: string) =>
  `MIT License\n\n${holder}\n\nPermission is hereby granted, free of charge, to any person ${"obtaining a copy ".repeat(30)}\nTHE SOFTWARE IS PROVIDED "AS IS".`;
const apache = `Apache License\nVersion 2.0, January 2004\n\nTERMS AND CONDITIONS FOR USE ${" and so on".repeat(60)}`;
const other = (name: string) => `${name}, Copyright (c) 2001 Somebody\n${" Terms.".repeat(80)}`;

let root = "";
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "licenses-"));
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

function write(files: Record<string, string>) {
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, name)), { recursive: true });
    writeFileSync(join(root, name), text);
  }
}

interface Crate {
  files?: Record<string, string>;
  license?: string | null;
  kind?: string;
  /** Crate names; "build:" and "dev:" mark dependencies that are not linked. */
  deps?: string[];
}

/** An application that uses the crates, each in a folder of its own. */
function sources(crates: Record<string, Crate>, more: Partial<Sources> = {}): Sources {
  const all: Record<string, Crate> = {
    app: { kind: "bin", deps: Object.keys(crates).filter((name) => !crates[name]?.kind) },
    ...crates,
  };
  const packages = Object.entries(all).map(([name, crate]) => {
    write({ [`${name}/Cargo.toml`]: "" });
    for (const [file, text] of Object.entries(crate.files ?? {})) {
      write({ [`${name}/${file}`]: text });
    }
    return {
      id: name,
      name,
      version: "1.2.3",
      license: crate.license === undefined ? "MIT" : crate.license,
      source: name === "app" ? null : "registry",
      manifest_path: join(root, name, "Cargo.toml"),
      targets: [{ kind: [crate.kind ?? "lib"] }],
    };
  });
  const nodes = Object.entries(all).map(([id, { deps = [] }]) => ({
    id,
    deps: deps.map((dep) => {
      const [name = "", kind = null] = dep.split(":").reverse();
      return { pkg: name, dep_kinds: [{ kind }] };
    }),
  }));
  const metadata: Metadata = { packages, resolve: { nodes } };
  return { root, metadata, packages: [], missingTexts: [], components: [], ...more };
}

/** The texts of one item. */
const textsOf = (result: ReturnType<typeof collect>, name: string) =>
  result.items.find((item) => item.name === name)?.text.map((index) => result.texts[index]);

test("a package without a licence text is reported until it is registered for its version", () => {
  const crates = {
    bare: {},
    pointer: { files: { LICENSE: "MIT OR Apache-2.0" } },
    none: { license: null },
  };
  expect(collect(sources(crates)).problems).toEqual([
    "bare 1.2.3: has no licence text",
    "pointer 1.2.3: has no licence text",
    "none 1.2.3: declares no licence",
  ]);

  write({ "texts/bare.txt": mit("Copyright (c) 2020 Bare") });
  const registered = (versions: string) =>
    collect(
      sources(
        { bare: {} },
        { missingTexts: [{ name: "bare", versions, files: ["texts/bare.txt"], source: "" }] },
      ),
    );
  expect(registered("1.2").problems).toEqual([]);
  expect(textsOf(registered("1.2"), "bare")).toEqual([mit("Copyright (c) 2020 Bare")]);
  expect(registered("1").problems).toEqual([]);
  expect(registered("1.20").problems).toEqual(["bare 1.2.3: has no licence text"]);
});

test("a registered text that is not in the repository stops the program", () => {
  const entry = { name: "bare", versions: "1", files: ["texts/bare.txt"], source: "" };
  expect(() => collect(sources({ bare: {} }, { missingTexts: [entry] }))).toThrow("ENOENT");
});

test("equal texts are stored once, whatever their line ends", () => {
  const text = mit("Copyright (c) 2020 Both");
  const result = collect(
    sources({
      one: { files: { "LICENSE-MIT": text } },
      two: { files: { "license.txt": `\uFEFF${text.replaceAll("\n", "\r\n")}\r\n` } },
      three: { files: { LICENCE: mit("Copyright (c) 2021 Third") } },
    }),
  );
  expect(result.texts).toHaveLength(2);
  expect(textsOf(result, "one")).toEqual([text]);
  expect(textsOf(result, "two")).toEqual([text]);
});

test("the order depends on names and versions only", () => {
  const files = (name: string) => ({ files: { LICENSE: mit(`Copyright (c) 2020 ${name}`) } });
  const names = ["Zeta", "alpha", "beta", "Beta2"];
  const make = (order: string[]) => {
    const { problems, ...result } = collect(
      sources(Object.fromEntries(order.map((name) => [name, files(name)]))),
    );
    expect(problems).toEqual([]);
    return result;
  };
  const result = make(names);
  expect(result.items.map((item) => item.name)).toEqual(["alpha", "beta", "Beta2", "Zeta"]);
  expect(make(names.toReversed())).toEqual(result);
  expect(JSON.stringify(result) + notices(result)).not.toContain(root);
});

test("only linked crates count, and the C code that a build script adds", () => {
  const licence = { LICENSE: mit("Copyright (c) 2020 Binding") };
  const crates = {
    binding: {
      files: { ...licence, "vendor/library.c": "", "vendor/library.h": '#define VERSION "4.5"' },
      deps: ["linked", "build:cc", "dev:checker", "derive"],
    },
    linked: { files: licence, kind: "rlib" },
    cc: { kind: "tool" },
    checker: { kind: "tool" },
    derive: { kind: "proc-macro", deps: ["parser"] },
    parser: { kind: "tool" },
  };
  expect(collect(sources(crates)).problems).toEqual([
    "binding 1.2.3: includes vendor/library.c, whose licence is not registered",
  ]);

  write({ "texts/library.txt": "In the public domain." });
  const library: Component = {
    name: "Library",
    version: { file: "<crate>/vendor/library.h", match: /VERSION "([\d.]+)"/ },
    license: "Public domain",
    url: "https://example.com",
    files: ["texts/library.txt"],
    crate: "binding",
    versions: "1.2",
  };
  const result = collect(sources(crates, { components: [library] }));
  expect(result.problems).toEqual([]);
  expect(result.items.map((item) => `${item.name} ${item.version}`)).toEqual([
    "binding 1.2.3",
    "Library 4.5",
    "linked 1.2.3",
  ]);
  expect(textsOf(result, "Library")).toEqual(["In the public domain."]);

  const outdated = { ...library, versions: "1.1" };
  expect(collect(sources(crates, { components: [outdated] })).problems).toEqual([
    "Library: registered for 1.1, not for binding 1.2.3",
  ]);
  // Not shipped: nothing to list.
  const absent = { ...library, crate: "cc" };
  expect(
    collect(sources({ linked: { files: licence } }, { components: [absent] })).items,
  ).toHaveLength(1);
});

test("notices and the licences of included files are kept beside the chosen licence", () => {
  const holder = mit("Copyright (c) 2020 Holder");
  const result = collect(
    sources({
      choice: {
        license: "MIT/Apache-2.0",
        files: {
          "LICENSE-APACHE": apache,
          "LICENSE-MIT": holder,
          NOTICE: "This product includes software by Holder.",
          "assets/font.ttf": "",
          "assets/LICENSE_FONT": other("Font"),
          "tests/data/LICENSE": other("Test data"),
          "src/license.rs": "// code",
        },
      },
      both: {
        license: "MIT AND BSD-3-Clause",
        files: { "LICENSE-MIT": holder, "LICENSES/BSD-3-Clause.txt": other("BSD") },
      },
    }),
  );
  expect(result.problems).toEqual([]);
  expect(textsOf(result, "choice")).toEqual([
    holder,
    "This product includes software by Holder.",
    other("Font"),
  ]);
  expect(result.items.find((item) => item.name === "choice")?.license).toBe("MIT OR Apache-2.0");
  expect(textsOf(result, "both")?.toSorted()).toEqual([other("BSD"), holder].toSorted());
});

test("of several licences, one that names the holder of the copyright is taken", () => {
  const result = collect(
    sources({
      apacheOnly: { license: "Zlib OR Apache-2.0", files: { "LICENSE-APACHE": apache } },
      unnamed: {
        license: "MIT OR Apache-2.0",
        files: { "LICENSE-APACHE": apache, "LICENSE-MIT": mit("") },
      },
      named: {
        license: "BSD-3-Clause OR Apache-2.0",
        files: { "LICENSE-APACHE": apache, LICENSE: other("BSD") },
      },
    }),
  );
  expect(textsOf(result, "apacheOnly")).toEqual([apache]);
  expect(textsOf(result, "unnamed")).toEqual([mit("")]);
  expect(textsOf(result, "named")).toContain(other("BSD"));
});

test("packages that contain only type declarations do not ship", () => {
  write({
    "react/package.json":
      '{ "name": "react", "version": "19.0.0", "license": "MIT", "main": "index.js" }',
    "types/package.json":
      '{ "name": "@types/react", "version": "19.0.0", "license": "MIT", "main": "", "types": "index.d.ts" }',
  });
  const paths = [join(root, "react"), join(root, "types")];
  expect(shippedPackages({ MIT: [{ paths }] }).map((item) => item.name)).toEqual(["react"]);
});

test("what is downloaded later is listed and marked, and nothing else is", () => {
  write({ "texts/server.txt": mit("Copyright (c) 2020 Server") });
  const server: Component = {
    name: "Server",
    version: "b1",
    license: "MIT",
    url: "https://example.com",
    files: ["texts/server.txt"],
    onDemand: true,
  };
  const shipped = { files: { LICENSE: mit("Copyright (c) 2020 Shipped") } };
  const result = collect(sources({ shipped }, { components: [server] }));
  expect(result.problems).toEqual([]);
  expect(result.items.map(({ name, onDemand }) => [name, onDemand])).toEqual([
    ["Server", true],
    ["shipped", undefined],
  ]);
  const text = notices(result);
  expect(text).toMatch(/^Server b1 - MIT \[\d\]\n.*on demand/m);
  expect(text).not.toMatch(/^shipped 1\.2\.3 - MIT \[\d\]\n.*on demand/m);
});

test("the texts of all entries are in the repository", () => {
  const repository = resolve(import.meta.dirname, "../..");
  const files = [...missingTexts, ...components].flatMap((entry) => entry.files);
  for (const file of files.filter((name) => !name.startsWith("<crate>/"))) {
    expect(readFileSync(join(repository, file), "utf8").trim(), file).not.toBe("");
  }
});
