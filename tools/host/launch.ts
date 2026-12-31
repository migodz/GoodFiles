// Starts the real application and connects to its page.
import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { type Browser, chromium, type Page } from "@playwright/test";
import type { Commands } from "../../ui/packages/contracts/src/generated.ts";

export interface RunningApp {
  page: Page;
  pid: number;
  /** Folder that this run uses for settings, caches and WebView2 data. */
  data: string;
  /** Closes all windows and waits until the process has ended. */
  close(): Promise<void>;
}

export interface LaunchOptions {
  exe: string;
  folder?: string;
  /** Further arguments. */
  args?: string[];
  /** Keeps the data folder of an earlier run, to measure a second start. */
  data?: string;
  env?: Record<string, string>;
  /** Called as soon as the process exists, before it has a window. */
  onSpawn?: (pid: number) => void;
}

/** Path of the built application; `GOODFILES_EXE` replaces it. */
export const appPath = (): string =>
  process.env.GOODFILES_EXE ?? join(import.meta.dirname, "../../target/release/goodfiles.exe");

export const newDataFolder = (): string => mkdtempSync(join(tmpdir(), "goodfiles-"));

const freePort = () =>
  new Promise<number>((resolve, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      server.close(() => resolve(port));
    });
  });

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Deletes a folder that a test made. The processes of WebView2 end up to about a second after
 * the application and keep files open until then. `maxRetries` does not help: `rmSync` of
 * Node 24 reports EPERM at once on Windows.
 */
export async function removeFolder(path: string): Promise<void> {
  // From the first failure on: deleting 100,000 files takes longer than the processes need to end.
  let deadline: number | undefined;
  for (;;) {
    try {
      return rmSync(path, { recursive: true, force: true });
    } catch (error) {
      deadline ??= Date.now() + 10_000;
      if (Date.now() > deadline) throw error;
      await pause(200);
    }
  }
}

/** What the application wrote before it gave up, if it did. */
function errorLog(data: string): string {
  const file = join(data, "error.log");
  return existsSync(file) ? readFileSync(file, "utf8") : "no error.log";
}

async function connect(port: number, app: ChildProcess, data: string): Promise<Browser> {
  const deadline = Date.now() + 30_000;
  for (;;) {
    if (app.exitCode !== null) {
      throw new Error(`The application ended with ${app.exitCode}: ${errorLog(data)}`);
    }
    try {
      return await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 2000 });
    } catch (error) {
      if (Date.now() > deadline) {
        app.kill();
        throw new Error(`No connection to the page: ${errorLog(data)}`, { cause: error });
      }
      await pause(50);
    }
  }
}

/** The interface numbers its requests from 1; these stay apart. */
let lastRequest = 1_000_000_000;

/** Sends a command from the page, past the interface, and waits for the answer. */
export const request = <M extends keyof Commands>(
  page: Page,
  method: M,
  params: Commands[M]["params"],
): Promise<Commands[M]["result"]> =>
  page.evaluate(
    ([id, name, values]) => {
      interface WebView extends EventTarget {
        postMessage(message: unknown): void;
      }
      const { webview } = (globalThis as unknown as { chrome: { webview: WebView } }).chrome;
      return new Promise<Commands[M]["result"]>((resolve, reject) => {
        const listen = (event: Event) => {
          const { data } = event as MessageEvent;
          if (data.id !== id) return;
          webview.removeEventListener("message", listen);
          if (data.error) reject(new Error(data.error.code));
          else resolve(data.result);
        };
        webview.addEventListener("message", listen);
        webview.postMessage({ id, method: name, params: values });
      });
    },
    [++lastRequest, method, params] as const,
  );

/** Starts the application once more beside a running one, and waits until that start has ended. */
export function startAgain(exe: string, data: string, args: string[]): Promise<number | null> {
  const env = { ...process.env, GOODFILES_DATA: data };
  const app = spawn(exe, args, { stdio: "ignore", timeout: 15_000, env });
  return new Promise((resolve, reject) => {
    app.once("error", reject);
    app.once("exit", (code) => resolve(code));
  });
}

export async function launch(options: LaunchOptions): Promise<RunningApp> {
  // Release builds look nowhere else, see `Pages::find` in crates/app.
  const pages = join(dirname(options.exe), "ui");
  if (!existsSync(join(pages, "index.html"))) {
    throw new Error(`No interface in ${pages}. Run "pnpm build" and copy ui/app/dist there.`);
  }
  const port = await freePort();
  const data = options.data ?? newDataFolder();
  // One from an earlier start would explain the wrong failure.
  rmSync(join(data, "error.log"), { force: true });
  const args = [...(options.args ?? []), ...(options.folder ? [options.folder] : [])];
  const app = spawn(options.exe, args, {
    stdio: "ignore",
    env: {
      ...process.env,
      ...options.env,
      GOODFILES_DATA: data,
      GOODFILES_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  });
  if (app.pid !== undefined) options.onSpawn?.(app.pid);
  const ended = new Promise<void>((resolve) => app.once("exit", () => resolve()));
  const browser = await connect(port, app, data);
  const context = browser.contexts()[0];
  const page = context?.pages()[0] ?? (await context?.waitForEvent("page"));
  if (!page) throw new Error("The application has no page");
  const messages: string[] = [];
  page.on("console", (message) => messages.push(message.text()));
  page.on("pageerror", (error) => messages.push(String(error)));
  try {
    await page.getByRole("main").waitFor({ timeout: 20_000 });
  } catch (cause) {
    const shown = await page.content().catch(() => "");
    app.kill();
    const details = [page.url(), ...messages, shown.slice(0, 2000), errorLog(data)];
    throw new Error(`The interface did not appear:\n${details.join("\n")}`, { cause });
  }
  if (app.pid === undefined) throw new Error("The application did not start");
  return {
    page,
    pid: app.pid,
    data,
    async close() {
      const others = page
        .context()
        .pages()
        .some((other) => other !== page);
      // The page can be gone before the answer arrives.
      await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
      // Another window keeps the application running.
      if (others) await startAgain(options.exe, data, ["--quit"]);
      const closed = await Promise.race([ended.then(() => true), pause(5000).then(() => false)]);
      if (!closed) {
        app.kill();
        throw new Error("The application did not close within 5 seconds");
      }
      if (app.exitCode !== 0) {
        throw new Error(`The application ended with ${app.exitCode}: ${errorLog(data)}`);
      }
      if (!options.data) await removeFolder(data);
    },
  };
}
