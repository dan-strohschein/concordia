// How the building blocks reach the player without depending on it: a cue function in context.
import { createContext, useContext } from "react";

import type { CueName } from "./cues";

/** Plays a cue; outside a provider it does nothing. */
export const CueContext = createContext<(cue: CueName) => void>(() => undefined);

/** The cue function for the nearest provider. */
export const useCue = () => useContext(CueContext);
