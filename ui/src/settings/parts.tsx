import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import type { KeySlot } from "../bindings/KeySlot";
import { ipc } from "../lib/ipc";
import { slotName } from "./keys";

/** One topic in the settings window. */
export function Section(props: { title: string; hint?: string; children: ReactNode }) {
  return (
    <section className="section">
      <header>
        <h2>{props.title}</h2>
        {props.hint && <p className="hint">{props.hint}</p>}
      </header>
      {props.children}
    </section>
  );
}

/** Rows that belong together, with a line between them. */
export function Card({ children }: { children: ReactNode }) {
  return <div className="card">{children}</div>;
}

/** A name and an explanation on the left, and what changes it on the right. */
export function Row(props: { title: string; hint?: string | undefined; children: ReactNode }) {
  return (
    <div className="row">
      <div className="min-w-0 flex-1">
        <p className="row-title">{props.title}</p>
        {props.hint && <p className="hint">{props.hint}</p>}
      </div>
      {props.children}
    </div>
  );
}

type Option<T> = { value: T; title: string; hint: string };
type OptionsProps<T> = {
  label: string;
  value: T;
  options: Option<T>[];
  onChange: (value: T) => void;
};

/** Radio buttons with an explanation under each, for choices that need one. */
export function Choices<T extends string>(props: OptionsProps<T>) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={props.label} className="choices">
      {props.options.map(({ value, title, hint }) => (
        <label key={value} className="choice">
          <input
            type="radio"
            className="sr-only"
            name={name}
            checked={props.value === value}
            onChange={() => props.onChange(value)}
          />
          <span className="row-title">{title}</span>
          <span className="hint">{hint}</span>
        </label>
      ))}
    </div>
  );
}

/** A row to pick one of a few options, which explains the one that is picked. */
export function Segments<T extends string>(props: OptionsProps<T>) {
  const name = useId();
  const picked = props.options.find(({ value }) => value === props.value);
  return (
    <Row title={props.label} hint={picked?.hint}>
      <div role="radiogroup" aria-label={props.label} className="segments">
        {props.options.map(({ value, title }) => (
          <label key={value} className="segment">
            <input
              type="radio"
              className="sr-only"
              name={name}
              checked={props.value === value}
              onChange={() => props.onChange(value)}
            />
            {title}
          </label>
        ))}
      </div>
    </Row>
  );
}

/** One setting that is on or off. */
export function Toggle(props: {
  title: string;
  hint: string;
  value: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label className="row">
      <span className="flex-1">
        <span className="row-title">{props.title}</span>
        <span className="hint">{props.hint}</span>
      </span>
      <input
        type="checkbox"
        role="switch"
        aria-checked={props.value}
        className="switch"
        checked={props.value}
        onChange={(event) => props.onChange(event.target.checked)}
      />
    </label>
  );
}

/** Keeps what was entered for each option, so that looking at another one loses nothing. */
export function useKept<T>() {
  const kept = useRef(new Map<string, T>());
  return (option: string, value: T, next: string, fallback: T): T => {
    kept.current.set(option, value);
    return kept.current.get(next) ?? fallback;
  };
}

/** A labelled text field. */
export function Field(props: {
  label: string;
  value: string;
  placeholder?: string;
  suggestions?: string[];
  onChange: (value: string) => void;
}) {
  const list = useId();
  return (
    <label className="label">
      {props.label}
      <input
        className="field"
        value={props.value}
        placeholder={props.placeholder}
        list={props.suggestions ? list : undefined}
        autoComplete="off"
        autoCapitalize="off"
        spellCheck={false}
        onChange={(event) => props.onChange(event.target.value)}
      />
      {props.suggestions && (
        <datalist id={list}>
          {props.suggestions.map((value) => (
            <option key={value} value={value} />
          ))}
        </datalist>
      )}
    </label>
  );
}

/** Time to wait before looking for a key, while the user may still be typing an address. */
const LOOKUP_DELAY_MS = 300;

/**
 * Stores a secret in the OS keychain. It can be replaced or removed, but never shown. A key
 * that was typed for one server is gone when the address changes to another.
 */
export function KeyField({ slot, label }: { slot: KeySlot; label: string }) {
  return <SlotField key={slotName(slot)} slot={slot} label={label} />;
}

/** Keys that were typed but not saved yet, as functions that save one and say if it worked. */
export const TypedKeys = createContext<Set<() => Promise<boolean>> | null>(null);

function SlotField({ slot, label }: { slot: KeySlot; label: string }) {
  const [key, setKey] = useState("");
  const [stored, setStored] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const id = useId();
  const first = useRef(slot); // stays the same as long as this field exists

  useEffect(() => {
    const look = () => ipc.hasKey(first.current).then(setStored, console.error);
    const timer = setTimeout(look, LOOKUP_DELAY_MS);
    return () => clearTimeout(timer);
  }, []);

  const write = (value: string | null) =>
    ipc.setKey(slot, value).then(
      () => {
        setKey("");
        setProblem(null);
        setStored(value !== null);
        return true;
      },
      (reason: unknown) => {
        setProblem(String(reason));
        return false;
      },
    );

  const typed = useContext(TypedKeys);
  useEffect(() => {
    if (!typed || key.trim() === "") return;
    const save = () => write(key);
    typed.add(save);
    return () => void typed.delete(save);
  });

  return (
    <form
      className="grid gap-1.5"
      onSubmit={(event) => {
        event.preventDefault();
        void write(key);
      }}
    >
      <label htmlFor={id} className="label">
        {label}
      </label>
      <div className="flex gap-2">
        <input
          id={id}
          type="password"
          className="field"
          value={key}
          placeholder={stored ? "Saved in your keychain" : "Paste your key"}
          autoComplete="off"
          onChange={(event) => setKey(event.target.value)}
        />
        <button type="submit" className="button" disabled={key.trim() === ""}>
          {stored ? "Replace" : "Save key"}
        </button>
        {stored && (
          <button type="button" className="button" onClick={() => void write(null)}>
            Remove
          </button>
        )}
      </div>
      {problem && <Problem>{problem}</Problem>}
    </form>
  );
}

export function Problem({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="problem">
      {children}
    </p>
  );
}
