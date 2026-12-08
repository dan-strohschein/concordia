// The Scene menu and its shortcuts (Godot's: ⌘N new, ⌘O open, ⌘S save, ⌘⇧S save as, ⌘Q quit),
// the dialogs they open, the window title, and the guard against closing with unsaved changes.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { EditorSession } from "../engine/session";
import { systemScenePicker } from "../files/browse";
import { PathDialog, type PathPrompt, UnsavedDialog } from "../files/dialogs";
import { browserStore, RecentScenes } from "../files/recent";
import { SceneFiles, type UnsavedChoice } from "../files/scenes";
import { windowTitle } from "../files/title";
import { baseName, type ProjectFile } from "../files/tree";
import type { Menu } from "./MenuBar";
import { isTyping } from "../ui/typing";
import { closeWindow, guardClose, setWindowTitle } from "./window";

interface Pending<T, R> {
  value: T;
  resolve: (result: R) => void;
}

/** A scene's display name from its path: "scenes/my_level.scene.ron" → "my_level". */
const sceneName = (path: string) => baseName(path).replace(/\.scene\.ron$/, "");

/** Asked before the window or project closes, ahead of the scene (the code tabs, ADR-0384). */
export interface CloseFirst {
  mayClose: () => Promise<boolean>;
  dirty: () => boolean;
}

export function useSceneMenu(session: EditorSession, first?: CloseFirst) {
  const before = useRef(first);
  useEffect(() => {
    before.current = first;
  });

  const [unsaved, setUnsaved] = useState<Pending<string, UnsavedChoice>>();
  const [prompt, setPrompt] = useState<Pending<PathPrompt, string | undefined>>();
  const [error, setError] = useState<string>();
  const [, setVersion] = useState(0);
  const dirty = useRef(false);
  const recent = useMemo(() => new RecentScenes(browserStore()), []);
  const browse = useMemo(() => systemScenePicker(), []);
  const files = useMemo(
    () => new SceneFiles(session, recent, (scene) => new Promise((resolve) => setUnsaved({ value: scene, resolve }))),
    [session, recent],
  );
  const mayCloseAll = useCallback(
    async () => (before.current === undefined || (await before.current.mayClose())) && (await files.mayClose()),
    [files],
  );
  const ask = (value: PathPrompt) => new Promise<string | undefined>((resolve) => setPrompt({ value, resolve }));
  const attempt = (work: () => Promise<unknown>) => {
    setError(undefined);
    work()
      .then(() => setVersion((v) => v + 1))
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  };

  const commands = {
    newScene: () =>
      attempt(async () => {
        const path = await ask({ title: "New Scene", initial: "scenes/new_scene.scene.ron", confirm: "Create" });
        if (path !== undefined) await files.newScene(path, sceneName(path));
      }),
    open: () =>
      attempt(async () => {
        const listing = await session.call<{ files: ProjectFile[] }>("project.files");
        const scenes = listing.files.filter((f) => f.kind === "scene").map((f) => f.path);
        const path = await ask({
          title: "Open Scene",
          initial: scenes[0] ?? "",
          suggestions: scenes,
          confirm: "Open",
          ...(browse === undefined ? {} : { browse }),
        });
        if (path !== undefined) await files.open(path);
      }),
    openPath: (path: string) => attempt(() => files.open(path)),
    /** Opens `path` for a scene tab; false if the user cancelled or it failed (the error shows). */
    switchTo: (path: string): Promise<boolean> => {
      setError(undefined);
      return files.open(path).then(
        (opened) => {
          setVersion((v) => v + 1);
          return opened;
        },
        (e: unknown) => {
          setError(e instanceof Error ? e.message : String(e));
          return false;
        },
      );
    },
    close: () => attempt(() => files.close()),
    save: () => attempt(() => files.save()),
    saveAs: () =>
      attempt(async () => {
        const current = await files.info();
        const path = await ask({
          title: "Save Scene As",
          initial: current?.path ?? "scenes/new_scene.scene.ron",
          confirm: "Save",
        });
        if (path !== undefined) await files.saveAs(path);
      }),
    quit: () =>
      attempt(async () => {
        if (await mayCloseAll()) closeWindow();
      }),
  };

  const { name, file } = useTitle(session, files, dirty);
  useEffect(() => guardClose(mayCloseAll, () => dirty.current || before.current?.dirty() === true), [mayCloseAll]);
  useShortcuts(commands);

  const recentPaths = recent.list();
  const menu: Menu = {
    label: "Scene",
    items: [
      { label: "New Scene…", shortcut: "⌘N", run: commands.newScene },
      { label: "Open Scene…", shortcut: "⌘O", run: commands.open },
      "separator",
      ...(recentPaths.length === 0
        ? [{ label: "No Recent Scenes", enabled: false, run: () => undefined }]
        : recentPaths.map((path) => ({ label: `Open Recent: ${path}`, run: () => commands.openPath(path) }))),
      "separator",
      { label: "Save Scene", shortcut: "⌘S", run: commands.save },
      { label: "Save Scene As…", shortcut: "⌘⇧S", run: commands.saveAs },
      { label: "Close Scene", run: commands.close },
      "separator",
      { label: "Quit", shortcut: "⌘Q", run: commands.quit },
    ],
  };

  const dialogs = (
    <>
      {unsaved && (
        <UnsavedDialog
          scene={unsaved.value}
          onChoose={(choice) => {
            setUnsaved(undefined);
            unsaved.resolve(choice);
          }}
        />
      )}
      {prompt && (
        <PathDialog
          prompt={prompt.value}
          onSubmit={(path) => {
            setPrompt(undefined);
            prompt.resolve(path);
          }}
          onCancel={() => {
            setPrompt(undefined);
            prompt.resolve(undefined);
          }}
        />
      )}
    </>
  );
  return {
    menu,
    dialogs,
    error,
    name,
    file,
    openScene: commands.openPath,
    switchScene: commands.switchTo,
    closeScene: commands.close,
    /** Whether the code tabs and the open scene may close: clean, saved, or let go by the user. */
    mayClose: mayCloseAll,
  };
}

/** Keeps the window title (and `dirty`) in step with the open scene; returns its name and file name. */
function useTitle(
  session: EditorSession,
  files: SceneFiles,
  dirty: React.MutableRefObject<boolean>,
): { name: string | undefined; file: string | undefined } {
  const [info, setInfo] = useState<{ name: string; file: string }>();
  useEffect(() => {
    let live = true;
    const update = () =>
      void files.info().then((info) => {
        if (!live) return;
        dirty.current = info?.dirty ?? false;
        setWindowTitle(windowTitle(info));
        setInfo(info && { name: info.name, file: baseName(info.path) });
      });
    update();
    const stop = session.onEvent((e) => {
      if (e.topic === "edit" || e.topic === "scene") update();
    });
    return () => {
      live = false;
      stop();
    };
  }, [session, files, dirty]);
  return { name: info?.name, file: info?.file };
}

/** The Scene menu's shortcuts (⌘ or Ctrl). */
function useShortcuts(commands: {
  newScene: () => void;
  open: () => void;
  save: () => void;
  saveAs: () => void;
  quit: () => void;
}) {
  const latest = useRef(commands);
  useEffect(() => {
    latest.current = commands;
  });
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || isTyping(e)) return;
      const run = {
        n: latest.current.newScene,
        o: latest.current.open,
        s: e.shiftKey ? latest.current.saveAs : latest.current.save,
        q: latest.current.quit,
      }[e.key.toLowerCase()];
      if (run === undefined) return;
      e.preventDefault();
      run();
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, []);
}
