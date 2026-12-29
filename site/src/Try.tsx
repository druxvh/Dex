import { useEffect, useRef, useState } from "react";
import { RATES_URL } from "../../ui/src/composer/answers";
import { Box } from "../../ui/src/composer/Box";
import { type Host, useBox } from "../../ui/src/composer/useBox";
import { copyText } from "../../ui/src/lib/copy";
import { lookStyle, PLAIN_LOOK } from "../../ui/src/lib/look";
import { appsLike } from "./apps";
import { MIXTURES } from "./colours";
import { Dither } from "./Dither";
import { silk } from "./fields";
import { Reveal } from "./Reveal";
import { useTheme } from "./theme";

/** The page works things out like the app does. It cannot do more than that. */
export const PAGE: Host = {
  findApps: async (text) => appsLike(text),
  copy: copyText,
  rates: () => fetch(RATES_URL).then((answer) => answer.json()),
  ask: async (text) => {
    throw /^(open|quit) /.test(text)
      ? "Only the app can reach your Mac. This page can’t."
      : "That one is for the app. This page only works things out.";
  },
};

export const EXAMPLES = [
  "15% of 240",
  "$100 in rupees",
  "5'11 in cm",
  "3pm London in Tokyo",
  "days until new year",
  "#ff7d9c",
  "password 24",
  "flip a coin",
];
const LETTER_MS = 34;

export function Try() {
  const box = useBox(PAGE);
  const field = useRef<HTMLInputElement>(null);
  const [example, setExample] = useState<{ text: string; round: number } | null>(null);
  const { theme } = useTheme();
  const type = useRef(box.setText);
  useEffect(() => {
    type.current = box.setText;
  });
  useEffect(() => {
    if (!example) return;
    const letters = Array.from(example.text);
    const timers = letters.map((_, index) =>
      window.setTimeout(
        () => type.current(letters.slice(0, index + 1).join("")),
        index * LETTER_MS,
      ),
    );
    return () => timers.forEach(window.clearTimeout);
  }, [example]);

  return (
    <section className="try" id="type">
      <Reveal className="heading">
        <h2>Or type. This one works.</h2>
        <p>It’s the box from the app, running on this page. What you type stays here.</p>
      </Reveal>
      <Reveal className="try-panel">
        <Dither field={silk} ramps={MIXTURES[theme].try} />
        <div className="try-box" style={lookStyle(PLAIN_LOOK)}>
          <Box box={box} look={PLAIN_LOOK} open hangs={false} field={field} />
        </div>
      </Reveal>
      <Reveal className="chips">
        {EXAMPLES.map((text) => (
          <button
            key={text}
            type="button"
            className="button"
            onClick={() => {
              setExample({ text, round: (example?.round ?? 0) + 1 });
              // On a phone, that would open the keyboard on top of the answer.
              if (window.matchMedia("(hover: hover)").matches) {
                field.current?.focus({ preventScroll: true });
              }
            }}
          >
            {text}
          </button>
        ))}
      </Reveal>
    </section>
  );
}
