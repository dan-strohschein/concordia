// Entry point: connects to the engine and renders the editor. In the desktop shell the page starts
// first, on a loading screen, and gets the engine's URL from `engine_status` once it is up
// (M18 18.12); in a browser, from `?engine=`.
import { invoke } from "@tauri-apps/api/core";
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";

import { EngineClient, websocketTransport } from "./api/client";
import { EDITOR_CALL_TIMEOUT_MS, EditorSession } from "./engine/session";
import { Editor } from "./shell/Editor";
import { EngineLost } from "./shell/EngineLost";
import { browserStore, RecentProjects } from "./files/recent";
import { LoadingScreen } from "./shell/Loading";
import { tauriProjectShell } from "./shell/projectShell";
import { StartScreen } from "./shell/StartScreen";
import { shellProject, waitForEngine } from "./shell/startup";
import { applyTheme } from "./theme/applyTheme";
import "./theme/fonts";

declare global {
  interface Window {
    /** The engine's URL, `ws://127.0.0.1:<port>/?token=…`, for a page given one up front. */
    __CONCORDIA_ENGINE__?: string;
  }
}

function engineUrl(): string | undefined {
  return window.__CONCORDIA_ENGINE__ ?? new URLSearchParams(window.location.search).get("engine") ?? undefined;
}

function App() {
  const [url, setUrl] = useState(engineUrl);
  const [project] = useState(shellProject);
  const [session, setSession] = useState<EditorSession>();
  const [error, setError] = useState<string>();
  const [noProject, setNoProject] = useState(false);
  useEffect(() => {
    if (url !== undefined || project === undefined) return;
    let live = true;
    waitForEngine(() => invoke("engine_status")).then(
      (ready) => {
        if (!live) return;
        if (ready.state === "no_project") return setNoProject(true);
        window.__CONCORDIA_NATIVE__ = ready.native;
        window.__CONCORDIA_NATIVE_INPUT__ = ready.native_input;
        setUrl(ready.url);
      },
      (e: unknown) => live && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
    };
  }, [url, project]);
  useEffect(() => {
    if (url === undefined) return;
    websocketTransport(url)
      .then((t) => EditorSession.open(new EngineClient(t, { timeoutMs: EDITOR_CALL_TIMEOUT_MS })))
      .then(setSession, (e: unknown) => setError(String(e)));
  }, [url]);
  useEffect(() => {
    const bench = window.__CONCORDIA_BENCH__;
    if (session === undefined || url === undefined || bench === undefined) return;
    void import("./bench/driver").then((d) => d.runBench(url, bench.frames));
  }, [session, url]);
  const shell = tauriProjectShell();
  if (noProject && shell !== undefined)
    return <StartScreen shell={shell} recent={new RecentProjects(browserStore())} />;
  if (project !== undefined && session === undefined) return <LoadingScreen project={project} error={error} />;
  if (url === undefined) {
    return (
      <p style={{ color: "var(--c-plasma)", padding: 16 }}>
        No engine to connect to: open the editor from the native shell, or pass ?engine=ws://…
      </p>
    );
  }
  if (error) return <p style={{ color: "var(--c-plasma)", padding: 16 }}>{error}</p>;
  if (!session) return <p style={{ padding: 16, font: "13px system-ui" }}>Connecting…</p>;
  return (
    <>
      <EngineLost client={session.client} />
      <Editor session={session} />
    </>
  );
}

const root = document.getElementById("root");
if (root) {
  document.body.style.margin = "0";
  applyTheme(document.documentElement);
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
