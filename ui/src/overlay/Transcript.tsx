import { motion } from "motion/react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Line } from "./model";

const SLIDE = { type: "spring", stiffness: 210, damping: 28 } as const;

/** The conversation as it happens. Older words slide up and out as new ones fade in. */
export function Transcript({ lines }: { lines: Line[] }) {
  const window = useRef<HTMLDivElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const [overflow, setOverflow] = useState(0);

  // Runs after every caption: `lines` changes with each word.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the text decides the height
  useLayoutEffect(() => {
    if (!window.current || !page.current) return;
    setOverflow(Math.max(0, page.current.offsetHeight - window.current.offsetHeight));
  }, [lines]);

  return (
    <div ref={window} className="transcript" data-scrolled={overflow > 0} aria-live="polite">
      <motion.div ref={page} animate={{ y: -overflow }} transition={SLIDE} initial={false}>
        {lines.map((line) => (
          <p key={line.id} className={line.speaker === "user" ? "said-user" : "said-agent"}>
            {words(line.text).map(({ word, at }) => (
              <motion.span
                key={at}
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ duration: 0.28, ease: "easeOut" }}
                className="inline-block whitespace-pre"
              >
                {word}
              </motion.span>
            ))}
          </p>
        ))}
      </motion.div>
    </div>
  );
}

/** Splits text into words with their trailing space. Words keep their key as text grows. */
export function words(text: string): { word: string; at: number }[] {
  return Array.from(text.trimStart().matchAll(/\S+\s*/g), (match) => ({
    word: match[0].replace(/\s+$/, " "),
    at: match.index,
  }));
}
