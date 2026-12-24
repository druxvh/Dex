import { AnimatePresence, motion } from "motion/react";
import type { ActionRecord } from "../bindings/ActionRecord";
import type { Highlight } from "./model";

const percent = (fraction: number) => `${fraction * 100}%`;

/** Points at things on the user's screen. */
export function Highlights({ items, asking }: { items: Highlight[]; asking: ActionRecord | null }) {
  const target = asking && "at" in asking.action ? asking.action.at : null;
  return (
    <AnimatePresence>
      {items.map(({ id, area, label }) => (
        <motion.div
          key={id}
          className="highlight"
          style={{
            left: percent(area.x),
            top: percent(area.y),
            width: percent(area.width),
            height: percent(area.height),
          }}
          initial={{ opacity: 0, scale: 1.12 }}
          animate={{ opacity: 1, scale: 1 }}
          exit={{ opacity: 0, scale: 1.04 }}
          transition={{ type: "spring", stiffness: 260, damping: 22 }}
        >
          <span className="highlight-pulse" />
          {label && (
            <span className="highlight-label" data-above={area.y + area.height > 0.9}>
              {label}
            </span>
          )}
        </motion.div>
      ))}
      {target && (
        <motion.span
          key="target"
          className="target"
          style={{ left: percent(target.x), top: percent(target.y) }}
          initial={{ opacity: 0, scale: 2 }}
          animate={{ opacity: 1, scale: 1 }}
          exit={{ opacity: 0, scale: 0.6 }}
          transition={{ type: "spring", stiffness: 260, damping: 20 }}
        />
      )}
    </AnimatePresence>
  );
}
