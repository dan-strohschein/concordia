// The blocks' stylesheets, loaded once by whichever block is used first.
import "./blocks.css";
import "./effects.css";

/** Joins class names, skipping empty ones. */
export const classes = (...names: (string | false | undefined)[]): string => names.filter(Boolean).join(" ");
