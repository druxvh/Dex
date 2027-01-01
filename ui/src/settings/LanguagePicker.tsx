import { useCallback, useEffect, useRef, useState } from "react";
import { ipc, type Language } from "../lib/ipc";
import { Problem, Row } from "./parts";

type Props = {
  /** The code of a language. */
  value: string;
  /** Dex waits for its name. */
  byName: boolean;
  onChange: (code: string) => void;
};

/** What is on its way, and how much of it has arrived, in percent. */
type Fetching = { code: string; share: number };

/** Which language Dex hears. One that is not on this computer yet is fetched right away. */
export function LanguagePicker({ value, byName, onChange }: Props) {
  const [languages, setLanguages] = useState<Language[] | null>(null);
  const [fetching, setFetching] = useState<Fetching | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const wanted = useRef(value);
  wanted.current = value;

  const load = useCallback(
    () => ipc.listLanguages().then(setLanguages, (reason: unknown) => setProblem(String(reason))),
    [],
  );
  useEffect(() => void load(), [load]);

  const picked = languages?.find(({ code }) => code === value);
  useEffect(() => {
    if (!languages || picked) return;
    // "zh" can be "zh-Hans". And this computer may speak a language that Dex does not.
    onChange(languages.find(({ code }) => code.startsWith(`${value}-`))?.code ?? "en");
  });

  const fetch = (code: string) => {
    setProblem(null);
    setFetching({ code, share: 0 });
    // Somebody may pick another one meanwhile, and that one is shown then.
    const show = (next: Fetching | null) =>
      setFetching((current) => (current?.code === code ? next : current));
    ipc
      .fetchLanguage(code, (share) => show({ code, share }))
      .then(load)
      .catch((reason: unknown) => {
        if (wanted.current === code) setProblem(String(reason));
      })
      .finally(() => show(null));
  };

  const missing = picked?.missing ?? null;
  const isComing = fetching?.code === value;
  // biome-ignore lint/correctness/useExhaustiveDependencies: each language is only tried once by itself
  useEffect(() => {
    if (missing !== null && !isComing) fetch(value);
  }, [value, missing === null]);

  const hint = () => {
    if (missing === null) return "It is on this computer.";
    const size = `${Math.round(missing / 1_000_000)} MB`;
    return isComing ? `Fetching ${size}, once. Dex can hear it after that.` : `${size} to fetch.`;
  };
  return (
    <>
      <Row title="Language you speak" hint={picked && hint()}>
        <select
          aria-label="Language you speak"
          className="field field-select"
          value={value}
          disabled={!languages}
          onChange={(event) => onChange(event.target.value)}
        >
          {(languages ?? []).map(({ code, name, own_name }) => (
            <option key={code} value={code}>
              {own_name === name ? name : `${name} (${own_name})`}
            </option>
          ))}
        </select>
      </Row>
      {isComing && (
        <div
          role="progressbar"
          aria-label={`Fetching ${picked?.name}`}
          aria-valuenow={fetching.share}
          className="arriving"
        >
          <span style={{ transform: `scaleX(${fetching.share / 100})` }} />
        </div>
      )}
      {problem && (
        <div className="grid justify-items-start gap-2 px-3.5 py-3">
          <Problem>{problem}</Problem>
          <button type="button" className="button" onClick={() => (picked ? fetch(value) : load())}>
            Try again
          </button>
        </div>
      )}
      {byName && picked && !picked.knows_name && (
        <p className="hint px-3.5 py-2.5">
          Dex may miss “Hey Dex” in {picked.name}. If it does, pick “Always” above.
        </p>
      )}
    </>
  );
}
