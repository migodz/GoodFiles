import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Component } from "./entries.ts";
import { components, coveredContent, missingTexts } from "./entries.ts";
import {
  collect,
  type Metadata,
  main,
  notices,
  type Package,
  type Sources,
  shippedPackages,
} from "./generate.ts";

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
      targets: [{ name, kind: [crate.kind ?? "lib"] }],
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
  return {
    root,
    metadata,
    packages: [],
    missingTexts: [],
    components: [],
    coveredContent: [],
    ...more,
  };
}

/** Packages of the interface, each in a folder of its own. */
function interfacePackages(all: Record<string, Record<string, string>>): Package[] {
  const paths = Object.entries(all).map(([name, files]) => {
    write({ [`${name}/package.json`]: JSON.stringify({ name, version: "6.0.1", license: "MIT" }) });
    for (const [file, text] of Object.entries(files)) write({ [`${name}/${file}`]: text });
    return join(root, name);
  });
  return shippedPackages({ MIT: [{ paths }] });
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
  // 1.2 does not stand for 1.23 either.
  const later = sources(
    { bare: {} },
    { missingTexts: [{ name: "bare", versions: "1.2", files: ["texts/bare.txt"], source: "" }] },
  );
  for (const item of later.metadata.packages) item.version = "1.23.0";
  expect(collect(later).problems).toEqual(["bare 1.23.0: has no licence text"]);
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

  const unreadable = { file: "<crate>/vendor/library.h", match: /RELEASE "([\d.]+)"/ };
  const nameless = { ...library, version: unreadable };
  expect(collect(sources(crates, { components: [nameless] })).problems).toEqual([
    "Library: version not found",
  ]);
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

test.each([
  "vendor/library.c",
  "lib/library.lib",
  "lib/library.a",
  "bin/library.dll",
  "bin/library.wasm",
  "fonts/font.ttf",
  "fonts/font.otf",
  "fonts/font.woff2",
])("%s in a crate or a package of the interface has to be registered", (file) => {
  const files = { LICENSE: mit("Copyright (c) 2020 Code"), [file]: "" };
  const packages = interfacePackages({ widget: files });
  const crates = { binding: { files } };
  expect(collect(sources(crates, { packages })).problems).toEqual([
    `binding 1.2.3: includes ${file}, whose licence is not registered`,
    `widget 6.0.1: includes ${file}, whose licence is not registered`,
  ]);

  const covered = (versions: string) =>
    ["binding", "widget"].map((name) => ({ name, versions, reason: "" }));
  const { problems } = collect(sources(crates, { packages, coveredContent: covered("6") }));
  expect(problems).toEqual([`binding 1.2.3: includes ${file}, whose licence is not registered`]);
});

test("a licence explains only the files beside and below it", () => {
  const files = {
    LICENSE: mit("Copyright (c) 2020 Code"),
    "one/LICENSE": other("One"),
    "one/src/one.c": "",
    "two/two.c": "",
  };
  expect(collect(sources({ binding: { files } })).problems).toEqual([
    "binding 1.2.3: includes two/two.c, whose licence is not registered",
  ]);
});

test("programs that stay with the developers do not count", () => {
  const tool = { kind: "bin", deps: ["helper"] };
  const crates = { "gf-devtools": tool, "gf-release": tool, helper: { kind: "rlib" } };
  const made = sources(crates);
  for (const item of made.metadata.packages) {
    if (item.name.startsWith("gf-")) item.source = null;
  }
  expect(collect(made)).toEqual({ texts: [], items: [], problems: [] });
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

test("a choice of licences drops the other options and nothing else", () => {
  const holder = mit("Copyright (c) 2020 Holder");
  const third = `${other("Third party")}\n${mit("Copyright (c) 2010 Third")}\n${apache}`;
  const options = { "LICENSE-APACHE": apache, "LICENSE-MIT": holder, LICENSE: "MIT OR Apache-2.0" };
  const result = collect(
    sources({
      choice: {
        license: "MIT OR Apache-2.0",
        files: { ...options, "LICENSE-3RD-PARTY": third, "LICENSE-NOTO": "See the Noto fonts." },
      },
      both: {
        license: "(MIT OR Apache-2.0) AND Unicode-3.0",
        files: { "LICENSE-APACHE": apache, "LICENSE-MIT": holder, "LICENSE-UNICODE": other("U") },
      },
    }),
  );
  expect(result.problems).toEqual([]);
  expect(textsOf(result, "choice")?.toSorted()).toEqual(
    [holder, third, "See the Noto fonts."].toSorted(),
  );
  expect(textsOf(result, "both")?.toSorted()).toEqual([apache, holder, other("U")].toSorted());
});

test("packages that contain only type declarations do not ship", () => {
  write({
    "react/package.json":
      '{ "name": "react", "version": "19.0.0", "license": "MIT", "main": "index.js" }',
    "types/package.json":
      '{ "name": "@types/react", "version": "19.0.0", "license": "MIT", "main": "", "types": "index.d.ts" }',
  });
  // Declares the same as the types, but `exports` leads to code.
  write({
    "modern/package.json":
      '{ "name": "modern", "version": "1.0.0", "license": "MIT", "main": "", "types": "index.d.ts" }',
    "modern/dist/index.mjs": "",
  });
  const paths = [join(root, "react"), join(root, "types"), join(root, "modern")];
  expect(shippedPackages({ MIT: [{ paths }] }).map((item) => item.name)).toEqual([
    "react",
    "modern",
  ]);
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

test("every program and library in the application folder has to be known", () => {
  const licence = { LICENSE: mit("Copyright (c) 2020 Shipped") };
  write({
    "texts/runtime.txt": other("Runtime"),
    "out/app.exe": "",
    "out/launcher/App.exe": "",
    "out/ui/index.html": "",
    "out/MSVCP140.dll": "",
    "out/tests/helper.exe": "",
  });
  const runtime: Component = {
    name: "Runtime",
    version: "14",
    license: "Proprietary",
    url: "https://example.com",
    files: ["texts/runtime.txt"],
    binaries: ["msvcp140.dll", "helper.exe"],
  };
  const check = (components: Component[], folder = "out") =>
    collect(
      sources({ shipped: { files: licence } }, { components, application: join(root, folder) }),
    ).problems;
  expect(check([])).toEqual([
    "MSVCP140.dll: is in the application folder, but not registered",
    "tests/helper.exe: is in the application folder, but not registered",
  ]);
  expect(check([runtime])).toEqual([]);
  // What is downloaded later has no place in the installer.
  expect(check([{ ...runtime, onDemand: true }])).toHaveLength(2);
  expect(check([runtime], "out/ui")).toEqual([`${join(root, "out/ui")}: contains no programs`]);
  expect(() => check([runtime], "missing")).toThrow("ENOENT");
});

test("a problem fails the command and nothing is written", () => {
  const stderr = vi.spyOn(process.stderr, "write").mockReturnValue(true);
  const stdout = vi.spyOn(process.stdout, "write").mockReturnValue(true);
  const out = join(root, "out");
  const start = (crate: Crate, args: string[]) => {
    const { metadata } = sources({ crate });
    process.exitCode = undefined;
    main(args, (command) => (command.startsWith("cargo ") ? metadata : {}));
    return process.exitCode;
  };
  try {
    expect(start({}, ["--check"])).toBe(1);
    expect(start({}, ["--out", out])).toBe(1);
    expect(stderr).toHaveBeenCalledWith(
      expect.stringContaining("crate 1.2.3: has no licence text"),
    );
    expect(existsSync(out)).toBe(false);

    const complete = { files: { LICENSE: mit("Copyright (c) 2020 Crate") } };
    expect(start(complete, ["--check"])).toBeUndefined();
    expect(start(complete, ["--out", out])).toBeUndefined();
    expect(readdirSync(out).sort()).toEqual(["THIRD-PARTY-NOTICES.txt", "licenses.json"]);
    // The folder made above holds no program.
    expect(start(complete, ["--check", "--application", out])).toBe(1);
    // A script passes this when its variable has no value.
    expect(() => start(complete, ["--check", "--application", ""])).toThrow("ENOENT");
    expect(() => start(complete, [])).toThrow("--check");
  } finally {
    process.exitCode = undefined;
    stderr.mockRestore();
    stdout.mockRestore();
  }
});

test("the packages with the fonts of the interface are registered", () => {
  const { dependencies } = JSON.parse(
    readFileSync(resolve(import.meta.dirname, "../../ui/app/package.json"), "utf8"),
  );
  const fonts = Object.keys(dependencies).filter((name) => name.startsWith("@fontsource"));
  expect(coveredContent.map((entry) => entry.name).sort()).toEqual(fonts.sort());
});

test("the texts of all entries are in the repository", () => {
  const repository = resolve(import.meta.dirname, "../..");
  const files = [...missingTexts, ...components].flatMap((entry) => entry.files);
  for (const file of files.filter((name) => !name.startsWith("<crate>/"))) {
    expect(readFileSync(join(repository, file), "utf8").trim(), file).not.toBe("");
  }
});
