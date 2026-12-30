// Context menus of Windows in the real application.
import { existsSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { ShellVerb } from "../../ui/packages/contracts/src/generated.ts";
import { appPath, launch, newDataFolder, type RunningApp, removeFolder, request } from "./launch";
import { powershell } from "./windows";

const exe = appPath();
let data: string;
let folder: string;
let app: RunningApp;

/** A file type with two commands, as an application registers it. */
const TYPE = "gfhosttest";
const CLASSES = "HKCU:\\Software\\Classes";

const register = () =>
  powershell(`
$ErrorActionPreference = 'Stop'
$type = New-Item -Force '${CLASSES}\\.${TYPE}' -Value 'GoodFiles.HostTest'
$verb = '${CLASSES}\\GoodFiles.HostTest\\shell\\gftest'
[void](New-Item -Force $verb -Value 'Host &test')
[void](New-ItemProperty $verb -Name Icon -Value 'shell32.dll,3')
[void](New-Item -Force "$verb\\command" -Value 'cmd.exe /d /c copy /y "%1" "%1.ran"')
$open = '${CLASSES}\\GoodFiles.HostTest\\shell\\open\\command'
[void](New-Item -Force $open -Value 'cmd.exe /d /c exit')
ConvertTo-Json $true`);

const unregister = () =>
  powershell(`
Remove-Item -Recurse -ErrorAction SilentlyContinue '${CLASSES}\\.${TYPE}'
Remove-Item -Recurse -ErrorAction SilentlyContinue '${CLASSES}\\GoodFiles.HostTest'
ConvertTo-Json $true`);

const item = (path: string) => ({ kind: "path" as const, path });

const flat = (verbs: ShellVerb[]): ShellVerb[] =>
  verbs.flatMap((verb) => [verb, ...flat(verb.children)]);

test.beforeEach(async () => {
  data = newDataFolder();
  folder = mkdtempSync(join(tmpdir(), "gf-menu-"));
  app = await launch({ exe, data });
});

test.afterEach(async () => {
  await app.close();
  await removeFolder(data);
  await removeFolder(folder);
});

test("entries of other applications arrive without those of Windows", async () => {
  test.skip(!process.env.CI, "Registers a file type for the current user");
  register();
  try {
    const { page } = app;
    const path = join(folder, `说明.${TYPE}`);
    writeFileSync(path, "x");
    const items = [item(path)];
    const { menu, verbs } = await request(page, "shell.menu", { items, folder });
    const all = flat(verbs);
    const labels = JSON.stringify(verbs.map(({ label, children }) => [label, children.length]));
    const verb = all.find(({ label }) => label === "Host test");
    expect(verb, labels).toMatchObject({ enabled: true, children: [] });
    expect(verb?.icon, labels).toMatch(/^data:image\/png;base64,/);
    for (const own of ["Open with", "Send to", "Give access to", "Cut", "Copy as path"]) {
      expect(verbs.map(({ label }) => label)).not.toContain(own);
    }
    await request(page, "shell.invokeVerb", { menu, verb: verb?.id ?? 0 });
    await expect.poll(() => existsSync(`${path}.ran`)).toBe(true);
  } finally {
    unregister();
  }
});

test("a folder, a drive and the empty part of a folder have menus", async () => {
  const { page } = app;
  for (const params of [
    { items: [], folder },
    { items: [item(folder)], folder: tmpdir() },
    { items: [item("C:\\")], folder: null },
    // From several folders.
    { items: [item(folder), item("C:\\Windows")], folder: null },
  ]) {
    const { verbs } = await request(page, "shell.menu", params);
    // For the record: what Windows leaves for "other applications" on a clean computer.
    const description = flat(verbs)
      .map(({ label }) => label)
      .join(", ");
    test.info().annotations.push({ type: "entries", description });
    expect(flat(verbs).every(({ label }) => label !== "")).toBe(true);
  }
});
