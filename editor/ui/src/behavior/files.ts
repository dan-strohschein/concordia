// Behavior files (M23b): a brain is a Behavior `.graph.ron` or a `.bt.ron`; profiles and position
// queries have extensions of their own.

/** The text form of a behavior tree, which opens to look at (ADR-0304). */
export const TREE_EXTENSION = ".bt.ron";

const PROFILE = ".profile.ron";
const QUERY = ".query.ron";
const EXTENSIONS = [TREE_EXTENSION, ".graph.ron", PROFILE, QUERY];
const extensionOf = (path: string) => EXTENSIONS.find((e) => path.endsWith(e) && !path.endsWith(`/${e}`) && path !== e);

export const isTree = (path: string): boolean => extensionOf(path) === TREE_EXTENSION;

/** Whether `path` can hold a brain (a `.graph.ron` may hold another kind of graph). */
export const mayBeBrain = (path: string): boolean => [TREE_EXTENSION, ".graph.ron"].includes(extensionOf(path) ?? "");
export const isProfile = (path: string): boolean => extensionOf(path) === PROFILE;
export const isQuery = (path: string): boolean => extensionOf(path) === QUERY;

/** `ai/goat.bt.ron` → `goat`, whatever kind of behavior file it is. */
export const brainName = (path: string): string => {
  const file = path.slice(path.lastIndexOf("/") + 1);
  return file.slice(0, file.length - (extensionOf(path)?.length ?? 0));
};
