import { type ReactNode, useId, useState } from "react";
import type { KeySlot } from "../bindings/KeySlot";
import { ipc } from "../lib/ipc";

/** One topic in the settings window. */
export function Section(props: { title: string; hint: string; children: ReactNode }) {
  return (
    <section className="grid gap-3 border-t border-white/8 py-6 first:border-t-0">
      <header>
        <h2 className="text-[15px] font-semibold">{props.title}</h2>
        <p className="mt-0.5 text-[13px] text-white/55">{props.hint}</p>
      </header>
      {props.children}
    </section>
  );
}

/** Radio buttons with an explanation under each. */
export function Choices<T extends string>(props: {
  label: string;
  value: T;
  options: { value: T; title: string; hint: string }[];
  onChange: (value: T) => void;
}) {
  const name = useId();
  return (
    <div
      role="radiogroup"
      aria-label={props.label}
      className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-2"
    >
      {props.options.map(({ value, title, hint }) => (
        <label key={value} className="choice">
          <input
            type="radio"
            className="sr-only"
            name={name}
            checked={props.value === value}
            onChange={() => props.onChange(value)}
          />
          <span className="block text-[13px] font-medium">{title}</span>
          <span className="block text-[12px] leading-snug text-white/50">{hint}</span>
        </label>
      ))}
    </div>
  );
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
    <label className="grid gap-1 text-[12px] text-white/60">
      {props.label}
      <input
        className="field text-white"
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

/** Stores a secret in the OS keychain. It can be replaced or removed, but never shown. */
export function KeyField(props: {
  label: string;
  slot: KeySlot;
  stored: boolean;
  onStored: (slot: KeySlot, stored: boolean) => void;
}) {
  const { slot, stored, onStored } = props;
  const [key, setKey] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const id = useId();

  const write = (value: string | null) =>
    ipc.setKey(slot, value).then(
      () => {
        setKey("");
        setProblem(null);
        onStored(slot, value !== null);
      },
      (reason: unknown) => setProblem(String(reason)),
    );

  return (
    <form
      className="grid gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        void write(key);
      }}
    >
      <label htmlFor={id} className="text-[12px] text-white/60">
        {props.label}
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
    <p role="alert" className="text-[12px] text-amber-300">
      {children}
    </p>
  );
}
