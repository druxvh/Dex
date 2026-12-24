import { type FormEvent, useEffect, useRef, useState } from "react";
import { ipc } from "../lib/ipc";

/** A text field for when speaking is not an option. */
export function Composer() {
  const field = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    const focus = () => field.current?.focus();
    focus();
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, []);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (text.trim() === "") return;
    const request = text;
    setText("");
    setProblem(null);
    ipc.sendText(request).catch((reason: unknown) => {
      setText(request);
      setProblem(String(reason));
    });
  };

  return (
    <form onSubmit={submit} className="flex h-screen flex-col items-center px-6 pt-4">
      <div className="composer-field">
        <input
          ref={field}
          value={text}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") ipc.closeComposer().catch(console.error);
          }}
          aria-label="Ask Dex"
          placeholder="Ask Dex, or tell it what to do"
          autoComplete="off"
          spellCheck={false}
        />
        <kbd>⏎</kbd>
      </div>
      {problem && (
        <p role="alert" className="mt-2 text-xs text-amber-300">
          {problem}
        </p>
      )}
    </form>
  );
}
