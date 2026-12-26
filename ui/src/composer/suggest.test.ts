import { expect, it } from "vitest";
import { answer } from "./answers";
import { suggest, wantedApp } from "./suggest";

const apps = [
  { name: "Safari", icon: "data:image/png;base64,AA==" },
  { name: "Safari Technology Preview", icon: null },
];
const list = (text: string, found = apps) => suggest(text, answer(text), found);
const titles = (text: string, found = apps) => list(text, found).map(({ title }) => title);

it("shows what to try before anything is typed", () => {
  const examples = list("  ");
  expect(examples.length).toBeGreaterThan(3);
  for (const { actions, title } of examples) {
    expect(actions[0]).toMatchObject({ type: "fill", text: title });
    // Whatever is offered has to work: it is an answer, or it opens something.
    expect(answer(title) !== null || wantedApp(title)?.isClear, title).toBe(true);
  }
});

it("puts an answer first, and still lets people ask", () => {
  const [first, second] = list("15% of 240");
  expect(first?.actions[0]).toMatchObject({ type: "copy", text: "36" });
  expect(first?.actions.at(-1)).toMatchObject({ type: "ask", text: "15% of 240" });
  expect(second).toMatchObject({ id: "ask", hint: "Ask Dex" });
});

it("copies a colour in every way", () => {
  const copies = list("#ff8800")[0]?.actions.filter(({ type }) => type === "copy");
  expect(copies?.map(({ label }) => label)).toEqual(["Copy", "Copy RGB", "Copy HSL", "Copy OKLCH"]);
});

it("tries chance again, but nothing else", () => {
  const types = (text: string) => list(text)[0]?.actions.map(({ type }) => type);
  expect(types("flip a coin")).toContain("again");
  expect(types("2+2")).not.toContain("again");
});

it("opens applications with the words that need no model", () => {
  expect(titles("saf")).toEqual(["Safari", "Safari Technology Preview", "saf"]);
  expect(list("open saf")[0]).toMatchObject({
    hint: "Open",
    picture: apps[0]?.icon,
    actions: [{ type: "ask", text: "open Safari" }, { text: "quit Safari" }],
  });
  expect(list("quit saf")[0]).toMatchObject({
    hint: "Quit",
    actions: [{ type: "ask", text: "quit Safari" }, { text: "open Safari" }],
  });
  expect(titles("reply to Anna", [])).toEqual(["reply to Anna"]);
});

it("looks for the name and not for the verb", () => {
  expect(wantedApp(" open  Visual Studio ")).toMatchObject({ name: "Visual Studio", quits: false });
  expect(wantedApp("Quit mail")).toMatchObject({ name: "mail", quits: true });
  expect(wantedApp("notes")).toMatchObject({ name: "notes", isClear: false });
  expect(wantedApp("")).toBeNull();
  expect(wantedApp("write a long letter to my aunt about the garden")).toBeNull();
});
