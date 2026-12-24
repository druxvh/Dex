import { useCallback, useEffect, useState } from "react";
import type { Retention } from "../bindings/Retention";
import { type HistoryEntry, ipc } from "../lib/ipc";
import { Card, Problem, Section, Segments } from "./parts";

const EVENTS: Partial<Record<HistoryEntry["kind"], string>> = {
  started: "Dex started",
  ended: "Dex ended",
  stopped: "Everything was stopped",
};
const OUTCOMES: Partial<Record<HistoryEntry["kind"], string>> = {
  denied: "not allowed",
  cancelled: "cancelled",
  failed: "failed",
};

type Props = {
  keep: Retention;
  /** Changes whenever the list may be out of date. */
  version: unknown;
  onChange: (keep: Retention) => void;
};

/** What Dex did, and how long to remember it. */
export function HistorySection({ keep, version, onChange }: Props) {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const load = useCallback(
    () =>
      ipc.loadHistory().then(
        (loaded) => {
          setEntries(loaded);
          setProblem(null);
        },
        (reason: unknown) => setProblem(String(reason)),
      ),
    [],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` says when to look again
  useEffect(() => void load(), [load, version]);

  const clear = () =>
    ipc.clearHistory().then(load, (reason: unknown) => setProblem(String(reason)));

  return (
    <>
      <Section
        title="Keep a history"
        hint="Stays on this computer. It names what Dex clicked, but never holds what it typed."
      >
        <Card>
          <Segments
            label="Keep it for"
            value={keep}
            options={[
              { value: "month", title: "30 days", hint: "Older entries are deleted." },
              { value: "week", title: "7 days", hint: "Older entries are deleted." },
              { value: "off", title: "Off", hint: "Saving deletes it, and nothing new is kept." },
            ]}
            onChange={onChange}
          />
        </Card>
      </Section>
      <Section title="What Dex did" hint="The latest 200 entries, newest first.">
        {problem && <Problem>{problem}</Problem>}
        {entries.length === 0 ? (
          <p className="empty">Nothing yet.</p>
        ) : (
          <>
            <ul className="card log">
              {entries.map((entry) => (
                <li key={entry.id} data-quiet={entry.kind in EVENTS}>
                  <span className="min-w-0 flex-1">
                    {describe(entry)}
                    {entry.detail && <span className="hint">{entry.detail}</span>}
                  </span>
                  <time dateTime={new Date(entry.at).toISOString()}>
                    {new Date(entry.at).toLocaleString(undefined, {
                      month: "short",
                      day: "numeric",
                      hour: "2-digit",
                      minute: "2-digit",
                    })}
                  </time>
                </li>
              ))}
            </ul>
            <button
              type="button"
              className="button justify-self-start"
              onClick={() => void clear()}
            >
              Clear history
            </button>
          </>
        )}
      </Section>
    </>
  );
}

function describe({ kind, summary, asked }: HistoryEntry): string {
  const event = EVENTS[kind];
  if (event) return event;
  const notes = [OUTCOMES[kind], asked && kind === "done" && "you allowed it"].filter(Boolean);
  return notes.length > 0 ? `${summary} (${notes.join(", ")})` : summary;
}
