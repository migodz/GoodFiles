// What the properties show and change. Everything happens to files that this test makes, and to
// a virtual disk that it also makes, only on the machines of the continuous integration.
import { execFileSync } from "node:child_process";
import {
  closeSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { DriveRemoval, Shortcut } from "../../ui/packages/contracts/src/generated.ts";
import { appPath, launch, newDataFolder, type RunningApp, request } from "./launch";
import { encoded } from "./windows";

const data = newDataFolder();
const picture = join(import.meta.dirname, "../../crates/shell/src/testing/pixel.jpg");
let folder: string;
let app: RunningApp;

const item = (name: string) => ({ kind: "path" as const, path: join(folder, name) });

const code = (sent: Promise<unknown>) =>
  sent.then(
    () => "",
    (error: Error) => error.message,
  );

const powershell = (script: string): string =>
  execFileSync("powershell.exe", encoded(`$ErrorActionPreference = 'Stop'\n${script}`), {
    encoding: "utf8",
    windowsHide: true,
    timeout: 50_000,
  }).trim();

/** Keeps the events of one name in the page, from now on. */
const listen = (name: string) =>
  app.page.evaluate((name) => {
    interface Host {
      chrome: { webview: EventTarget };
      heard: Record<string, unknown[]>;
    }
    const host = globalThis as unknown as Host;
    const heard: unknown[] = [];
    host.heard = { ...host.heard, [name]: heard };
    host.chrome.webview.addEventListener("message", (event) => {
      const { data } = event as MessageEvent;
      if (data.event === name) heard.push(data.data);
    });
  }, name);

const heard = <T>(name: string): Promise<T[]> =>
  app.page.evaluate(
    (name) => (globalThis as unknown as { heard: Record<string, T[]> }).heard[name] ?? [],
    name,
  );

const diskpart = (...lines: string[]) => {
  const script = join(folder, "diskpart.txt");
  writeFileSync(script, `${lines.join("\r\n")}\r\n`);
  execFileSync("diskpart.exe", ["/s", script], { windowsHide: true, timeout: 50_000 });
};

/** A mounted virtual disk with a letter. */
const makeDisk = (image: string, system: string, label: string) =>
  diskpart(
    `create vdisk file="${image}" maximum=64`,
    `select vdisk file="${image}"`,
    "attach vdisk",
    "create partition primary",
    `format fs=${system} quick label=${label}`,
    "assign",
  );

test.beforeAll(async () => {
  // The folder for temporary files can have a short name, which Windows gives back in full.
  folder = realpathSync.native(mkdtempSync(join(tmpdir(), "goodfiles-facts-")));
  mkdirSync(join(folder, "资料"));
  writeFileSync(join(folder, "资料", "a.bin"), Buffer.alloc(5000));
  writeFileSync(join(folder, "说明.txt"), "text");
  copyFileSync(picture, join(folder, "照片.jpg"));
  copyFileSync(picture, join(folder, "照片 2.jpg"));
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

test("the owner and the levels of access are known", async () => {
  const rights = await request(app.page, "shell.permissions", { item: item("说明.txt") });
  expect(rights.owner).not.toBeNull();
  expect(rights.canChange).toBe(true);
  expect(rights.entries.some((entry) => entry.allow && entry.rights === "fullControl")).toBe(true);
});

test("details of several pictures are changed together, and other files are left alone", async () => {
  const { page } = app;
  const items = [item("照片.jpg"), item("照片 2.jpg")];
  const details = [
    { field: "title" as const, value: "标题" },
    { field: "keywords" as const, value: ["海", "日落"] },
    { field: "rating" as const, value: 4 },
  ];
  const { failures } = await request(page, "shell.setFileDetails", {
    items: [...items, item("说明.txt")],
    details,
  });
  expect(failures.map((failure) => [failure.code, failure.path])).toEqual([
    ["unsupported", item("说明.txt").path],
  ]);
  const both = await request(page, "shell.fileDetails", { items });
  expect(both.mixed).toEqual([]);
  expect(both.details).toEqual(expect.arrayContaining(details));

  const other = { items: [item("照片.jpg")], details: [{ field: "title" as const, value: "一" }] };
  await request(page, "shell.setFileDetails", other);
  const mixed = await request(page, "shell.fileDetails", { items });
  // Windows also writes the title of a picture to the field that it reads as the subject.
  expect(mixed.mixed).toEqual(["title", "subject"]);
  expect(mixed.details[0]).toEqual({ field: "title", value: "一" });
  // Nothing is left of the copies.
  expect(readdirSync(folder).filter((name) => name.startsWith("~"))).toEqual([]);
});

test("a shortcut keeps its icon when it is changed", async () => {
  const link = item("快捷方式.lnk");
  const target = join(folder, "说明.txt");
  const first = join(folder, "plain.txt");
  writeFileSync(first, "text");
  // Windows Script Host knows only the characters of the system language, which may be English.
  const plain = join(folder, "plain.lnk");
  const script = `$link = (New-Object -ComObject WScript.Shell).CreateShortcut('${plain}')`;
  powershell(`${script}
$link.TargetPath = '${first}'
$link.IconLocation = 'shell32.dll,3'
$link.Save()`);
  renameSync(plain, link.path);
  const { page } = app;
  const before = await request(page, "shell.shortcut", { item: link });
  expect(before.target).toBe(first);
  const shortcut: Shortcut = {
    ...before,
    target,
    arguments: "--a",
    comment: "说明",
    window: "maximized",
  };
  await request(page, "shell.setShortcut", { item: link, shortcut });
  expect(await request(page, "shell.shortcut", { item: link })).toEqual(shortcut);
  copyFileSync(link.path, plain);
  expect(powershell(`${script}\n$link.IconLocation`)).toBe("shell32.dll,3");
  const text = { item: item("说明.txt") };
  expect(await code(request(page, "shell.shortcut", text))).toContain("unsupported");
});

test("new document types have names, and templates that exist", async () => {
  const { types } = await request(app.page, "shell.newFileTypes", {});
  expect(types.map((type) => type.extension)).toContain(".txt");
  for (const { extension, label, template } of types) {
    expect(label, extension).not.toBe("");
    if (template !== null) expect(existsSync(template), template).toBe(true);
  }
});

test("what Windows cannot give is an answer and not a failure", async () => {
  const { page } = app;
  const { versions } = await request(page, "shell.versions", { item: item("说明.txt") });
  expect(versions).toEqual([]);
  const { paths } = await request(page, "shell.quickAccess", {});
  for (const path of paths) expect(existsSync(path), path).toBe(true);
});

test("the drive with Windows is neither ejected nor disconnected", async () => {
  const { page } = app;
  const path = `${process.env.SystemDrive}\\`;
  expect(await code(request(page, "shell.eject", { path }))).toContain("unsupported");
  const disconnect = request(page, "shell.disconnectDrive", { path, force: false });
  expect(await code(disconnect)).toContain("unsupported");
});

test("a virtual disk stays while a file on it is open, and goes afterwards", async () => {
  test.skip(!process.env.CI, "Makes a virtual disk, which only the continuous integration may do");
  const { page } = app;
  const image = join(folder, "disk.vhd");
  makeDisk(image, "ntfs", "GFTEST");
  const attached = () => powershell(`(Get-DiskImage -ImagePath '${image}').Attached`);
  try {
    const letter = powershell("(Get-Volume -FileSystemLabel GFTEST).DriveLetter");
    const path = `${letter}:\\`;
    await request(page, "shell.renameDrive", { path, label: "新名称" });
    const label = `[int[]][char[]](Get-Volume -DriveLetter ${letter}).FileSystemLabel -join ','`;
    expect(powershell(label)).toBe([..."新名称"].map((sign) => sign.charCodeAt(0)).join(","));

    await listen("shell.driveRemoval");
    const phases = async () =>
      (await heard<DriveRemoval>("shell.driveRemoval"))
        .filter((event) => event.path === path)
        .map((event) => event.phase);
    const open = openSync(`${path}a.txt`, "w");
    try {
      const busy = await request(page, "shell.eject", { path: image });
      expect(busy.ejected).toBe(false);
      // This process holds the file.
      expect(busy.blockers.map((app) => app.processId)).toContain(process.pid);
    } finally {
      closeSync(open);
    }
    expect(attached()).toBe("True");
    await expect.poll(phases).toEqual(["requested", "failed"]);

    const free = await request(page, "shell.eject", { path: image });
    expect(free).toEqual({ ejected: true, blockers: [] });
    expect(attached()).toBe("False");
    await expect.poll(phases).toEqual(["requested", "failed", "requested", "removed"]);
  } finally {
    if (attached() === "True") diskpart(`select vdisk file="${image}"`, "detach vdisk");
  }
});

// Such a drive has no permissions, no named streams, and no way to replace a file in one step.
test("details are changed on a removable format, and a full disk leaves the file", async () => {
  test.skip(!process.env.CI, "Makes a virtual disk, which only the continuous integration may do");
  const { page } = app;
  const image = join(folder, "exfat.vhd");
  makeDisk(image, "exfat", "GFEXFAT");
  try {
    const letter = powershell("(Get-Volume -FileSystemLabel GFEXFAT).DriveLetter");
    const root = `${letter}:\\`;
    const path = `${root}照片.jpg`;
    copyFileSync(picture, path);
    const items = [{ kind: "path" as const, path }];
    const title = (value: string) => ({ items, details: [{ field: "title" as const, value }] });
    const changed = await request(page, "shell.setFileDetails", title("一"));
    expect(changed.failures).toEqual([]);
    const { details } = await request(page, "shell.fileDetails", { items });
    expect(details).toContainEqual({ field: "title", value: "一" });

    const free = powershell(`(Get-Volume -DriveLetter ${letter}).SizeRemaining`);
    execFileSync("fsutil.exe", ["file", "createnew", `${root}full.bin`, free]);
    const before = readFileSync(path);
    const { failures } = await request(page, "shell.setFileDetails", title("二"));
    expect(failures.map((failure) => [failure.code, failure.path])).toEqual([["diskFull", path]]);
    expect(readFileSync(path).equals(before)).toBe(true);
    expect(readdirSync(root).filter((name) => name.startsWith("~"))).toEqual([]);
  } finally {
    diskpart(`select vdisk file="${image}"`, "detach vdisk");
  }
});
