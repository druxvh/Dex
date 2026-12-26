import { useState } from "react";
import type { Accent } from "../bindings/Accent";
import type { Appearance } from "../bindings/Appearance";
import { ACCENTS, lookStyle } from "../lib/look";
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
            hint="Gets sleepy, smiles, frowns and looks at what it does."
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

/** What the preview can show: a mood, and what is in the notch meanwhile. */
const SCENES: { title: string; mood: Mood; overlay: Overlay }[] = [
  { title: "Idle", mood: "idle", overlay: running },
  { title: "Listening", mood: "listening", overlay: { ...running, state: "listening" } },
  { title: "Thinking", mood: "thinking", overlay: { ...running, state: "thinking" } },
  {
    title: "Speaking",
    mood: "speaking",
    overlay: { ...running, state: "speaking", lines: says("It’s in the menu, right up there.") },
  },
  { title: "Working", mood: "focused", overlay: { ...running, state: "thinking" } },
  { title: "Happy", mood: "happy", overlay: running },
  { title: "Called", mood: "called", overlay: { ...running, state: "listening" } },
  { title: "Thanked", mood: "thanked", overlay: running },
  { title: "Cool", mood: "praised", overlay: running },
  { title: "Loved", mood: "loved", overlay: running },
  { title: "Curious", mood: "asking", overlay: running },
  { title: "Startled", mood: "startled", overlay: running },
  {
    title: "Worried",
    mood: "worried",
    overlay: { ...running, problem: "The server did not answer. Try again" },
  },
  { title: "Drowsy", mood: "drowsy", overlay: running },
  { title: "Asleep", mood: "asleep", overlay: running },
  { title: "Waking up", mood: "waking", overlay: running },
];
const JUSTIFY = { left: "justify-start", center: "justify-center", right: "justify-end" };

function Preview({ appearance }: { appearance: Appearance }) {
  const [shown, setShown] = useState(0);
  const scene = SCENES[shown] ?? SCENES[0];
  if (!scene) return null;
  const look = { appearance, can_blur: true };
  return (
    <>
      <div
        inert
        className={`stage items-start ${JUSTIFY[appearance.position]}`}
        style={lookStyle(look)}
      >
        <Notch
          overlay={scene.overlay}
          look={look}
          mood={appearance.expressive ? scene.mood : undefined}
          preview
        />
      </div>
      <div className="flex flex-wrap gap-1.5">
        {SCENES.map(({ title }, index) => (
          <button
            key={title}
            type="button"
            className="chip"
            aria-pressed={index === shown}
            onClick={() => setShown(index)}
          >
            {title}
          </button>
        ))}
      </div>
    </>
  );
}
