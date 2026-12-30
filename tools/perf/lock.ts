import { createServer } from "node:net";

const NAME = process.platform === "win32" ? "\\\\.\\pipe\\goodfiles-perf" : "\0goodfiles-perf";

/**
 * Lets one measurement run at a time on this computer: two of them would slow each other.
 * Windows frees the lock when the process ends, however it ends.
 */
export async function takePerfLock(waitMs: number): Promise<() => void> {
  const deadline = Date.now() + waitMs;
  for (;;) {
    const server = createServer();
    const taken = await new Promise<boolean>((resolve) => {
      server.once("error", () => resolve(false));
      server.listen(NAME, () => resolve(true));
    });
    if (taken) return () => server.close();
    if (Date.now() > deadline) throw new Error("Another measurement is running");
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
}
