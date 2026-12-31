import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { icons } from "./vite/icons.ts";
import { messages } from "./vite/messages.ts";
import { startSize } from "./vite/start-size.ts";

// `vite build` makes the interface that ships. `vite build --mode mock` also includes the
// sample data, so that the interface runs in any browser without the host.
export default defineConfig(({ mode }) => ({
  plugins: [
    react(),
    messages(),
    icons({ strict: mode !== "production" }),
    mode === "production" && startSize({ limit: 420_000 }),
  ],
  define: { __MOCK__: JSON.stringify(mode !== "production") },
  build: {
    outDir: mode === "mock" ? "dist-mock" : "dist",
    target: "esnext",
    assetsInlineLimit: 0,
    // What is read later needs its style sheets listed. Listing its scripts as well would make
    // the start larger and gain little, because they are read from this computer.
    modulePreload: {
      polyfill: false,
      resolveDependencies: (_, files, { hostType }) =>
        hostType === "html" ? files : files.filter((file) => file.endsWith(".css")),
    },
  },
  server: { port: 5173, strictPort: true },
  preview: { port: 4173, strictPort: true },
}));
