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
const PACE: Record<AgentState, number> = { idle: 1, listening: 1.5, thinking: 2.2, speaking: 1.7 };
/** The path goes on above the edge of the screen, where the notch has no border to shine. */
const ABOVE = 24;

type Props = {
  width: number;
  height: number;
  radius: number;
  state: AgentState | "off";
};

/** A light that travels along the edge of the notch, using nothing but transforms. */
export function Beam({ width, height, radius, state }: Props) {
  const still = useReducedMotion() ?? false;
  const lights = useRef<(HTMLSpanElement | null)[]>([]);
  const laps = useRef<Animation[]>([]);
  const isLit = state !== "off";

  useEffect(() => {
    if (still || width === 0 || height === 0) return;
    const path = perimeter(width, height + ABOVE, radius, KEYFRAMES).map(({ x, y }) => ({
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
    if (state === "off") return;
    for (const lap of laps.current) lap.updatePlaybackRate(PACE[state]);
  }, [state]);

  // Goes on until it has faded out.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new path begins to run by itself
  useEffect(() => {
    if (isLit) {
      for (const lap of laps.current) lap.play();
      return;
    }
    const timer = setTimeout(() => {
      for (const lap of laps.current) lap.pause();
    }, 600);
    return () => clearTimeout(timer);
  }, [isLit, width, height]);

  return (
    <span
      className="beam"
      style={{ top: -ABOVE }}
      data-state={state}
      data-still={still}
      aria-hidden="true"
    >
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
