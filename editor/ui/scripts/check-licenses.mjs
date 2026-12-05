// Fails when a production dependency's licence is not on the allowlist (`licenses.mjs`).
import { execFileSync } from "node:child_process";

import { rejected } from "./licenses.mjs";

const report = JSON.parse(execFileSync("pnpm", ["licenses", "list", "--prod", "--json"], { encoding: "utf8" }));
const bad = rejected(report);
if (bad.length > 0) {
  console.error(`Licences not on the allowlist (scripts/licenses.mjs):\n  ${bad.join("\n  ")}`);
  process.exit(1);
}
console.log("Licences: every production dependency is allowed.");
