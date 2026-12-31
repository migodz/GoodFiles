/** Writes the icon of the application. Run `node tools/icon/build.ts` after a change to it. */

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { draw } from "./draw.ts";
import { writeIcon } from "./ico.ts";

const file = join(import.meta.dirname, "../../crates/app/assets/goodfiles.ico");
mkdirSync(dirname(file), { recursive: true });
writeFileSync(file, writeIcon(draw()));
