// Review images for M18's screen-by-screen restyle (not goldens: font rendering differs by machine).
// Written to target/m18/<step>/<name>.png for the author to approve on the theme lab canvas.
import { join } from "node:path";

import type { Page } from "@playwright/test";

import { REPO } from "./engine";

/** Whether this run should write review images (`M18_REVIEW=1`). */
export const reviewing = process.env["M18_REVIEW"] === "1";

/** Saves the page as `target/m18/<step>/<name>.png`. */
export async function review(page: Page, step: string, name: string): Promise<string> {
  if (!/^18\.\d+[a-z]?$/.test(step) || !/^[a-z0-9-]+$/.test(name))
    throw new RangeError(`bad review name ${step}/${name}`);
  const path = join(REPO, "target", "m18", step, `${name}.png`);
  await page.screenshot({ path });
  return path;
}
