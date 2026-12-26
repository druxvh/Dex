import { useReducedMotion } from "motion/react";
import { type RefObject, useEffect, useState } from "react";
import { lookStyle, PLAIN_LOOK } from "../../ui/src/lib/look";
import { useStrokes } from "../../ui/src/lib/pointer";
import { Notch } from "../../ui/src/overlay/Notch";
import { KIND, type Phrase, STROKED, useDex } from "./phrases";
import { Reveal, useInView } from "./Reveal";

/** Larger than on a Mac, because here it is all about the face. */
const SIZE = 1.85;
const STYLE = { ...lookStyle(PLAIN_LOOK), "--size": SIZE };
/** How long a phrase stays before the next one, until the visitor takes over. */
const NEXT_MS = 3600;

/** A large notch to be nice to. */
export function Kind({ section }: { section: RefObject<HTMLElement | null> }) {
  const [overlay, play] = useDex();
  const [said, setSaid] = useState<Phrase | null>(null);
  const [isTaken, setTaken] = useState(useReducedMotion() ?? false);
  const [isTouched, setTouched] = useState(false);
  const isSeen = useInView(section, { margin: "-25% 0px -25% 0px" });

  const say = (phrase: Phrase) => {
    setSaid(phrase);
    play(phrase.steps);
  };
  // It shows what it can do until somebody talks to it.
  useEffect(() => {
    if (!isSeen || isTaken) return;
    const next = () => {
      const at = said ? KIND.indexOf(said) + 1 : 1;
      const phrase = KIND[at % KIND.length];
      if (!phrase) return;
      setSaid(phrase);
      play(phrase.steps);
    };
    const timer = window.setTimeout(next, said ? NEXT_MS : 700);
    return () => window.clearTimeout(timer);
  }, [isSeen, isTaken, said, play]);
  useStrokes(isTouched, (kind) => {
    setTaken(true);
    setSaid(null);
    play(STROKED[kind]);
  });

  return (
    <section className="kind" ref={section}>
      <Reveal>
        <h2>Be nice to it</h2>
        <p>
          Say hello, tell it a joke, or stroke it with the pointer. It notices, and that takes no
          AI.
        </p>
        <nav>
          {KIND.map((phrase) => (
            <button
              key={phrase.say}
              type="button"
              className="button"
              aria-pressed={phrase === said}
              onClick={() => {
                setTaken(true);
                say(phrase);
              }}
            >
              {phrase.say}
            </button>
          ))}
        </nav>
      </Reveal>
      <Reveal className="mac">
        <div className="mac-glass" style={STYLE} aria-hidden="true">
          <picture className="mac-paper">
            <img src="./desk-day.webp" alt="" loading="lazy" data-by="light" />
            <img src="./desk-night.webp" alt="" loading="lazy" data-by="dark" />
          </picture>
          <div
            className="mac-notch"
            onPointerEnter={() => setTouched(true)}
            onPointerLeave={() => setTouched(false)}
          >
            <Notch overlay={overlay} look={PLAIN_LOOK} scale={SIZE} />
          </div>
        </div>
      </Reveal>
    </section>
  );
}
