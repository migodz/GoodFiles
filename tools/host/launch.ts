// Starts the real application and connects to its page.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { type Browser, chromium, type Page } from "@playwright/test";

export interface RunningApp {
  page: Page;
  /** Folder that this run uses for settings, caches and WebView2 data. */
  data: string;
  /** Closes the window and waits until the process has ended. */
  close(): Promise<void>;
}

export interface LaunchOptions {
  exe: string;
  folder?: string;
  /** Keeps the data folder of an earlier run, to measure a second start. */
  data?: string;
  env?: Record<string, string>;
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

async function connect(port: number, app: ChildProcess): Promise<Browser> {
  const deadline = Date.now() + 30_000;
  for (;;) {
    if (app.exitCode !== null) throw new Error(`The application ended with ${app.exitCode}`);
    try {
      return await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 2000 });
    } catch (error) {
      if (Date.now() > deadline) throw error;
      await pause(50);
    }
  }
}

export async function launch(options: LaunchOptions): Promise<RunningApp> {
  const port = await freePort();
  const data = options.data ?? newDataFolder();
  const app = spawn(options.exe, options.folder ? [options.folder] : [], {
    stdio: "ignore",
    env: {
      ...process.env,
      ...options.env,
      GOODFILES_DATA: data,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  });
  const ended = new Promise<void>((resolve) => app.once("exit", () => resolve()));
  const browser = await connect(port, app);
  const context = browser.contexts()[0];
  const page = context?.pages()[0] ?? (await context?.waitForEvent("page"));
  if (!page) throw new Error("The application has no page");
  await page.locator("#root > *").first().waitFor();
  return {
    page,
    data,
    async close() {
      await page
        .evaluate(() => {
          const { chrome } = globalThis as unknown as {
            chrome: { webview: { postMessage(message: unknown): void } };
          };
          chrome.webview.postMessage({
            id: 0,
            method: "app.windowAction",
            params: { action: "close" },
          });
        })
        .catch(() => undefined);
      const closed = await Promise.race([ended.then(() => true), pause(5000).then(() => false)]);
      if (!closed) {
        app.kill();
        throw new Error("The application did not close within 5 seconds");
      }
      if (!options.data) {
        rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
      }
    },
  };
}
