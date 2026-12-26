import { useEffect, useRef, useState } from "react";
import type { Accent } from "../bindings/Accent";
import type { Appearance } from "../bindings/Appearance";
import { ACCENTS, lookStyle } from "../lib/look";
import { usePagePointer } from "../lib/pointer";
import { initial, type Overlay } from "../overlay/model";
import type { Mood } from "../overlay/mood";
import { Notch } from "../overlay/Notch";
import { Card, Row, Section, Segments, Toggle } from "./parts";

type Props = { appearance: Appearance; onChange: (appearance: Appearance) => void };

/** How Dex looks on the screen, with a live preview. */
export function AppearanceSection({ appearance, onChange }: Props) {
  const change = (part: Partial<Appearance>) => onChange({ ...appearance, ...part });
  return (
    <>
      <div className="showcase">
        <Preview appearance={appearance} />
      </div>
      <Section title="Surface">
        <Card>
          <Surface appearance={appearance} onChange={onChange} />
        </Card>
      </Section>
      <Section title="Face">
        <Card>
          <EyeShapes appearance={appearance} onChange={onChange} />
          <Toggle
            title="Moods"
            hint="Smiles, blushes, gets sleepy, and follows the pointer with its eyes."
            value={appearance.expressive}
            onChange={(expressive) => change({ expressive })}
          />
          <Toggle
            title="Name"
            hint="The word dex next to the eyes, while nothing is going on."
            value={appearance.show_name}
            onChange={(show_name) => change({ show_name })}
          />
        </Card>
      </Section>
      <Section title="Layout">
        <Card>
          <Segments
            label="Size"
            value={appearance.size}
            options={[
              { value: "small", title: "Small", hint: "Out of the way." },
              { value: "medium", title: "Medium", hint: "The default." },
              { value: "large", title: "Large", hint: "Easier to read." },
            ]}
            onChange={(size) => change({ size })}
          />
          <Segments
            label="Place"
            value={appearance.position}
            options={[
              { value: "left", title: "Left", hint: "Top left corner." },
              { value: "center", title: "Centre", hint: "Below the camera." },
              { value: "right", title: "Right", hint: "Top right corner." },
            ]}
            onChange={(position) => change({ position })}
          />
        </Card>
      </Section>
      <Section title="What it shows" hint="Questions and problems always show.">
        <Card>
          <Toggle
            title="Captions"
            hint="What you and Dex say, as text."
            value={appearance.show_captions}
            onChange={(show_captions) => change({ show_captions })}
          />
          <Toggle
            title="Pointer ring"
            hint="Marks the pointer while Dex moves it, and the field it types into."
            value={appearance.show_hands}
            onChange={(show_hands) => change({ show_hands })}
          />
          <Toggle
            title="Fade when idle"
            hint="Never goes away: it is the sign that Dex can see your screen."
            value={appearance.when_idle === "fade"}
            onChange={(fade) => change({ when_idle: fade ? "fade" : "stay" })}
          />
        </Card>
      </Section>
    </>
  );
}

/** The few settings that say the most about how Dex looks. */
export function Look({ appearance, onChange }: Props) {
  return (
    <div className="grid gap-2.5">
      <Preview appearance={appearance} />
      <Card>
        <Surface appearance={appearance} onChange={onChange} />
        <EyeShapes appearance={appearance} onChange={onChange} />
      </Card>
    </div>
  );
}

function Surface({ appearance, onChange }: Props) {
  const change = (part: Partial<Appearance>) => onChange({ ...appearance, ...part });
  return (
    <>
      <Segments
        label="Background"
        value={appearance.background}
        options={[
          { value: "black", title: "Black", hint: "Solid, like the camera housing." },
          { value: "glass", title: "Glass", hint: "Blurs whatever is behind it." },
        ]}
        onChange={(background) => change({ background })}
      />
      {appearance.background === "glass" && (
        <label className="row">
          <span className="row-title flex-1">Darkness of the glass</span>
          <input
            type="range"
            className="range"
            min={15}
            max={90}
            step={5}
            value={appearance.tint}
            onChange={(event) => change({ tint: Number(event.target.value) })}
          />
          <span className="w-9 text-right tabular-nums">{appearance.tint}%</span>
        </label>
      )}
      <Row title="Accent" hint="For the light, the eyes and everything Dex points at.">
        <Swatches value={appearance.accent} onChange={(accent) => change({ accent })} />
      </Row>
      <Segments
        label="Light"
        value={appearance.beam}
        options={[
          { value: "glow", title: "Glow", hint: "Light falls out from under it while Dex works." },
          { value: "line", title: "Line", hint: "Only a thin line on the edge while Dex works." },
          { value: "off", title: "Off", hint: "No light." },
        ]}
        onChange={(beam) => change({ beam })}
      />
    </>
  );
}

function EyeShapes({ appearance, onChange }: Props) {
  return (
    <Segments
      label="Eyes"
      value={appearance.eyes}
      options={[
        { value: "pill", title: "Pill", hint: "Tall and narrow." },
        { value: "round", title: "Round", hint: "Two circles." },
        { value: "block", title: "Block", hint: "Wide, like a small robot." },
      ]}
      onChange={(eyes) => onChange({ ...appearance, eyes })}
    />
  );
}

function Swatches({ value, onChange }: { value: Accent; onChange: (accent: Accent) => void }) {
  return (
    <div role="radiogroup" aria-label="Accent colour" className="flex gap-2">
      {(Object.keys(ACCENTS) as Accent[]).map((accent) => (
        <label
          key={accent}
          className="swatch"
          style={{ background: `linear-gradient(135deg, ${ACCENTS[accent].join(", ")})` }}
        >
          <input
            type="radio"
            className="sr-only"
            name="accent"
            aria-label={accent}
            checked={accent === value}
            onChange={() => onChange(accent)}
          />
        </label>
      ))}
    </div>
  );
}

const says = (text: string): Overlay["lines"] => [{ id: 1, speaker: "agent", text, done: true }];
const running: Overlay = { ...initial, active: true };

type Scene = { title: string; mood: Mood; overlay: Overlay };
const plain = (title: string, mood: Mood): Scene => ({ title, mood, overlay: running });

/** What the preview can show: a mood, and what is in the notch meanwhile. */
const SCENES: { label: string; scenes: Scene[] }[] = [
  {
    label: "What it does",
    scenes: [
      plain("Idle", "idle"),
      { title: "Listening", mood: "listening", overlay: { ...running, state: "listening" } },
      { title: "Thinking", mood: "thinking", overlay: { ...running, state: "thinking" } },
      {
        title: "Speaking",
        mood: "speaking",
        overlay: {
          ...running,
          state: "speaking",
          lines: says("It’s in the menu, right up there."),
        },
      },
      { title: "Working", mood: "focused", overlay: { ...running, state: "thinking" } },
      plain("Done", "happy"),
      plain("Asking", "asking"),
      {
        title: "Worried",
        mood: "worried",
        overlay: { ...running, problem: "The server did not answer. Try again" },
      },
      plain("Stopped", "startled"),
      plain("Drowsy", "drowsy"),
      plain("Asleep", "asleep"),
      plain("Waking up", "waking"),
    ],
  },
  {
    label: "What you say to it",
    scenes: [
      { title: "Hey Dex", mood: "called", overlay: { ...running, state: "listening" } },
      plain("Hello", "greeted"),
      plain("Thanks", "thanked"),
      plain("Cool", "praised"),
      plain("Love you", "loved"),
      plain("You’re cute", "flattered"),
      plain("Good boy", "petted"),
      plain("Haha", "amused"),
      plain("Yay", "cheered"),
      plain("Let’s dance", "danced"),
      plain("Boo", "spooked"),
      plain("Bad Dex", "scolded"),
      plain("Good night", "dismissed"),
    ],
  },
];
const JUSTIFY = { left: "justify-start", center: "justify-center", right: "justify-end" };

/** How long the face is still before it shows the same mood once more. */
const AGAIN_MS = 160;

function Preview({ appearance }: { appearance: Appearance }) {
  const [shown, setShown] = useState<Scene | null>(null);
  const timer = useRef(0);
  usePagePointer();
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const play = (scene: Scene) => {
    window.clearTimeout(timer.current);
    if (scene === shown) {
      setShown(null);
      timer.current = window.setTimeout(() => setShown(scene), AGAIN_MS);
    } else setShown(scene);
  };
  const { mood, overlay } = shown ?? plain("", "idle");
  const look = { appearance, can_blur: true };
  return (
    <>
      <div
        inert
        className={`stage items-start ${JUSTIFY[appearance.position]}`}
        style={lookStyle(look)}
      >
        <Notch
          overlay={overlay}
          look={look}
          mood={appearance.expressive ? mood : undefined}
          preview
        />
      </div>
      {SCENES.map(({ label, scenes }) => (
        <fieldset key={label} className="scenes">
          <legend className="sr-only">{label}</legend>
          {scenes.map((scene) => (
            <button
              key={scene.title}
              type="button"
              className="chip"
              aria-pressed={scene === shown}
              onClick={() => play(scene)}
            >
              {scene.title}
            </button>
          ))}
        </fieldset>
      ))}
    </>
  );
}
