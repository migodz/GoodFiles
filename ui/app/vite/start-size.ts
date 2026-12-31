// Fails the build when the code that has to be read before the window can show anything grows
// too large. See "启动代码的大小" in docs/architecture/performance.md.
import type { Plugin } from "vite";

interface Chunk {
  fileName: string;
  isEntry: boolean;
  code: string;
  /** Files that are loaded together with this one. */
  imports: readonly string[];
  modules: Readonly<Record<string, { renderedLength: number }>>;
}

/** The entry and everything that it imports, apart from what is imported later on. */
export function startChunks(chunks: readonly Chunk[]): Chunk[] {
  const byName = new Map(chunks.map((chunk) => [chunk.fileName, chunk]));
  const found = new Set(chunks.filter(({ isEntry }) => isEntry));
  for (const chunk of found) {
    for (const name of chunk.imports) {
      const next = byName.get(name);
      if (next) found.add(next);
    }
  }
  return [...found];
}

/** `features/folder`, `react-dom` and so on. */
function partOf(id: string): string {
  const [, name] = /.*\/node_modules\/((?:@[^/]+\/)?[^/]+)/.exec(id) ?? [];
  if (name) return name;
  const [, part] = /\/ui\/((?:app\/src\/features|app\/src|packages)\/[^/]+)/.exec(id) ?? [];
  return part?.replace("app/src/", "") ?? "other";
}

export function largestParts(chunks: readonly Chunk[], count: number): [string, number][] {
  const sizes = new Map<string, number>();
  for (const { modules } of chunks) {
    for (const [id, { renderedLength }] of Object.entries(modules)) {
      const part = partOf(id);
      sizes.set(part, (sizes.get(part) ?? 0) + renderedLength);
    }
  }
  return [...sizes].toSorted((a, b) => b[1] - a[1]).slice(0, count);
}

const kB = (bytes: number) => `${(bytes / 1000).toFixed(1)} kB`;

export function startSize({ limit }: { limit: number }): Plugin {
  return {
    name: "goodfiles:start-size",
    apply: "build",
    generateBundle(_, bundle) {
      const chunks = Object.values(bundle).filter((file) => file.type === "chunk");
      const start = startChunks(chunks);
      const size = start.reduce((sum, { code }) => sum + Buffer.byteLength(code), 0);
      if (size <= limit) {
        this.info(`The interface starts with ${kB(size)} of at most ${kB(limit)}`);
        return;
      }
      const parts = largestParts(start, 12).map(([part, bytes]) => `  ${kB(bytes)}  ${part}`);
      this.error(
        `The interface starts with ${kB(size)}, more than ${kB(limit)}. Load what is not on ` +
          `screen at the start with later(), see ui/app/src/core/later.tsx. ` +
          `Largest parts, before they are made smaller:\n${parts.join("\n")}`,
      );
    },
  };
}
