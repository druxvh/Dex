import { AnimatePresence, LayoutGroup, motion } from "motion/react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { Beam } from "./Beam";
import { Eyes } from "./Eyes";
import type { Overlay } from "./model";
import { Question } from "./Question";
import { Transcript } from "./Transcript";

const RADIUS = 28;
const GROW = { type: "spring", stiffness: 320, damping: 30, mass: 0.9 } as const;
const FOLDED = { opacity: 0, y: -28, scale: 0.86 };

export type Size = { width: number; height: number };

type Props = { overlay: Overlay; onResize: (size: Size) => void };

/** The pill at the top of the screen: Dex's face, and what it is saying. */
export function Notch({ overlay, onResize }: Props) {
  const pill = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const { state } = overlay;

  useLayoutEffect(() => {
    const element = pill.current;
    if (!element) return;
    const observer = new ResizeObserver(() => {
      // The layout size, not the animated one: the spring only transforms.
      const now = { width: element.offsetWidth, height: element.offsetHeight };
      setSize(now);
      onResize(now);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [onResize]);

  return (
    <motion.div
      initial={FOLDED}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={FOLDED}
      transition={GROW}
      className="origin-top"
    >
      <LayoutGroup>
        <motion.div
          ref={pill}
          layout
          transition={GROW}
          style={{ borderRadius: RADIUS }}
          className="notch"
        >
          <Beam {...size} radius={RADIUS} state={state} part="halo" />
          <span className="glass" />
          <Beam {...size} radius={RADIUS} state={state} part="edge" />
          <div className="notch-clip">
            <motion.div layout="position" transition={GROW} className="flex flex-col items-center">
              <Eyes state={state} />
              <span className="wordmark">dex</span>
            </motion.div>
            <Body overlay={overlay} />
          </div>
        </motion.div>
      </LayoutGroup>
    </motion.div>
  );
}

/** Shows one thing at a time, the most urgent first. */
function Body({ overlay: { asking, problem, lines } }: { overlay: Overlay }) {
  let content: { key: string; body: ReactNode } | null = null;
  if (asking) {
    content = { key: `question-${asking.id}`, body: <Question record={asking} /> };
  } else if (problem) {
    const body = (
      <p
        className="mt-2 w-85 whitespace-pre-line text-[12.5px] leading-snug text-amber-200/90"
        role="alert"
      >
        {problem}
      </p>
    );
    content = { key: "problem", body };
  } else if (lines.length > 0) {
    content = { key: "transcript", body: <Transcript lines={lines} /> };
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
