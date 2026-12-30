// The clipboard between the real application and other programs of Windows.
import { existsSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, request } from "./launch";
import { clipboardFiles, cutFiles, emptyClipboard } from "./windows";

const data = newDataFolder();
let folder: string;
let file: string;
let app: RunningApp;

const start = () => launch({ exe: appPath(), folder, data });

test.beforeAll(async () => {
  // The folder for temporary files can have a short name, which Windows gives back in full.
  folder = realpathSync.native(mkdtempSync(join(tmpdir(), "goodfiles-files-")));
  file = join(folder, "说明 1.txt");
  writeFileSync(file, "sample");
  app = await start();
});

test.afterAll(async () => {
  try {
    await app?.close();
  } finally {
    emptyClipboard();
    for (const path of [folder, data]) {
      rmSync(path, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    }
  }
});

test("other programs find copied and cut files on the clipboard", async () => {
  const items = [{ kind: "path" as const, path: file }];
  await request(app.page, "shell.setClipboard", { items, effect: "copy" });
  // Copy and link, the same as File Explorer.
  expect(clipboardFiles()).toEqual({ paths: [file], effect: 5 });
  await request(app.page, "shell.setClipboard", { items, effect: "move" });
  expect(clipboardFiles()).toEqual({ paths: [file], effect: 2 });
  const { paths, effect } = await request(app.page, "shell.clipboard", {});
  expect({ paths, effect }).toEqual({ paths: [file], effect: "move" });
});

test("files that another program has cut leave the clipboard after the move", async () => {
  cutFiles([file]);
  const { version, paths, effect } = await request(app.page, "shell.clipboard", {});
  expect({ paths, effect }).toEqual({ paths: [file], effect: "move" });
  await request(app.page, "shell.finishPaste", { version: version - 1, effect: "move" });
  expect(clipboardFiles().paths).toEqual([file]);
  await request(app.page, "shell.finishPaste", { version, effect: "move" });
  expect(clipboardFiles().paths).toEqual([]);
  expect(existsSync(file)).toBe(true);
});

test("copied files can be pasted after the application has ended", async () => {
  const items = [{ kind: "path" as const, path: file }];
  await request(app.page, "shell.setClipboard", { items, effect: "copy" });
  await app.close();
  expect(clipboardFiles()).toEqual({ paths: [file], effect: 5 });
  app = await start();
});
