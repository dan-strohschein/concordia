// Animation Blueprint files (M20 20.12): `.animgraph.ron`, and the name a tab shows for one.

/** The animation graph file extension (the engine's `ANIMGRAPH_EXTENSION`). */
export const ANIMGRAPH_EXTENSION = ".animgraph.ron";

export const isAnimGraph = (path: string): boolean =>
  path.endsWith(ANIMGRAPH_EXTENSION) && path.length > ANIMGRAPH_EXTENSION.length;

/** `assets/anim/hero.animgraph.ron` → `hero`. */
export const animGraphName = (path: string): string =>
  path.slice(path.lastIndexOf("/") + 1).slice(0, -ANIMGRAPH_EXTENSION.length);
