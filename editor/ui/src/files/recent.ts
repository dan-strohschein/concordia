// Recently opened scenes and projects, per user, in browser storage. Storage may be missing or
// refuse access; the list then lives only in memory.

/** The part of `Storage` this needs. */
export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const MAX = 10;

/** A newest-first list of paths under one storage key. */
class RecentPaths {
  private paths: string[];

  constructor(
    private readonly store: KeyValueStore | undefined,
    private readonly key: string,
  ) {
    this.paths = read(store, key);
  }

  /** Newest first. */
  list(): string[] {
    return [...this.paths];
  }

  /** Moves `path` to the front. */
  add(path: string): void {
    this.paths = [path, ...this.paths.filter((p) => p !== path)].slice(0, MAX);
    try {
      this.store?.setItem(this.key, JSON.stringify(this.paths));
    } catch {
      // Unavailable storage only costs persistence.
    }
  }
}

/** Recently opened scenes (project-relative paths). */
export class RecentScenes extends RecentPaths {
  constructor(store: KeyValueStore | undefined) {
    super(store, "concordia.recentScenes");
  }
}

/** Recently opened projects (absolute folder paths; ADR-0382). */
export class RecentProjects extends RecentPaths {
  constructor(store: KeyValueStore | undefined) {
    super(store, "concordia.recentProjects");
  }
}

function read(store: KeyValueStore | undefined, key: string): string[] {
  try {
    const parsed: unknown = JSON.parse(store?.getItem(key) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter((p): p is string => typeof p === "string").slice(0, MAX) : [];
  } catch {
    return [];
  }
}

/** The browser's local storage, if it can be reached. */
export function browserStore(): KeyValueStore | undefined {
  try {
    return window.localStorage;
  } catch {
    return undefined;
  }
}
