import { defineConfig } from "vitest/config";

export default defineConfig({
  define: { __MOCK__: "true" },
  test: { include: ["ui/**/*.test.{ts,tsx}", "{tools,installer}/**/*.test.ts"] },
});
