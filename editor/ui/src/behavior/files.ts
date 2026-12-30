// Behavior files (M23b 23b.1): a brain is a Behavior `.graph.ron` or a `.bt.ron`.

/** The text form of a behavior tree, which opens to look at (ADR-0304). */
export const TREE_EXTENSION = ".bt.ron";

const EXTENSIONS = [TREE_EXTENSION, ".graph.ron"];
const extensionOf = (path: string) => EXTENSIONS.find((e) => path.endsWith(e) && !path.endsWith(`/${e}`) && path !== e);

export const isTree = (path: string): boolean => extensionOf(path) === TREE_EXTENSION;

/** Whether `path` can hold a brain (a `.graph.ron` may hold another kind of graph). */
export const mayBeBrain = (path: string): boolean => extensionOf(path) !== undefined;

/** `ai/goat.bt.ron` → `goat`. */
export const brainName = (path: string): string => {
  const file = path.slice(path.lastIndexOf("/") + 1);
  return file.slice(0, file.length - (extensionOf(path)?.length ?? 0));
};
