import { AnimatePresence, motion } from "motion/react";
import { Icon } from "../lib/Icon";
import type { Answer } from "./answers";
import type { LineProps } from "./Box";

/** From here on, an answer has to be smaller to fit into a line. */
const WIDE = 13;
/** And from here on, it gets a line of its own. A code does so sooner, as nobody reads it at a
 * glance. */
const LONG = 26;

type Props = Omit<LineProps, "result"> & {
  answer: Answer;
  result: LineProps["result"];
  copied: string | null;
};

/** An answer, as large as it can be: what was asked on the left, and the result on the right. */
export function AnswerCard({ id, result, answer, isPicked, copied, onPick, onRun }: Props) {
  const { asked, value, note, swatch, details = [] } = answer;
  const [copy] = result.actions;
  const again = result.actions.find(({ type }) => type === "again");
  const isCode = answer.kind === "code" || answer.kind === "chance";
  const size =
    value.length > (isCode ? WIDE : LONG) ? "long" : value.length > WIDE ? "wide" : "short";
  return (
    // The keyboard is with the field, which says what is picked.
    <motion.div
      id={id}
      role="option"
      aria-selected={isPicked}
      aria-label={`${asked}: ${value}`}
      className="box-answer"
      data-size={size}
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.22, ease: "easeOut" }}
      onPointerMove={onPick}
      onPointerDown={(event) => event.preventDefault()}
      onClick={() => onRun(copy)}
    >
      <div className="answer-asked">
        {swatch && <span className="answer-swatch" style={{ background: swatch }} />}
        <span className="min-w-0">
          <span className="answer-text">{asked}</span>
          {note && <span className="answer-note">{note}</span>}
        </span>
      </div>
      <span className="answer-arrow">
        <Icon name="arrow" />
      </span>
      <div className="answer-value">
        <AnimatePresence mode="popLayout" initial={false}>
          <motion.span
            key={value}
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -10 }}
            transition={{ duration: 0.16, ease: "easeOut" }}
          >
            {value}
          </motion.span>
        </AnimatePresence>
      </div>
      <div className="answer-does">
        {again && <Chip label="Again" icon="again" isCopied={false} onClick={() => onRun(again)} />}
        <Chip label="Copy" icon="copy" isCopied={copied === "copy"} onClick={() => onRun(copy)} />
      </div>
      {details.length > 0 && (
        <div className="answer-more">
          {details.map(({ label, value }) => (
            <Chip
              key={label}
              // "rgb(255 0 0)" says itself what it is.
              label={value.startsWith(label.toLowerCase()) ? "" : label}
              value={value}
              isCopied={copied === `copy-${label}`}
              onClick={() => {
                const action = result.actions.find((action) => action.id === `copy-${label}`);
                if (action) onRun(action);
              }}
            />
          ))}
        </div>
      )}
    </motion.div>
  );
}

type ChipProps = {
  label: string;
  value?: string;
  icon?: "again" | "copy";
  isCopied: boolean;
  onClick: () => void;
};

function Chip({ label, value, icon, isCopied, onClick }: ChipProps) {
  return (
    <button
      type="button"
      tabIndex={-1}
      className="answer-chip"
      data-copied={isCopied}
      onPointerDown={(event) => event.preventDefault()}
      onClick={(event) => {
        event.stopPropagation();
        onClick();
      }}
    >
      {isCopied ? <Icon name="check" /> : icon && <Icon name={icon} />}
      {(isCopied || label) && <span>{isCopied ? "Copied" : label}</span>}
      {value && !isCopied && <code>{value}</code>}
    </button>
  );
}
