import { AnimatePresence, LayoutGroup, motion, useIsPresent } from "motion/react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import type { Point } from "../bindings/Point";
import type { Position } from "../bindings/Position";
import { useGlass } from "../lib/glass";
import { type Look, SCALE } from "../lib/look";
import { Beam } from "./Beam";
import { Eyes } from "./Eyes";
import { type Overlay, readable } from "./model";
import { lookedAt, type Mood, useMood } from "./mood";
import { Question } from "./Question";
import { Sparks } from "./Sparks";
import { Transcript } from "./Transcript";

const RADIUS = 12;
const GROW = { type: "spring", stiffness: 320, damping: 30, mass: 0.9 } as const;
const FOLDED = { opacity: 0, y: -28, scale: 0.86 };
const FADED = 0.4;

export type Size = { width: number; height: number };

type Props = {
  overlay: Overlay;
  look: Look;
  onResize?: (size: Size) => void;
  /** Whether this is the preview in settings, which blurs the page instead of the screen. */
  preview?: boolean;
  /** Shows this mood instead of the one that follows from `overlay`. */
  mood?: Mood | undefined;
};

/** The panel at the top of the screen: Dex's face, and what it is saying. */
export function Notch({ overlay, look, onResize, preview = false, mood: forced }: Props) {
  const panel = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const { state } = overlay;
  const { appearance, can_blur } = look;
  const { background, beam, position } = appearance;
  const followed = useMood(overlay, appearance.expressive);
  const mood = forced ?? followed;
  const target = lookedAt(overlay, mood);
  const scale = SCALE[appearance.size];
  const radius = RADIUS * scale;
  // Also renders when the notch starts to leave, so the glass leaves with it.
  const present = useIsPresent();
  const faded = present && appearance.when_idle === "fade" && isQuiet(overlay);
  useGlass(panel, radius, !preview && can_blur && background === "glass");

  useLayoutEffect(() => {
    const element = panel.current;
    if (!element) return;
    const observer = new ResizeObserver(() => {
      // The layout size, not the animated one: the spring only transforms.
      const now = { width: element.offsetWidth, height: element.offsetHeight };
      setSize(now);
      onResize?.(now);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [onResize]);

  return (
    <motion.div
      initial={FOLDED}
      animate={{ opacity: faded ? FADED : 1, y: 0, scale: 1 }}
      exit={FOLDED}
      transition={GROW}
      className="origin-top"
    >
      <LayoutGroup>
        <motion.div
          ref={panel}
          layout
          transition={GROW}
          style={{ borderRadius: radius }}
          className="notch"
        >
          {beam === "glow" && <Beam {...size} radius={radius} state={state} part="halo" />}
          <span className="glass" data-background={background} data-preview={preview} />
          {beam !== "off" && <Beam {...size} radius={radius} state={state} part="edge" />}
          <Sparks mood={mood} scale={scale} />
          <div className="notch-clip">
            <motion.div layout="position" transition={GROW} className="flex flex-col items-center">
              <Eyes
                mood={mood}
                shape={appearance.eyes}
                scale={scale}
                toward={target && directionTo(target, position)}
              />
              {appearance.show_name && <span className="wordmark">dex</span>}
            </motion.div>
            <Body overlay={overlay} captions={appearance.show_captions} />
          </div>
        </motion.div>
      </LayoutGroup>
    </motion.div>
  );
}

/** Nothing is going on and nothing is left to read. */
function isQuiet({ state, asking, problem, lines, highlights, followUp }: Overlay): boolean {
  const shown = lines.length + highlights.length;
  return state === "idle" && !asking && !problem && !followUp && shown === 0;
}

/** The direction from the notch to a spot on the screen, from -1 to 1 each way. */
export function directionTo({ x, y }: Point, position: Position): Point {
  const from = { left: 0.1, center: 0.5, right: 0.9 }[position];
  return { x: Math.max(-1, Math.min(1, (x - from) * 2)), y: Math.min(1, y * 1.3) };
}

/** Shows one thing at a time, the most urgent first. */
function Body({ overlay, captions }: { overlay: Overlay; captions: boolean }) {
  const { asking, problem, pause, doing, tasks } = overlay;
  const lines = readable(overlay);
  let content: { key: string; body: ReactNode } | null = null;
  if (asking) {
    content = { key: `question-${asking.id}`, body: <Question record={asking} /> };
  } else if (problem) {
    const body = (
      <p className="notch-problem" role="alert">
        {problem}
      </p>
    );
    content = { key: "problem", body };
  } else if (pause) {
    content = { key: "pause", body: <p className="notch-pause">{pause}</p> };
  } else if (captions && (lines.length > 0 || doing || tasks.length > 0)) {
    const body = (
      <>
        {lines.length > 0 && <Transcript lines={lines} />}
        {doing && (
          <p className="notch-doing">
            <span>{doing}</span>
          </p>
        )}
        {tasks[0] && (
          <p className="notch-next">
            <span>
              <b>Next</b> {tasks[0]}
            </span>
            {tasks.length > 1 && <i>+{tasks.length - 1}</i>}
          </p>
        )}
      </>
    );
    content = { key: "transcript", body };
  }
  return (
    // One leaves before the next arrives, so the notch never has to fit both.
    <AnimatePresence mode="wait" initial={false}>
      {content && (
        <motion.div
          key={content.key}
          layout="position"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1, transition: { duration: 0.22, delay: 0.05 } }}
          exit={{ opacity: 0, transition: { duration: 0.1 } }}
          transition={GROW}
        >
          {content.body}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
