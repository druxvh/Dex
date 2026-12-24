import { type FormEvent, useEffect, useRef, useState } from "react";
import { useGlass } from "../lib/glass";
import { ipc } from "../lib/ipc";
import { type Look, lookStyle, PLAIN_LOOK } from "../lib/look";

const RADIUS = 12;

/** A text field for when speaking is not an option. */
export function Composer() {
  const field = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [look, setLook] = useState<Look>(PLAIN_LOOK);
  const { background } = look.appearance;
  useGlass(panel, RADIUS, look.can_blur && background === "glass");
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    const focus = () => {
      field.current?.focus();
      ipc.loadAppearance().then(setLook, console.error);
    };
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
    <form
      onSubmit={submit}
      className="flex h-screen flex-col items-center px-[24px] pt-[16px]"
      style={lookStyle(look)}
    >
      <div ref={panel} className="composer-field" data-background={background}>
        <span className="brand-eyes" aria-hidden="true" />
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
        <p role="alert" className="problem mt-2">
          {problem}
        </p>
      )}
    </form>
  );
}
