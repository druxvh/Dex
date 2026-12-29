import { motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { Icon } from "../lib/Icon";
import { copyOf, type Page } from "./sheet";

const COPIED_MS = 1100;

/** What Dex has read for the user: a title and a few points, which come in one by one. */
export function SheetView({ page, copy }: { page: Page; copy: (text: string) => Promise<void> }) {
  const { source, isWhole, title, blocks, isDone } = page;
  const [isCopied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const take = () => {
    copy(copyOf(page)).then(() => {
      setCopied(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setCopied(false), COPIED_MS);
    }, console.error);
  };
  const reading = source === null ? "Reading" : `Reading ${source}`;
  return (
    <>
      <article className="sheet" aria-busy={!isDone} aria-label={title ?? "What Dex has read"}>
        {title && <Line className="sheet-title">{title}</Line>}
        {blocks.map((block, index) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: lines are only ever added at the end
          <Line key={index} className="sheet-line" type={block.type}>
            {block.runs.map(({ text, isBold }, at) =>
              // biome-ignore lint/suspicious/noArrayIndexKey: a line never changes
              isBold ? <strong key={at}>{text}</strong> : <span key={at}>{text}</span>,
            )}
          </Line>
        ))}
        {!isDone && blocks.length < 2 && (
          <div className="sheet-waits" aria-hidden="true">
            <i />
            <i />
            <i />
          </div>
        )}
      </article>
      <div className="box-foot">
        <span className="box-does">
          {isDone ? source : source === "" ? "Writing\u2026" : `${reading}\u2026`}
          {isDone && source && (
            <span className="sheet-extent">{isWhole ? "all of it" : "a part of it"}</span>
          )}
        </span>
        {isDone && (
          <button
            type="button"
            tabIndex={-1}
            onPointerDown={(event) => event.preventDefault()}
            onClick={take}
          >
            <Icon name={isCopied ? "check" : "copy"} />
            {isCopied ? "Copied" : "Copy"}
          </button>
        )}
      </div>
    </>
  );
}

type LineProps = { className: string; type?: string; children: React.ReactNode };

const Line = ({ className, type, children }: LineProps) => (
  <motion.p
    className={className}
    data-type={type}
    initial={{ opacity: 0, y: 6 }}
    animate={{ opacity: 1, y: 0 }}
    transition={{ duration: 0.24, ease: "easeOut" }}
  >
    {children}
  </motion.p>
);
