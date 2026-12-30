// How the application starts, and what it keeps, in the real application.
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, request } from "./launch";
import { appWindows, moveWindow } from "./windows";

const exe = appPath();
let data: string;
let folder: string;
let app: RunningApp | undefined;

test.beforeEach(() => {
  data = newDataFolder();
  folder = mkdtempSync(join(tmpdir(), "goodfiles-files-"));
  mkdirSync(join(folder, "资料"));
  writeFileSync(join(folder, "说明.txt"), "");
});

test.afterEach(async () => {
  try {
    await app?.close();
  } finally {
    app = undefined;
    for (const path of [folder, data]) {
      rmSync(path, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    }
  }
});

const visible = (pid: number) => appWindows(pid).filter((window) => window.visible);

test("a page learns about the folder and the file that the start asks for", async () => {
  const file = join(folder, "说明.txt");
  app = await launch({ exe, data, args: [`/select,${file}`, join(folder, "资料")] });
  const { session, open } = await request(app.page, "app.start", {});
  expect(session).toBeNull();
  expect(open).toMatchObject({ path: join(folder, "资料"), select: [file] });
});

test("windows come back at their place with their tabs", async () => {
  app = await launch({ exe, data });
  const [first] = visible(app.pid);
  if (!first) throw new Error("The application has no window");
  moveWindow(first.handle, 60, 40, 900, 620);
  const session = { tabs: [{ location: folder }] };
  await request(app.page, "app.start", {});
  await request(app.page, "app.saveSession", { session });
  await app.close();

  app = await launch({ exe, data });
  const [again] = visible(app.pid);
  expect(again).toMatchObject({ left: 60, top: 40, width: 900, height: 620, maximized: false });
  expect((await request(app.page, "app.start", {})).session).toEqual(session);

  await request(app.page, "app.windowAction", { action: "toggleMaximize" });
  await expect.poll(() => visible(app?.pid ?? 0)[0]?.maximized).toBe(true);
  await app.close();
  app = await launch({ exe, data });
  expect(visible(app.pid)[0]?.maximized).toBe(true);
  await request(app.page, "app.windowAction", { action: "toggleMaximize" });
  await expect
    .poll(() => visible(app?.pid ?? 0)[0])
    .toMatchObject({ left: 60, top: 40, width: 900, height: 620 });
});
