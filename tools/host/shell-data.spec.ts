// The clipboard between the real application and other programs of Windows.
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import type { Events } from "../../ui/packages/contracts/src/generated.ts";
import { appPath, launch, newDataFolder, type RunningApp, request } from "./launch";
import { clipboardFiles, copyPicture, cutFiles, emptyClipboard } from "./windows";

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

/** Waits for the end of the receiving that `begin` starts. */
const receive = (page: Page, version: number) =>
  page.evaluate((clipboard) => {
    interface WebView extends EventTarget {
      postMessage(message: unknown): void;
    }
    const { webview } = (globalThis as unknown as { chrome: { webview: WebView } }).chrome;
    const number = 1_000_000;
    return new Promise<Events["shell.received"]>((resolve, reject) => {
      const listen = (event: Event) => {
        const { data } = event as MessageEvent;
        if (data.id === number && data.error) {
          reject(new Error(data.error.code));
        } else if (
          data.event === "shell.received" &&
          data.data.receive === number &&
          data.data.finished
        ) {
          resolve(data.data);
        } else {
          return;
        }
        webview.removeEventListener("message", listen);
      };
      webview.addEventListener("message", listen);
      const from = { kind: "clipboard", version: clipboard };
      const params = { receive: number, from };
      webview.postMessage({ id: number, method: "shell.receiveFiles", params });
    });
  }, version);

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

test("a copied picture becomes a file until the application ends", async () => {
  copyPicture();
  const { version, content } = await request(app.page, "shell.clipboard", {});
  expect(content).toBe("image");
  const { paths, error } = await receive(app.page, version);
  expect(error).toBeNull();
  const [picture] = paths;
  if (!picture) throw new Error("No picture");
  expect(readFileSync(picture).subarray(1, 4).toString()).toBe("PNG");
  await app.close();
  expect(existsSync(picture)).toBe(false);
  app = await start();
});

test("a drag without a pressed button does not begin", async () => {
  const items = [{ kind: "path" as const, path: file }];
  const { effect } = await request(app.page, "shell.beginDrag", { items, allowed: ["copy"] });
  expect(effect).toBeNull();
});

test("copied files can be pasted after the application has ended", async () => {
  const items = [{ kind: "path" as const, path: file }];
  await request(app.page, "shell.setClipboard", { items, effect: "copy" });
  await app.close();
  expect(clipboardFiles()).toEqual({ paths: [file], effect: 5 });
  app = await start();
});
