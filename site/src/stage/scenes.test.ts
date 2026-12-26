import { expect, it } from "vitest";
import { answer } from "../../../ui/src/composer/answers";
import { initial, type Overlay, reduce } from "../../../ui/src/overlay/model";
import { appsLike } from "../apps";
import { EXAMPLES } from "../Try";
import { type Beat, type Desk, EMPTY, lengthOf, SCENES } from "./scenes";

/** Plays a scene without waiting, and returns what is left at its end. */
function play(beats: Beat[], start: Partial<Desk>) {
  let overlay: Overlay = { ...initial, active: true };
  let desk: Desk = { ...EMPTY, ...start };
  const typed: string[] = [];
  for (const beat of beats) {
    if (typeof beat === "string") continue;
    if ("dex" in beat) overlay = reduce(overlay, beat.dex);
    if ("opens" in beat) desk = { ...desk, open: [...desk.open, beat.opens] };
    if ("desk" in beat) {
      desk = { ...desk, ...beat.desk };
      if (beat.desk.typed) typed.push(beat.desk.typed);
    }
  }
  return { overlay, desk, typed };
}
const scene = (id: string) => {
  const found = SCENES.find((one) => one.id === id);
  if (!found) throw new Error(`there is no scene ${id}`);
  return found;
};

it("leaves nothing behind for the next scene", () => {
  for (const { id, start, beats } of SCENES) {
    for (const theme of ["light", "dark"] as const) {
      const { overlay, desk } = play(beats(theme), start);
      expect(overlay, id).toMatchObject({ state: "idle", asking: null, doing: null });
      expect(desk, id).toMatchObject({ keys: null, typed: null });
      expect(lengthOf(beats(theme)), id).toBeGreaterThan(5_000);
    }
  }
});

it("asks before it sends something, like the app", () => {
  const { start, beats } = scene("works");
  const all = beats("light");
  const place = (is: (beat: Exclude<Beat, string>) => boolean) =>
    all.findIndex((beat) => typeof beat !== "string" && is(beat));
  const asks = place((beat) => "asks" in beat && beat.asks === "send");
  const yes = place((beat) => "desk" in beat && beat.desk.keys === "⌥ Y");
  const goes = place((beat) => "point" in beat && beat.point === "send");
  expect(asks).toBeGreaterThan(0);
  expect(yes).toBeGreaterThan(asks);
  expect(goes).toBeGreaterThan(yes);
  expect(play(all, start).desk.isSent).toBe(true);
});

it("points at the theme that is not on", () => {
  const marked = (theme: "light" | "dark") =>
    scene("shows")
      .beats(theme)
      .flatMap((beat) => (typeof beat !== "string" && "mark" in beat ? [beat.mark] : []));
  expect(marked("light")).toEqual(["Dark"]);
  expect(marked("dark")).toEqual(["Light"]);
});

it("types only what the box has an answer to", () => {
  const { start, beats } = scene("types");
  const { typed, desk } = play(beats("light"), start);
  expect(typed).toContain("15% of 240");
  expect(answer("15% of 240")?.value).toBe("36");
  expect(typed).toContain("3pm London in Tokyo");
  expect(answer("3pm London in Tokyo")?.kind).toBe("time");
  expect(typed.at(-1)).toBe("open mu");
  expect(appsLike("mu").map(({ name }) => name)).toEqual(["Music"]);
  expect(desk.open).toEqual(["Music"]);
  for (const example of EXAMPLES) expect(answer(example), example).not.toBeNull();
});
