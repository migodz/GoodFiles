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
  /**
   * Lets go of all pages, and returns a way to evaluate an expression in the only one there is.
   * Playwright makes every page that it holds believe that it has the focus. Chromium then
   * draws the page as if it were on the screen, so it never counts as hidden.
   */
  detach(): Promise<Evaluate>;
  /**
   * Connects once more after a process of WebView2 has ended, and waits for the interface.
   * `page` is the new page from then on. The connection of a page that has crashed stays dead.
   */
  reconnect(): Promise<Page>;
  /** Closes the window, ends the application and waits until its process is gone. */
  close(): Promise<void>;
}

/** Evaluates an expression in a page, waits for its promise and returns the plain value. */
export type Evaluate = (expression: string) => Promise<unknown>;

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

/** A connection for one expression, which changes nothing about the page. */
async function evaluateIn(address: string, expression: string): Promise<unknown> {
  const socket = new WebSocket(address);
  try {
    const answer = await new Promise<string>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`No answer to ${expression}`)), 10_000);
      const settle = (use: () => void) => {
        clearTimeout(timer);
        use();
      };
      socket.addEventListener("open", () => {
        const params = { expression, awaitPromise: true, returnByValue: true };
        socket.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params }));
      });
      socket.addEventListener("message", ({ data }) => settle(() => resolve(String(data))));
      const lost = () => settle(() => reject(new Error("The page is gone")));
      socket.addEventListener("error", lost);
      socket.addEventListener("close", lost);
    });
    const { result, error } = JSON.parse(answer);
    if (error || result.exceptionDetails) throw new Error(answer);
    return result.result.value;
  } finally {
    socket.close();
  }
}

async function onlyPage(port: number): Promise<Evaluate> {
  const deadline = Date.now() + 5000;
  for (;;) {
    const answer = await fetch(`http://127.0.0.1:${port}/json/list`);
    const targets: { type: string; webSocketDebuggerUrl: string }[] = await answer.json();
    const [page, ...others] = targets.filter((target) => target.type === "page");
    if (page && others.length === 0) {
      return (expression) => evaluateIn(page.webSocketDebuggerUrl, expression);
    }
    // The page of a closed window can stay in the list for a moment.
    if (Date.now() > deadline) throw new Error(`Not one page: ${JSON.stringify(targets)}`);
    await pause(50);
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

/** Collects the events of one name that reach a page from now on, for `heard`. */
export const listen = (page: Page, name: string) =>
  page.evaluate((wanted) => {
    const scope = globalThis as unknown as {
      chrome: { webview: EventTarget };
      heard: unknown[];
    };
    scope.heard = [];
    scope.chrome.webview.addEventListener("message", (event) => {
      const { data: message } = event as MessageEvent;
      if (message.event === wanted) scope.heard.push(message.data);
    });
  }, name);

export const heard = (page: Page) =>
  page.evaluate(() => (globalThis as unknown as { heard: unknown[] }).heard);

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
  let browser = await connect(port, app, data);
  const context = browser.contexts()[0];
  const page = context?.pages()[0] ?? (await context?.waitForEvent("page"));
  if (!context || !page) throw new Error("The application has no page");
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
  let detached = false;
  const closeWindow = async () => {
    const { page } = running;
    const context = page.context();
    // The application stays in the background with a new page. Versions that do not do so
    // end here and must not be started again.
    const others = context.pages().some((other) => other !== page);
    const stays = others
      ? Promise.resolve(true)
      : context.waitForEvent("page", { timeout: 5000 }).then(
          () => true,
          () => false,
        );
    // The page can be gone before the answer arrives.
    await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
    if (await Promise.race([ended.then(() => false), stays])) {
      await startAgain(options.exe, data, ["--quit"]);
    }
  };
  const running: RunningApp = {
    page,
    pid: app.pid,
    data,
    async detach() {
      detached = true;
      // This ends the connection, not the application.
      await browser.close();
      return onlyPage(port);
    },
    async reconnect() {
      const deadline = Date.now() + 30_000;
      for (;;) {
        const next = await connect(port, app, data);
        try {
          // Hidden and visible windows are the same here; a view that is gone has no page.
          const found = next.contexts()[0]?.pages()[0];
          if (!found) throw new Error("There is no page yet");
          await found.getByRole("main").waitFor({ state: "attached", timeout: 3000 });
          browser = next;
          running.page = found;
          return found;
        } catch (cause) {
          await next.close().catch(() => undefined);
          if (Date.now() > deadline) {
            throw new Error(`The interface did not come back: ${errorLog(data)}`, { cause });
          }
          await pause(100);
        }
      }
    },
    async close() {
      if (detached) await startAgain(options.exe, data, ["--quit"]);
      else await closeWindow();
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
  return running;
}
