import { useEffect, useRef, useState } from "react";
import { MIXTURES } from "./colours";
import { Dither } from "./Dither";
import { silk } from "./fields";
import { Reveal, useInView } from "./Reveal";
import { useTheme } from "./theme";

const STEPS = [
  {
    photo: "general",
    name: "Keeps to your limits",
    text: "Let it only point, ask before anything risky, ask every time, or do everything. Press Esc twice and it stops at once.",
  },
  {
    photo: "model",
    name: "Thinks with any AI",
    text: "Claude, GPT, Gemini, or a model on your own Mac through Ollama. You bring the key, and it stays in your keychain.",
  },
  {
    photo: "voice",
    name: "Waits for its name",
    text: "Music and other people don’t set it off. It rests until it hears “Dex”, and you can always type instead.",
  },
  {
    photo: "appearance",
    name: "Dresses to match",
    text: "Black or frosted glass, another colour, other eyes, small or large, in the middle or in a corner.",
  },
] as const;

/** The app's own window, one part at a time, with the names of all parts next to it. */
export function Walk() {
  const list = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(0);
  useEffect(() => {
    if (!list.current) return;
    const seen = new IntersectionObserver(
      (entries) => {
        const entry = entries.find(({ isIntersecting }) => isIntersecting);
        if (entry) setNow(Number((entry.target as HTMLElement).dataset.index));
      },
      { rootMargin: "-46% 0px -46% 0px" },
    );
    for (const step of list.current.children) seen.observe(step);
    return () => seen.disconnect();
  }, []);
  return (
    <section className="walk" aria-label="How you set it up">
      <ol className="walk-names">
        {STEPS.map(({ photo, name }, index) => (
          <li key={photo} data-now={index === now}>
            <a href={`#${photo}`}>{name}</a>
          </li>
        ))}
      </ol>
      <div className="walk-steps" ref={list}>
        {STEPS.map(({ photo, name, text }, index) => (
          <article key={photo} id={photo} data-index={index}>
            <Reveal>
              <h3>{name}</h3>
              <Photo name={photo} title={name} />
              <p>{text}</p>
            </Reveal>
          </article>
        ))}
      </div>
    </section>
  );
}

type PhotoProps = { name: (typeof STEPS)[number]["photo"]; title: string };

/** A photo of the app on dithered silk, which moves while somebody can see it. */
function Photo({ name, title }: PhotoProps) {
  const { theme } = useTheme();
  const frame = useRef<HTMLDivElement>(null);
  const isSeen = useInView(frame, { margin: "-20% 0px -20% 0px" });
  return (
    <div className="frame" ref={frame}>
      <Dither field={silk} ramps={MIXTURES[theme][name]} moving={isSeen} />
      <img
        src={`./${name}.webp`}
        alt={`Dex’s settings: ${title}`}
        width={1760}
        height={1282}
        loading="lazy"
      />
    </div>
  );
}
