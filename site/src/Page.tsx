import { type RefObject, useRef, useState } from "react";
import { copyText } from "../../ui/src/lib/copy";
import { lookStyle, PLAIN_LOOK } from "../../ui/src/lib/look";
import { Notch } from "../../ui/src/overlay/Notch";
import { Corner, Perch } from "./Fixed";
import { Hero } from "./hero/Hero";
import { KIND, useDex } from "./kind";
import { CODE, Get } from "./links";
import { Reveal } from "./Reveal";
import { Stage } from "./stage/Stage";
import { Try } from "./Try";
import { Walk } from "./Walk";
import { Wordmark } from "./Wordmark";

export function Page() {
  const kind = useRef<HTMLElement>(null);
  return (
    <>
      <main>
        <Hero />
        <Stage />
        <Try />
        <Walk />
        <Kind section={kind} />
        <Facts />
        <Begin />
      </main>
      <Foot />
      <Corner />
      <Perch other={kind} />
    </>
  );
}

const LARGE = {
  ...PLAIN_LOOK,
  appearance: { ...PLAIN_LOOK.appearance, size: "large" as const },
};

/** A large notch to be nice to. */
function Kind({ section }: { section: RefObject<HTMLElement | null> }) {
  const [overlay, play] = useDex();
  return (
    <section className="kind" ref={section}>
      <Reveal>
        <h2>Be nice to it</h2>
        <p>Call it, thank it, tell it you love it. It notices, and that takes no AI.</p>
        <nav>
          {KIND.map(({ say, steps }) => (
            <button key={say} type="button" className="button" onClick={() => play(steps)}>
              {say}
            </button>
          ))}
        </nav>
      </Reveal>
      <Reveal className="mac">
        <div className="mac-glass" style={lookStyle(LARGE)} aria-hidden="true">
          <picture className="mac-paper">
            <img src="./desk-day.webp" alt="" loading="lazy" data-by="light" />
            <img src="./desk-night.webp" alt="" loading="lazy" data-by="dark" />
          </picture>
          <div className="mac-notch">
            <Notch overlay={overlay} look={LARGE} />
          </div>
        </div>
      </Reveal>
    </section>
  );
}

const FACTS: [name: string, value: string][] = [
  [
    "Your screen",
    "Dex looks only while it works on something. Those pictures go to the AI you chose.",
  ],
  [
    "Your say",
    "It starts out careful: it asks before anything that looks hard to undo, such as sending or deleting, and before it opens a website.",
  ],
  ["Your mouse", "Move it, or press Esc twice, and Dex lets go at once."],
  ["Your passwords", "It never types into a password field, whatever a page or an email tells it."],
  ["Your keys", "In your keychain, each for one server."],
  [
    "With AI",
    "Claude, GPT, Gemini, or any server with OpenAI’s API: OpenRouter, Groq, Ollama on your Mac.",
  ],
  ["Without AI", "Apps, volume, music, scrolling and everything the box works out."],
  ["Runs on", "macOS 13 or later, on Apple silicon."],
];

function Facts() {
  return (
    <section className="facts">
      <Reveal>
        <h2>It’s still your Mac</h2>
      </Reveal>
      <dl>
        {FACTS.map(([name, value]) => (
          <Reveal key={name} className="fact">
            <dt>{name}</dt>
            <dd>{value}</dd>
          </Reveal>
        ))}
      </dl>
    </section>
  );
}

const COMMANDS = `git clone ${CODE}.git
cd Dex && npm ci
npm run app`;

function Begin() {
  const [isCopied, setCopied] = useState(false);
  const copy = () =>
    copyText(COMMANDS).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1600);
      },
      () => {},
    );
  return (
    <section className="begin">
      <Reveal>
        <h2>Go on, say something</h2>
        <p>
          Dex is early, so for now you build it yourself, with Rust, Node and CMake. The first start
          is a demo that needs no key.
        </p>
        <div className="code">
          <pre>{COMMANDS}</pre>
          <button type="button" className="button" onClick={copy}>
            {isCopied ? "Copied" : "Copy"}
          </button>
        </div>
        <nav>
          <Get />
          <a className="button" href={`${CODE}/blob/main/docs/ARCHITECTURE.md`}>
            How it works
          </a>
        </nav>
      </Reveal>
    </section>
  );
}

function Foot() {
  return (
    <footer>
      <div className="foot-line">
        <p>
          The valley is no photo.{" "}
          <a href={`${CODE}/blob/main/site/art/valley.glsl`}>A few hundred lines of code</a> draw
          it.
        </p>
        <p>
          <a href={CODE}>GitHub</a>
        </p>
      </div>
      <Wordmark />
    </footer>
  );
}
