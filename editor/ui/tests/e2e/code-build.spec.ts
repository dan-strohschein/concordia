// Build & Reload end to end (ADR-0384; M18 18.22): a code tab in a script module's crate builds
// it with ⌘B, underlines the compiler's errors and lists them (a click jumps to the line), saves
// before building, and reports a good build. The crate is a tiny standalone one (a plain WASM core
// module, so the engine says it can't load it: the build itself is what's under test).
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { expect, test } from "./engine";

test.use({ sections: '[[scripts.module]]\nkind = "wasm"\npath = "build/tiny.wasm"\nsource = "scripts/tiny"\n' });

const LIB = "scripts/tiny/src/lib.rs";
const mod = process.platform === "darwin" ? "Meta" : "Control";
const CARGO =
  '[package]\nname = "tiny"\nversion = "0.1.0"\nedition = "2021"\n\n[lib]\ncrate-type = ["cdylib"]\n\n[workspace]\n';

test("cmd_b_builds_the_module_shows_errors_and_reports_a_good_build", async ({ page, engine }) => {
  test.setTimeout(180_000);
  mkdirSync(join(engine.dir, "scripts/tiny/src"), { recursive: true });
  writeFileSync(join(engine.dir, "scripts/tiny/Cargo.toml"), CARGO);
  writeFileSync(join(engine.dir, LIB), "pub fn speed() -> f32 {\n    missing_value\n}\n");

  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const files = page.getByRole("tree", { name: "Project files" });
  await files.getByText("lib.rs", { exact: true }).dblclick();
  const bar = page.getByRole("region", { name: "Build and reload" }).or(page.getByLabel("Build and reload"));
  await expect(bar).toContainText("⌘B builds build/tiny.wasm");
  const code = page.getByLabel(`Code: ${LIB}`).locator(".cm-content");
  await code.click();

  await page.keyboard.press(`${mod}+b`);
  await expect(bar).toContainText("Build failed: 1 error", { timeout: 120_000 });
  await expect(page.locator(".cm-lintRange-error")).toHaveCount(1);
  await page.keyboard.press(`${mod}+Home`);
  await bar.getByRole("button", { name: /scripts\/tiny\/src\/lib\.rs:2:5/ }).click();
  await expect(page.getByLabel("Code status")).toContainText("Ln 2, Col 5");

  // Fix it: ⌘B saves first, then builds.
  await page.keyboard.press(`${mod}+a`);
  await page.keyboard.type("pub fn speed() -> f32 { 4.0 }\n");
  await page.keyboard.press(`${mod}+b`);
  await expect(bar).toContainText("Built, but not reloaded", { timeout: 120_000 });
  await expect(page.locator(".cm-lintRange-error")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Close lib.rs", exact: true })).toBeAttached();
  expect(existsSync(join(engine.dir, "build/tiny.wasm"))).toBe(true);
});
