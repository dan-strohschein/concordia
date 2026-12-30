// Test fixture: a headless engine on a temporary copy of the example project, plus an "agent"
// API connection for setting up scenes and checking results from outside the editor.
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { appendFileSync, cpSync, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { test as base } from "@playwright/test";

import { EngineClient, websocketTransport } from "../../src/api/client";
import { mergeDdc } from "./ddc";

const repo = resolve(import.meta.dirname, "../../../..");
/**
 * `CONCORDIA_E2E_HOST=editor`: the engine is the built editor app's own (a window opens per test),
 * not `concordia headless`, so a difference between the two shows.
 */
const IN_EDITOR = process.env["CONCORDIA_E2E_HOST"] === "editor";
const EDITOR_APP = join(repo, "editor/src-tauri/target/debug/concordia-editor");
/** Compiled shaders and bakes shared by every test's engine (each project copy starts without one). */
const SHARED_DDC = join(repo, "target/e2e-ddc");

export interface Engine {
  /** `ws://…?token=…` for the editor page. */
  url: string;
  /** An agent connection (`agent:test#1`). */
  agent: EngineClient;
  /** Ids of entities by Name in the edit world. */
  idsByName: () => Promise<Record<string, string>>;
  /** The temporary project folder. */
  dir: string;
}

async function waitForFile(path: string, ms: number): Promise<void> {
  const start = Date.now();
  while (!existsSync(path)) {
    if (Date.now() - start > ms) throw new Error(`no ${path} after ${ms} ms`);
    await new Promise((r) => setTimeout(r, 50));
  }
}

/** The project an engine starts on: an example folder and the scene it opens. */
export interface ProjectChoice {
  /** A folder under `examples/`. */
  example: string;
  /** The scene opened first (project-relative). */
  scene: string;
  /** A fixture scene copied over `scene` first (under `tests/fixtures/scenes`). */
  fixtureScene?: string;
}

/** The physics stack with the light pre-gate scene (most editor tests). */
const STACK: ProjectChoice = {
  example: "m1-physics-stack",
  scene: "scenes/stack.scene.ron",
  fixtureScene: "stack.scene.ron",
};

export const test = base.extend<{ engine: Engine; studio: boolean; sections: string; project: ProjectChoice }>({
  /** Add Agent Studio to the project (`concordia studio init`) before the engine starts. */
  studio: [false, { option: true }],
  /** `concordia.toml` sections added to the example's (e.g. "[cloth]\n"). */
  sections: ["", { option: true }],
  /** The example project and scene (default: the physics stack). */
  project: [STACK, { option: true }],
  // Its own limit: with no shaders cached, the warm-up capture below can outlast a test's 60 s.
  engine: [
    async ({ studio, sections, project }, use) => {
      const dir = mkdtempSync(join(tmpdir(), "concordia-e2e-"));
      // Skip local engine state (a stale connection file would be read before ours is written).
      cpSync(join(repo, "examples", project.example), dir, {
        recursive: true,
        filter: (source) => !source.split(/[\\/]/).includes(".concordia"),
      });
      // The editor tests use the light pre-gate scene: the gate scene (16 lights, shadows, a sky) is
      // tuned for render checks and costs CI's virtual GPU seconds per frame, which delays every call.
      if (project.fixtureScene !== undefined)
        cpSync(join(import.meta.dirname, "../fixtures/scenes", project.fixtureScene), join(dir, project.scene));
      mergeDdc(SHARED_DDC, join(dir, ".concordia/ddc"));
      if (sections !== "") appendFileSync(join(dir, "concordia.toml"), `\n${sections}`);
      const binary = join(repo, "target/debug/concordia");
      if (studio) execFileSync(binary, ["studio", "init", "--project", dir], { stdio: "ignore" });
      const child: ChildProcess = IN_EDITOR
        ? spawn(EDITOR_APP, ["--project", dir], { stdio: "ignore" })
        : spawn(binary, ["headless", "--ws", "--port", "0", "--project", dir], { stdio: "ignore" });
      try {
        const file = join(dir, ".concordia/headless.json");
        await waitForFile(file, 20_000);
        const info = JSON.parse(readFileSync(file, "utf8")) as { url: string; token: string };
        const url = `${info.url}/?token=${info.token}`;
        const agent = new EngineClient(await websocketTransport(url));
        await agent.call("session.open", { client: "e2e-agent", actor: "agent:test#1" });
        await agent.call("scene.open", { path: project.scene });
        // The first capture builds the renderer's pipelines (with the shared DDC warm, ~4 s in a debug
        // build on an M3 Pro; cold, ~20 s of slangc) and the engine serves calls one at a time; do it
        // now, with room to finish, so it never lands inside a test's live window.
        const warm = new EngineClient(await websocketTransport(url), { timeoutMs: 120_000 });
        await warm.call("session.open", { client: "e2e-warmup", actor: "agent:test#1" });
        await warm.call("capture.screenshot", { width: 64, height: 64 });
        warm.close();
        const idsByName = async () => {
          const result = await agent.call<{ rows: { id: string; components: { Name?: string } }[] }>("query.run", {
            with: ["Name"],
            limit: 1000,
          });
          return Object.fromEntries(result.rows.map((r) => [r.components.Name ?? r.id, r.id]));
        };
        await use({ url, agent, idsByName, dir });
        agent.close();
      } finally {
        child.kill();
        mergeDdc(join(dir, ".concordia/ddc"), SHARED_DDC);
        rmSync(dir, { recursive: true, force: true });
      }
    },
    { timeout: 180_000 },
  ],
});

export const expect = test.expect;

/** The repository's root (for fixtures outside the example). */
export const REPO = repo;
