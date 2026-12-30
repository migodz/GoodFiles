// What the application learns from Windows about files. Nothing here opens a window of Windows.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, request } from "./launch";

const data = newDataFolder();
let folder: string;
let app: RunningApp;

const items = (...names: string[]) => ({
  items: names.map((name) => ({ kind: "path" as const, path: join(folder, name) })),
});

const actions = async (...names: string[]) =>
  (await request(app.page, "shell.systemActions", items(...names))).actions;

const refused = (sent: Promise<unknown>) =>
  sent.then(
    () => "",
    (error: Error) => error.message,
  );

test.beforeAll(async () => {
  folder = mkdtempSync(join(tmpdir(), "goodfiles-files-"));
  mkdirSync(join(folder, "样片"));
  for (const name of ["说明.txt", "照片.jpg", "系统.iso", "程序.exe", "无扩展名"]) {
    writeFileSync(join(folder, name), "sample");
  }
  app = await launch({ exe: appPath(), folder, data });
});

test.afterAll(async () => {
  try {
    await app?.close();
  } finally {
    for (const path of [folder, data]) {
      rmSync(path, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    }
  }
});

test("applications for a text file come with names and pictures, the default first", async () => {
  const { apps } = await request(app.page, "shell.openWithApps", items("说明.txt"));
  expect(apps.map((app) => app.default)).toEqual(apps.map((_, index) => index === 0));
  expect(new Set(apps.map((app) => app.id)).size).toBe(apps.length);
  for (const app of apps) expect(app.name).not.toBe("");
  expect(apps.some((app) => app.icon?.startsWith("data:image/png;base64,"))).toBe(true);
});

test("each kind of item offers what Windows can do with it", async () => {
  expect(await actions("样片")).toEqual(["openTerminal", "openTerminalAsAdministrator"]);
  expect(await actions("照片.jpg")).toContain("setAsWallpaper");
  expect(await actions("系统.iso")).toContain("mount");
  expect(await actions("程序.exe")).toContain("runAsAdministrator");
  expect(await actions("无扩展名")).toEqual(["chooseApp"]);
  expect(await actions("说明.txt", "样片")).toEqual([]);
});

test("a name without an extension never means the program next to it", async () => {
  writeFileSync(join(folder, "README.cmd"), "@echo x> ran.txt\r\n");
  const sent = request(app.page, "shell.open", { ...items("README"), app: null });
  expect(await refused(sent)).toContain("notFound");
  await new Promise((done) => setTimeout(done, 1500));
  expect(existsSync(join(folder, "ran.txt"))).toBe(false);
});

test("what does not apply is refused and says why", async () => {
  const { page } = app;
  const mount = { action: "mount" as const, ...items("说明.txt") };
  expect(await refused(request(page, "shell.performAction", mount))).toContain("unsupported");
  expect(await refused(request(page, "shell.share", items("样片")))).toContain("unsupported");
  expect(await refused(request(page, "shell.open", { ...items("没有.txt"), app: null }))).toContain(
    "notFound",
  );
  expect(await refused(request(page, "shell.showInExplorer", items("没有.txt")))).toContain(
    "notFound",
  );
});
