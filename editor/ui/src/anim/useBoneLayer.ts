// The selected bone at the playhead (M20 20.8): its pose as the clip plays it (layers included,
// from `anim.clip_get` samples) and its layer channels' values (`anim.key_get` on layers). The
// newest request wins; a slower older answer never replaces it.
import { useEffect, useState } from "react";

import type { EditorSession } from "../engine/session";
import type { BonePose } from "./Details";

export interface BoneLayer {
  pose: BonePose | undefined;
  /** Layer channel → value at the frame. */
  values: Record<string, number>;
}

const EMPTY: BoneLayer = { pose: undefined, values: {} };

type Parts = Record<"translation" | "rotation" | "scale", number[][] | null | undefined>;
interface Samples {
  samples: Partial<Parts>[];
}
interface LayerKeys {
  channels: { channel: string; samples: { value: number }[] }[];
}

/** `bone` of `clip` at whole frame `frame`; reread when `revision` changes. */
export function useBoneLayer(
  session: EditorSession,
  clip: string,
  bone: string | undefined,
  frame: number,
  revision: number,
  /** Whether the clip has layers to read (text clips only). */
  layered: boolean,
): BoneLayer {
  const [state, setState] = useState<{ key: string; layer: BoneLayer }>();
  const key = `${clip}|${bone ?? ""}|${frame}|${revision}|${layered}`;
  useEffect(() => {
    if (bone === undefined) return;
    let live = true;
    const pose = session
      .call<Samples>("anim.clip_get", { clip, samples: true, bones: [bone], from: frame, to: frame })
      .then(
        (r) => r.samples?.[0],
        () => undefined,
      );
    const values = layered
      ? session.call<LayerKeys>("anim.key_get", { path: clip, target: "layers", frames: [frame] }).then(
          (r) =>
            Object.fromEntries(
              r.channels.flatMap((c) =>
                c.channel.startsWith(`${bone}.`) && c.samples[0] !== undefined ? [[c.channel, c.samples[0].value]] : [],
              ),
            ),
          () => ({}),
        )
      : Promise.resolve({});
    void Promise.all([pose, values]).then(([p, v]) => {
      if (live) setState({ key, layer: { pose: first(p), values: v } });
    });
    return () => {
      live = false;
    };
  }, [session, clip, bone, frame, layered, key]);
  return state?.key === key ? state.layer : EMPTY;
}

/** A one-frame sample list's frame. */
function first(p: Partial<Parts> | undefined): BonePose | undefined {
  if (p === undefined) return undefined;
  const at = (v: number[][] | null | undefined) => v?.[0];
  return { translation: at(p.translation), rotation: at(p.rotation), scale: at(p.scale) };
}
