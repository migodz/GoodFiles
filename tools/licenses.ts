// Fails when a package that ships with the interface has a licence outside this list.
// Rust packages are checked by `cargo deny`, see deny.toml.
import { execSync } from "node:child_process";

const ALLOWED = new Set(["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "OFL-1.1"]);

const found: Record<string, { name: string }[]> = JSON.parse(
  execSync("pnpm licenses list --prod --json", { encoding: "utf8" }),
);
const refused = Object.entries(found).filter(([licence]) => !ALLOWED.has(licence));
for (const [licence, packages] of refused) {
  process.stderr.write(`${licence}: ${packages.map((item) => item.name).join(", ")}\n`);
}
process.exitCode = refused.length > 0 ? 1 : 0;
