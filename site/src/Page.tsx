import { AnimatePresence } from "motion/react";
import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import { lookStyle, PLAIN_LOOK } from "../../ui/src/lib/look";
import type { Overlay } from "../../ui/src/overlay/model";
import { Notch } from "../../ui/src/overlay/Notch";
import { MIXTURES } from "./colours";
import { Dither } from "./Dither";
import { useDex } from "./dex";
import { type Field, halo, hills, letters, silk } from "./fields";
import { KIND, REST, SCENES } from "./scenes";

const CODE = "https://github.com/druxvh/Dex";
/** The address of the signed disk image, once there is one. */
const DOWNLOAD: string | null = null;

/** GitHub's own mark. */
const GITHUB =
  "M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z";

const look = (size: "small" | "medium" | "large") => ({
  ...PLAIN_LOOK,
  appearance: { ...PLAIN_LOOK.appearance, size },
});

export function Page() {
  const [overlay, play] = useDex();
  // Folds up while there is a larger one.
  const [folded, setFolded] = useState(false);
  const small = useIsNarrow();
  const size = look(small ? "small" : "medium");
  return (
    <>
      <div className="perch" style={lookStyle(size)} aria-hidden="true">
        <AnimatePresence>
          {overlay.active && !folded && <Notch key="notch" overlay={overlay} look={size} />}
        </AnimatePresence>
      </div>
      {/* On a phone, the notch needs the whole width while it has something to say. */}
      <Capsule makesWay={small && !folded && isWide(overlay)} />
      <main>
        <Hero />
        <Phrases onSay={(index) => play(SCENES[index]?.steps ?? REST)} />
        <Tour />
        <Kind onShown={setFolded} />
        <Promises />
      </main>
      <End onShown={setFolded} />
    </>
  );
}

function useIsNarrow() {
  const [query] = useState(() => window.matchMedia("(max-width: 640px)"));
  const [narrow, setNarrow] = useState(query.matches);
  useEffect(() => {
    const follow = () => setNarrow(query.matches);
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, [query]);
  return narrow;
}

const Get = () =>
  DOWNLOAD ? (
    <a className="button button-main" href={DOWNLOAD}>
      Download for Mac
    </a>
  ) : (
    <a className="button button-main" href={`${CODE}#run-it`}>
      Get it on GitHub
    </a>
  );

/** Whether there is anything below the eyes. */
const isWide = ({ state, lines, asking, doing }: Overlay) =>
  state === "listening" || lines.length > 0 || asking !== null || doing !== null;

/** The way to the code, once the first section is out of sight. */
function Capsule({ makesWay }: { makesWay: boolean }) {
  const [passed, setPassed] = useState(false);
  const shown = passed && !makesWay;
  useEffect(() => {
    const hero = document.querySelector(".hero");
    if (!hero) return;
    const seen = new IntersectionObserver(([entry]) => entry && setPassed(!entry.isIntersecting));
    seen.observe(hero);
    return () => seen.disconnect();
  }, []);
  return (
    <a className="capsule" href={CODE} data-shown={shown} inert={!shown}>
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path d={GITHUB} />
      </svg>
      GitHub
    </a>
  );
}

const night = () => hills;

function Hero() {
  return (
    <section className="hero">
      <Dither field={night} torch />
      <div className="hero-words">
        <h1>
          Your Mac,
          <br />
          hands free
        </h1>
        <p className="hero-text">
          Say what you want. Dex sees your screen, then clicks, types and searches for you.
        </p>
        <nav>
          <Get />
          <a className="button" href="#say">
            See what it does
          </a>
        </nav>
      </div>
    </section>
  );
}

/** Calls back when an element begins or ends to cross the middle of the window. */
function useMiddle(element: RefObject<HTMLElement | null>, onChange: (inside: boolean) => void) {
  const call = useRef(onChange);
  useEffect(() => {
    call.current = onChange;
  });
  useEffect(() => {
    if (!element.current) return;
    const seen = new IntersectionObserver(
      ([entry]) => entry && call.current(entry.isIntersecting),
      {
        rootMargin: "-45% 0px -45% 0px",
      },
    );
    seen.observe(element.current);
    return () => seen.disconnect();
  }, [element]);
}

/** Requests in large letters. The one in the middle of the window is played in the notch. */
function Phrases({ onSay }: { onSay: (index: number) => void }) {
  const list = useRef<HTMLOListElement>(null);
  const [now, setNow] = useState(-1);
  const say = useRef(onSay);
  // Whoever goes on reading gets a quiet notch.
  useMiddle(list, (inside) => {
    if (!inside) setNow(-1);
  });
  useEffect(() => {
    say.current = onSay;
  });

  useEffect(() => {
    if (!list.current) return;
    const seen = new IntersectionObserver(
      (entries) => {
        const entry = entries.find(({ isIntersecting }) => isIntersecting);
        if (entry) setNow(Number((entry.target as HTMLElement).dataset.index));
      },
      { rootMargin: "-46% 0px -46% 0px" },
    );
    for (const item of list.current.children) seen.observe(item);
    return () => seen.disconnect();
  }, []);
  useEffect(() => {
    // Whoever scrolls past does not want to hear all of them.
    const timer = setTimeout(() => say.current(now), 260);
    return () => clearTimeout(timer);
  }, [now]);

  return (
    <section className="phrases" id="say">
      <h2>“Hey Dex…”</h2>
      <ol ref={list}>
        {SCENES.map(({ say: words, note }, index) => (
          <li key={words} className="phrase" data-index={index} data-now={now === index}>
            <button
              type="button"
              className="phrase-words"
              onClick={() => (now === index ? onSay(index) : setNow(index))}
            >
              {words}
            </button>
            <p className="phrase-note">{note}</p>
          </li>
        ))}
      </ol>
    </section>
  );
}

const TOUR = [
  {
    photo: "general",
    title: "You decide how far it goes",
    text: "Let it only point, ask before anything risky, ask every time, or do everything. Press Esc twice and it stops at once.",
  },
  {
    photo: "model",
    title: "Bring the AI you like",
    text: "Anthropic, OpenAI, Google, or a model on your own Mac through Ollama. You use your own key, and it stays in your keychain.",
  },
  {
    photo: "voice",
    title: "It rests until you call",
    text: "Music and other people don’t set it off. It waits for its name, and you can always type instead.",
  },
  {
    photo: "appearance",
    title: "Make it yours",
    text: "Black or frosted glass, another colour, other eyes, small or large, in the middle or in a corner.",
  },
] as const;

/** Photos of the app's own window. The one that belongs to the text in view is shown. */
function Tour() {
  const texts = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(0);
  useEffect(() => {
    if (!texts.current) return;
    const seen = new IntersectionObserver(
      (entries) => {
        const entry = entries.find(({ isIntersecting }) => isIntersecting);
        if (entry) setNow(Number((entry.target as HTMLElement).dataset.index));
      },
      { rootMargin: "-48% 0px -48% 0px" },
    );
    for (const text of texts.current.children) seen.observe(text);
    return () => seen.disconnect();
  }, []);
  return (
    <section className="tour">
      <div className="tour-texts" ref={texts}>
        {TOUR.map(({ photo, title, text }, index) => (
          <article key={photo} className="step" data-index={index} data-now={now === index}>
            <h2 className="step-title">{title}</h2>
            <p className="step-text">{text}</p>
            <Photo name={photo} title={title} />
          </article>
        ))}
      </div>
      <div className="tour-stage" aria-hidden="true">
        {TOUR.map(({ photo }, index) => (
          <Photo key={photo} name={photo} title="" shown={now === index} />
        ))}
      </div>
    </section>
  );
}

type PhotoProps = { name: keyof typeof MIXTURES; title: string; shown?: boolean };

/** A photo of the app on dithered silk. Only the one that is shown moves. */
function Photo({ name, title, shown = true }: PhotoProps) {
  return (
    <div className="frame" data-shown={shown}>
      <Dither field={silk} ramps={MIXTURES[name]} moving={shown} />
      <img
        src={`./${name}.png`}
        alt={title && `Dex’s settings: ${title}`}
        width={1760}
        height={1282}
        loading="lazy"
        className="photo"
      />
    </div>
  );
}

const glow = () => halo;

/** A large notch to be nice to. */
function Kind({ onShown }: { onShown: (shown: boolean) => void }) {
  const [overlay, play] = useDex();
  const section = useRef<HTMLElement>(null);
  useMiddle(section, onShown);
  const large = look("large");
  return (
    <section className="kind" ref={section}>
      <Dither field={glow} />
      <h2>Be nice to it</h2>
      <div className="kind-notch" style={lookStyle(large)} aria-hidden="true">
        {overlay.active && <Notch overlay={overlay} look={large} />}
      </div>
      <nav>
        {KIND.map(({ say, steps }) => (
          <button key={say} type="button" className="button" onClick={() => play(steps)}>
            {say}
          </button>
        ))}
      </nav>
    </section>
  );
}

const PROMISES = [
  ["It looks only while it works", "At rest, Dex doesn’t look at your screen."],
  ["It stays out of password fields", "In every mode, whatever a page or an email asks for."],
  ["You can grab the mouse", "Move it while Dex is busy, and Dex lets go."],
  [
    "You know where things go",
    "While Dex works, pictures of your screen go to the AI provider you chose. Your keys stay in your keychain.",
  ],
];

function Promises() {
  return (
    <section className="promises">
      <h2>It’s still your Mac</h2>
      <dl>
        {PROMISES.map(([title, text]) => (
          <div key={title}>
            <dt>{title}</dt>
            <dd>{text}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

const COMMANDS = `git clone ${CODE}.git
cd Dex && npm ci
npm run app`;

function End({ onShown }: { onShown: (shown: boolean) => void }) {
  const footer = useRef<HTMLElement>(null);
  useMiddle(footer, onShown);
  const [copied, setCopied] = useState(false);
  const wordmark = useWordmark();
  const copy = () =>
    navigator.clipboard.writeText(COMMANDS).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1600);
      },
      () => {},
    );
  return (
    <footer ref={footer}>
      <div className="end">
        <h2>Try saying something</h2>
        <p className="end-text">
          For macOS 13 and later, on Apple silicon. You need Rust, Node and CMake to build it. The
          first start is a demo that needs no key.
        </p>
        <div className="code">
          <pre>{COMMANDS}</pre>
          <button type="button" className="button copy" onClick={copy}>
            {copied ? "Copied" : "Copy"}
          </button>
        </div>
        <nav>
          <Get />
          <a className="button" href={`${CODE}/blob/main/docs/ARCHITECTURE.md`}>
            How it works
          </a>
        </nav>
      </div>
      {wordmark && <Dither field={wordmark} ramps={MIXTURES.all} className="wordmark-large" />}
    </footer>
  );
}

/** The name as a picture, once its font is there. */
function useWordmark(): ((columns: number, rows: number) => Field) | null {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    document.fonts.load("italic 300 100px 'Exo 2'").then(
      () => setReady(true),
      () => setReady(true),
    );
  }, []);
  const field = useCallback((columns: number, rows: number) => {
    const canvas = document.createElement("canvas");
    canvas.width = columns;
    canvas.height = rows;
    const context = canvas.getContext("2d", { willReadFrequently: true });
    if (!context) return letters(() => 0, 1);
    const font = (size: number) => `italic 300 ${size}px "Exo 2", sans-serif`;
    context.font = font(100);
    const wide = context.measureText("dex").width;
    const size = Math.min((columns * 0.86 * 100) / wide, rows * 1.18);
    context.font = font(size);
    context.textAlign = "center";
    context.lineWidth = size * 0.028;
    context.lineJoin = "round";
    context.fillText("dex", columns / 2, rows * 0.93);
    context.strokeText("dex", columns / 2, rows * 0.93); // light letters lose their dots
    const { data } = context.getImageData(0, 0, columns, rows);
    return letters((x, y) => {
      const column = Math.round(x * rows + columns / 2);
      const row = Math.round(y * rows);
      return (data[(row * columns + column) * 4 + 3] ?? 0) / 255;
    }, columns / rows);
  }, []);
  return ready ? field : null;
}
