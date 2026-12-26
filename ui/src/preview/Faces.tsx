import { type CSSProperties, useState } from "react";
import type { EyeShape } from "../bindings/EyeShape";
import { lookStyle, PLAIN_LOOK } from "../lib/look";
import { MOODS } from "../overlay/faces";
import { initial } from "../overlay/model";
import { Notch } from "../overlay/Notch";

const SHAPES: EyeShape[] = ["pill", "round", "block"];

/** Every mood next to the others, large enough to judge how it is drawn. A click plays it again. */
export function Faces() {
  const [shape, setShape] = useState<EyeShape>("pill");
  const [played, setPlayed] = useState<Record<string, number>>({});
  const look = { ...PLAIN_LOOK, appearance: { ...PLAIN_LOOK.appearance, eyes: shape } };
  const style = { ...lookStyle(look), zoom: 2.4 } as CSSProperties;
  return (
    <main className="min-h-screen bg-[#d8dbe2] p-4 text-black">
      <nav className="mb-4 flex gap-2">
        {SHAPES.map((name) => (
          <button key={name} type="button" className="font-medium" onClick={() => setShape(name)}>
            {name}
          </button>
        ))}
      </nav>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(300px,1fr))] gap-x-3 gap-y-6">
        {MOODS.map((mood) => (
          <button
            key={mood}
            type="button"
            className="h-[190px] overflow-hidden text-xs"
            onClick={() => setPlayed({ ...played, [mood]: (played[mood] ?? 0) + 1 })}
          >
            {mood}
            <div style={style}>
              <Notch
                key={played[mood] ?? 0}
                overlay={{ ...initial, active: true }}
                look={look}
                mood={mood}
                preview
              />
            </div>
          </button>
        ))}
      </div>
    </main>
  );
}
