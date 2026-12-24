import { useReducedMotion } from "motion/react";
import { useEffect, useRef } from "react";
import type { AgentState } from "../bindings/AgentState";
import { perimeter } from "./perimeter";

const LAP_MS = 5200;
const KEYFRAMES = 72;
/** The lights of the beam, and how far each trails the first as a share of a lap. */
const LIGHTS = [
  { name: "tail", lag: 0.05 },
  { name: "body", lag: 0.022 },
  { name: "head", lag: 0 },
  { name: "counter", lag: 0.5 },
];
/** The beam hurries when there is something going on. */
const PACE: Record<AgentState, number> = { idle: 1, listening: 1.7, thinking: 2.4, speaking: 1.9 };

type Props = {
  width: number;
  height: number;
  radius: number;
  state: AgentState;
  /** `edge` is the bright line on the border, `halo` the light it throws around the notch. */
  part: "edge" | "halo";
};

/** A light that travels around the edge of the notch, using nothing but transforms. */
export function Beam({ width, height, radius, state, part }: Props) {
  const still = useReducedMotion() ?? false;
  const lights = useRef<(HTMLSpanElement | null)[]>([]);
  const laps = useRef<Animation[]>([]);

  useEffect(() => {
    if (still || width === 0 || height === 0) return;
    const path = perimeter(width, height, radius, KEYFRAMES).map(({ x, y }) => ({
      transform: `translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0)`,
    }));
    if (laps.current.length > 0) {
      // Swap the path under the running animation, so the light does not start over.
      for (const lap of laps.current) (lap.effect as KeyframeEffect).setKeyframes(path);
      return;
    }
    laps.current = lights.current.flatMap((light, index) => {
      if (!light) return [];
      const lap = light.animate(path, { duration: LAP_MS, iterations: Number.POSITIVE_INFINITY });
      lap.currentTime = LAP_MS * (1 - (LIGHTS[index]?.lag ?? 0));
      return [lap];
    });
  }, [width, height, radius, still]);

  useEffect(() => {
    return () => {
      for (const lap of laps.current) lap.cancel();
      laps.current = [];
    };
  }, []);

  useEffect(() => {
    for (const lap of laps.current) lap.updatePlaybackRate(PACE[state]);
  }, [state]);

  return (
    <span className={`beam beam-${part}`} data-state={state} data-still={still} aria-hidden="true">
      {!still &&
        LIGHTS.map(({ name }, index) => (
          <span
            key={name}
            className={`light light-${name}`}
            ref={(light) => {
              lights.current[index] = light;
            }}
          />
        ))}
    </span>
  );
}
