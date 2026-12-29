import { AnimatePresence, LayoutGroup, motion, useIsPresent } from "motion/react";
import {
  type CSSProperties,
  Fragment,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { AgentState } from "../bindings/AgentState";
import type { Motion } from "../bindings/Motion";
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

/** How round the lower corners are: at rest, and with something to read. */
const RADIUS = { rest: 11, face: 16, open: 18 };
/** The corners at the edge of the screen curve the other way. Their size, in points. */
const EAR = 9;
export const GROW = { type: "spring", stiffness: 430, damping: 36, mass: 0.9 } as const;
const FOLDED = { opacity: 0, y: -34 };
const FADED = 0.45;

export type Size = { width: number; height: number };

/**
 * `rest` is only the eyes, as high as the menu bar. `face` is the same but larger, for a moment that
 * is all about the eyes. `open` has something to read next to them.
 */
export type Form = "rest" | "face" | "open";

/** How large the eyes are in each. */
const ZOOM: Record<Form, number> = { rest: 1, face: 1.75, open: 1.12 };
/** Moods that are worth a larger face. */
const LARGE: Mood[] = [
  "waking",
  "called",
  "thanked",
  "praised",
  "loved",
  "greeted",
  "flattered",
  "petted",
  "amused",
  "cheered",
  "scolded",
  "dismissed",
  "spooked",
  "danced",
  "dizzy",
];

type Props = {
  overlay: Overlay;
  look: Look;
  onResize?: (size: Size) => void;
  /** Whether this is the preview in settings, which blurs the page instead of the screen. */
  preview?: boolean;
  /** Shows this mood instead of the one that follows from `overlay`. */
  mood?: Mood | undefined;
  /** The pointer is on it, so it says what a click does. */
  near?: boolean;
  /** Height of the camera housing that it goes around. */
  inset?: number;
  /** Another size than those in the settings. `--size` has to say the same. */
  scale?: number;
};

/** The notch at the top of the screen: Dex's face, and what it is doing. */
export function Notch(props: Props) {
  const { overlay, look, onResize, preview = false, mood: forced, near = false, inset = 0 } = props;
  const panel = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const { appearance, can_blur } = look;
  const { background, beam, position } = appearance;
  const followed = useMood(overlay, appearance.expressive, near);
  const mood = forced ?? followed;
  const target = lookedAt(overlay, mood);
  const scale = props.scale ?? SCALE[appearance.size];
  // A face that needs the room gets it before the hint does.
  const content = contentOf(overlay, appearance.show_captions, near && !LARGE.includes(mood));
  const form: Form = content ? "open" : LARGE.includes(mood) ? "face" : "rest";
  const radius = RADIUS[form] * scale;
  // Also renders when the notch starts to leave, so the glass leaves with it.
  const present = useIsPresent();
  const faded = present && appearance.when_idle === "fade" && isQuiet(overlay) && !near;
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
      animate={{ opacity: faded ? FADED : 1, y: 0 }}
      exit={FOLDED}
      transition={GROW}
    >
      <LayoutGroup>
        <motion.div
          ref={panel}
          layout
          transition={GROW}
          style={{ borderBottomLeftRadius: radius, borderBottomRightRadius: radius }}
          className="notch"
          data-form={form}
          data-housing={inset > 0}
        >
          {beam === "glow" && <span className="notch-glow" data-lit={lightOf(overlay)} />}
          <Ears size={EAR * scale} background={background} />
          <span className="glass" data-background={background} data-preview={preview} />
          {beam !== "off" && <Beam {...size} radius={radius} state={lightOf(overlay) ?? "off"} />}
          <Sparks mood={mood} />
          <div className="notch-clip" style={{ paddingTop: inset }}>
            <motion.div layout="position" transition={GROW} className="notch-row">
              <div className="notch-face">
                <motion.div animate={{ scale: ZOOM[form] }} transition={GROW}>
                  <Eyes
                    mood={mood}
                    shape={appearance.eyes}
                    toward={target && directionTo(target, position)}
                    watches={appearance.expressive}
                  />
                </motion.div>
                {form === "rest" && appearance.show_name && <span className="wordmark">dex</span>}
                {form !== "open" && overlay.hears && (
                  <Wave bars={3} label="Listening to what is playing" />
                )}
                {form !== "open" && overlay.motion && <Scrolls motion={overlay.motion} />}
              </div>
              {/* One leaves before the next arrives, so the notch never has to fit both. */}
              <AnimatePresence mode="popLayout" initial={false}>
                {content && (
                  <motion.div
                    key={content.key}
                    className="notch-body"
                    initial={{ opacity: 0, y: 4 }}
                    animate={{ opacity: 1, y: 0, transition: { duration: 0.24, delay: 0.06 } }}
                    exit={{ opacity: 0, transition: { duration: 0.08 } }}
                  >
                    {content.body}
                  </motion.div>
                )}
              </AnimatePresence>
            </motion.div>
          </div>
        </motion.div>
      </LayoutGroup>
    </motion.div>
  );
}

/** The corners at the upper edge, which make it look like a part of the screen's frame. */
export function Ears({ size, background }: { size: number; background: string }) {
  return ["left", "right"].map((side) => (
    <motion.span
      key={side}
      layout="position"
      transition={GROW}
      className="ear"
      data-side={side}
      data-background={background}
      style={{ width: size, height: size, [side]: -size }}
    />
  ));
}

/** Nobody waits for Dex, and nothing is left to read. Something may still go on beside that. */
export function isFree({ state, asking, problem, lines, highlights, followUp }: Overlay): boolean {
  const isIdle = state === "idle" && !asking && !problem && !followUp;
  return isIdle && lines.length + highlights.length === 0;
}

/** The same, and nothing goes on at all. */
export function isQuiet(overlay: Overlay): boolean {
  return isFree(overlay) && !overlay.hears && !overlay.motion;
}

/** What Dex is doing if that is worth some light. At rest there is none, and nothing that moves. */
function lightOf({ state, asking, followUp }: Overlay): AgentState | undefined {
  return state !== "idle" || asking !== null || followUp ? state : undefined;
}

/**
 * The direction from the notch to a spot on the screen, from -1 to 1 each way. What is close by is
 * worth turning the eyes for, and from there on it is only a little more.
 */
export function directionTo({ x, y }: Point, position: Position): Point {
  const from = { left: 0.1, center: 0.5, right: 0.9 }[position];
  const way = x - from;
  return { x: way / (Math.abs(way) + 0.12), y: y / (y + 0.3) };
}

type Content = { key: string; body: ReactNode };

/** What there is to read, the most urgent first. */
function contentOf(overlay: Overlay, captions: boolean, near: boolean): Content | null {
  const { asking, problem, pause, tasks, state, doing } = overlay;
  if (asking) return { key: `question-${asking.id}`, body: <Question record={asking} /> };
  if (problem) {
    const body = (
      <p className="notch-problem" role="alert">
        {problem}
      </p>
    );
    return { key: "problem", body };
  }
  if (pause) return { key: "pause", body: <p className="notch-pause">{pause}</p> };
  const lines = captions ? readable(overlay) : [];
  const status = statusOf(overlay);
  if (status || lines.length > 0) {
    const body = (
      <>
        {status && <Status key={status} text={status} state={state} isAction={doing !== null} />}
        {lines.length > 0 && <Transcript lines={lines} />}
        {captions && tasks[0] && (
          <p className="notch-next">
            <span>
              <b>Next</b> {tasks[0]}
            </span>
            {tasks.length > 1 && <i>+{tasks.length - 1}</i>}
          </p>
        )}
      </>
    );
    return { key: "work", body };
  }
  const { motion, isNew } = overlay;
  if (motion && (near || (isNew && captions))) {
    const words = motion.type === "feed" ? ["next", "back"] : ["faster", "slower", "back"];
    const body = (
      <p className="notch-hint">
        <Scrolls motion={motion} />
        <span>
          Say{" "}
          {words.map((word, index) => (
            <Fragment key={word}>
              {index > 0 && ", "}
              <b>{word}</b>
            </Fragment>
          ))}{" "}
          or <b>stop</b>
        </span>
      </p>
    );
    return { key: "scrolls", body };
  }
  if (!near) return null;
  const body = (
    <p className="notch-hint">
      Ask Dex <kbd>⌥ D</kbd>
    </p>
  );
  return { key: "hint", body };
}

/** In words what Dex is doing. While it speaks, what it says is enough. */
function statusOf({ state, doing, followUp, highlights }: Overlay): string | null {
  if (state === "listening") return "Listening";
  if (state === "speaking") return null;
  if (state === "thinking") return doing ?? "Thinking";
  if (followUp) return "Go on, I’m listening";
  return highlights.length > 0 ? "Right here" : null;
}

const BARS = ["a", "b", "c", "d", "e"];

/** How long an arrow takes, at 30 points a second. */
const ARROW_MS = 1500;
/** Anything shorter flickers. */
const SHORTEST_ARROW_MS = 350;

/** Arrows that move the way the page does, and as fast. */
function Scrolls({ motion }: { motion: Motion }) {
  const isFeed = motion.type === "feed";
  const speed = isFeed ? 20 : motion.speed;
  // Ten times the speed is not worth ten times the hurry.
  const lasts = Math.max(ARROW_MS * (30 / Math.abs(speed)) ** 0.6, SHORTEST_ARROW_MS);
  return (
    <span
      className="scrolls"
      role="img"
      aria-label={isFeed ? "Going on after each video" : "Scrolling"}
      data-back={speed < 0}
      style={{ "--lasts": `${Math.round(lasts)}ms` } as CSSProperties}
    >
      {BARS.slice(0, 2).map((arrow) => (
        <svg key={arrow} viewBox="0 0 10 6" aria-hidden="true">
          <path d="M1 1l4 4 4-4" />
        </svg>
      ))}
    </span>
  );
}

/** Bars that move like sound. With a label they stand for themselves, and not next to words. */
function Wave({ bars, label }: { bars: number; label?: string }) {
  const parts = BARS.slice(0, bars).map((bar) => <i key={bar} />);
  if (!label) {
    return (
      <span className="wave" aria-hidden="true">
        {parts}
      </span>
    );
  }
  return (
    <motion.span
      className="wave wave-alone"
      role="img"
      aria-label={label}
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
    >
      {parts}
    </motion.span>
  );
}

function Status(props: { text: string; state: Overlay["state"]; isAction: boolean }) {
  const { text, state, isAction } = props;
  return (
    <p className="notch-status" data-action={isAction}>
      <motion.span
        key={text}
        className="status-text"
        initial={{ opacity: 0, y: 5 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.22, ease: "easeOut" }}
      >
        {text}
      </motion.span>
      {state === "listening" && <Wave bars={5} />}
      {state === "thinking" && !isAction && (
        <span className="dots" aria-hidden="true">
          {BARS.slice(0, 3).map((dot) => (
            <i key={dot} />
          ))}
        </span>
      )}
      {isAction && <small>Esc Esc stops</small>}
    </p>
  );
}
