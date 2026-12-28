import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AccountView, HistoryEntry, SettingsView } from "../lib/ipc";
import { PLAIN_LOOK } from "../lib/look";
import { Settings } from "./Settings";

const view: SettingsView = {
  settings: {
    model: null,
    transcriber: null,
    listening: "by_name",
    voice: { type: "system" },
    control: "guarded",
    commands: false,
    pointer: "normal",
    connection: { type: "local" },
    appearance: PLAIN_LOOK.appearance,
    history: "month",
    welcomed: true,
  },
  screen_allowed: true,
  control_allowed: false,
  sound_allowed: true,
  active: false,
};

const click: HistoryEntry = {
  id: 1,
  at: 1_798_000_000_000,
  kind: "done",
  summary: "Click “Send”",
  detail: "",
  asked: true,
};
let history: HistoryEntry[] = [];
let calls: [string, unknown][] = [];
let sound: boolean | null;
let allowed = false;
let welcomed = true;
let refused: string | null = null;
let saving: Promise<void> | null = null;
let account: AccountView = { available: false, profile: null };

vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);

beforeEach(() => {
  // jsdom has no pictures.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  localStorage.setItem("sign-in-skipped", "yes");
  calls = [];
  allowed = false;
  sound = true;
  history = [click];
  welcomed = true;
  refused = null;
  saving = null;
  account = { available: false, profile: null };
  mockWindows("settings");
  mockIPC(
    (command, args) => {
      calls.push([command, args]);
      if (command === "load_settings") {
        const settings = { ...view.settings, welcomed };
        return { ...view, settings, control_allowed: allowed, sound_allowed: sound };
      }
      if (command === "save_settings") {
        const { settings } = args as { settings: SettingsView["settings"] };
        if (settings.model?.model === "") throw "Choose a model.";
        return saving;
      }
      if (command === "set_key" && refused) throw refused;
      if (command === "load_account") return account;
      if (command === "sign_in_ways") {
        return { google: false, github: true, apple: false, email: true };
      }
      if (command === "sign_in") return { name: "Ada Lovelace", email: "ada@example.com" };
      if (command === "has_key") return false;
      if (command === "load_history") return history;
      if (command === "clear_history") history = [];
      if (command === "list_models") return ["model-a", "model-b"];
    },
    { shouldMockEvents: true },
  );
});

afterEach(async () => {
  cleanup();
  await new Promise((done) => setTimeout(done)); // unsubscribing takes a moment
  clearMocks();
});

const open = async (page: string) =>
  fireEvent.click(await screen.findByRole("button", { name: page }));

it("notices a permission that is allowed while the window stays in the background", async () => {
  render(<Settings />);
  expect(await screen.findAllByText("Allowed")).toHaveLength(2);
  allowed = true;
  await waitFor(() => expect(screen.getAllByText("Allowed")).toHaveLength(3), { timeout: 4_000 });
});

it("asks for the sound of other applications only where that is possible", async () => {
  sound = false;
  render(<Settings />);
  await screen.findByText("System Audio Recording");
  // The one for the mouse and keyboard comes first.
  fireEvent.click(screen.getAllByRole("button", { name: "Allow" })[1] as HTMLElement);
  await waitFor(() => expect(calls).toContainEqual(["open_permission", { permission: "sound" }]));
  cleanup();
  sound = null;
  render(<Settings />);
  await screen.findByText("Accessibility");
  expect(screen.queryByText("System Audio Recording")).toBeNull();
});

it("does not load the history again while it waits for a permission", async () => {
  render(<Settings />);
  await open("History");
  await screen.findByText(/Click “Send”/);
  const asked = (name: string) => calls.filter(([command]) => command === name).length;
  await waitFor(() => expect(asked("load_settings")).toBeGreaterThan(1), { timeout: 4_000 });
  expect(asked("load_history")).toBe(1);
});

it("explains what full control means, and saves it", async () => {
  render(<Settings />);
  fireEvent.click(await screen.findByRole("radio", { name: /^Full control/ }));
  screen.getByText(/never types passwords/);
  screen.getByText(/With full control they run at once/);
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() =>
    expect(calls).toContainEqual([
      "save_settings",
      { settings: { ...view.settings, control: "full_control" } },
    ]),
  );
});

it("saves the speed of the pointer", async () => {
  render(<Settings />);
  const speeds = within(await screen.findByRole("radiogroup", { name: "Pointer speed" }));
  expect(speeds.getByLabelText<HTMLInputElement>("Normal").checked).toBe(true);
  fireEvent.click(speeds.getByLabelText("Slow"));
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() =>
    expect(calls).toContainEqual([
      "save_settings",
      { settings: { ...view.settings, pointer: "slow" } },
    ]),
  );
});

it("keeps commands off until they are switched on", async () => {
  render(<Settings />);
  const toggle = await screen.findByRole("switch", { name: /^Run commands/ });
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(toggle);
  fireEvent.click(screen.getByText("Save"));
  await waitFor(() =>
    expect(calls).toContainEqual([
      "save_settings",
      { settings: { ...view.settings, commands: true } },
    ]),
  );
});

it("warns about Gemini models that Dex cannot use", async () => {
  render(<Settings />);
  await open("Model");
  fireEvent.click(await screen.findByRole("radio", { name: /^Google/ }));
  const model = screen.getByLabelText("Model");
  fireEvent.change(model, { target: { value: "gemini-3.8-live" } });
  screen.getByText(/Live models need another/);
  fireEvent.change(model, { target: { value: "gemini-3.8-flash" } });
  expect(screen.queryByText(/Live models need another/)).toBeNull();
});

it("stores a key without keeping it in the page", async () => {
  render(<Settings />);
  await open("Model");
  fireEvent.click(await screen.findByRole("radio", { name: /^OpenAI/ }));
  const field = screen.getByLabelText("API key");
  fireEvent.change(field, { target: { value: "test-value" } });
  fireEvent.click(screen.getByText("Save key"));

  await screen.findByText("Remove");
  expect(calls).toContainEqual(["set_key", { slot: "openai", key: "test-value" }]);
  expect((field as HTMLInputElement).value).toBe("");
});

it("asks for one key per server, and never carries a typed one over", async () => {
  render(<Settings />);
  await open("Model");
  fireEvent.click(await screen.findByRole("radio", { name: /^Other/ }));
  expect(screen.queryByText("Save key")).toBeNull();
  const address = screen.getByLabelText("Server address");
  fireEvent.change(address, { target: { value: "https://openrouter.ai/api/v1" } });
  const key = () => screen.getByLabelText<HTMLInputElement>(/^API key \(if/);
  fireEvent.change(key(), { target: { value: "for-openrouter" } });
  fireEvent.change(address, { target: { value: "https://openrouter.ai.evil.example/v1" } });
  expect(key().value).toBe("");

  fireEvent.change(address, { target: { value: "https://api.groq.com/openai/v1" } });
  await open("Voice");
  fireEvent.click(screen.getByRole("radio", { name: /Hey Dex/ }));
  fireEvent.click(screen.getByRole("radio", { name: /^Server voice/ }));
  expect(screen.getAllByText("Save key")).toHaveLength(2); // the model's, and OpenAI's for both
  const server = screen.getByLabelText("Transcription server");
  fireEvent.change(server, { target: { value: "https://api.groq.com/openai/v1" } });
  expect(screen.getAllByText("Save key")).toHaveLength(2);
  fireEvent.change(server, { target: { value: "https://other.example/v1" } });
  expect(screen.getAllByText("Save key")).toHaveLength(3);
});

it("listens for the name first, and for everything only if asked to", async () => {
  render(<Settings />);
  await open("Voice");
  const choices = screen.getByRole("radiogroup", { name: "Microphone" });
  const pick = (name: RegExp) => fireEvent.click(within(choices).getByRole("radio", { name }));
  pick(/Hey Dex/);
  screen.getByText(/rests until it hears its name/);
  const server = () => screen.queryByLabelText<HTMLInputElement>("Transcription server");
  fireEvent.change(server() as HTMLInputElement, { target: { value: "http://localhost:1/v1" } });
  pick(/^Always/);
  expect(server()?.value).toBe("http://localhost:1/v1");
  pick(/^Typing only/);
  expect(server()).toBeNull();
  pick(/^Always/);
  expect(server()?.value).toBe("http://localhost:1/v1");
});

it("keeps what was entered while looking at another option", async () => {
  render(<Settings />);
  await open("Model");
  fireEvent.click(await screen.findByRole("radio", { name: /^OpenAI/ }));
  fireEvent.change(screen.getByLabelText("Model"), { target: { value: "model-b" } });
  fireEvent.click(screen.getByRole("radio", { name: /^Google/ }));
  expect(screen.getByLabelText<HTMLInputElement>("Model").value).toBe("");
  fireEvent.click(screen.getByRole("radio", { name: /^OpenAI/ }));
  expect(screen.getByLabelText<HTMLInputElement>("Model").value).toBe("model-b");
});

it("saves the chosen model before starting", async () => {
  render(<Settings />);
  await open("Model");
  fireEvent.click(await screen.findByRole("radio", { name: /^Anthropic/ }));
  fireEvent.click(screen.getByText("Load models"));
  await screen.findByText("2 models available.");
  fireEvent.change(screen.getByLabelText("Model"), { target: { value: "model-b" } });
  fireEvent.click(screen.getByText("Start Dex"));

  await waitFor(() => expect(calls).toContainEqual(["set_session", { active: true }]));
  const saved = { provider: "anthropic", model: "model-b", base_url: null, pace: "quick" };
  expect(calls).toContainEqual([
    "save_settings",
    { settings: expect.objectContaining({ model: saved }) },
  ]);
});

it("previews a new look and saves it", async () => {
  render(<Settings />);
  await open("Model");
  fireEvent.click(await screen.findByRole("radio", { name: /^OpenAI/ }));
  await open("Appearance");
  fireEvent.click(screen.getByRole("radio", { name: /^Glass/ }));
  fireEvent.click(screen.getByRole("radio", { name: "rose" }));
  fireEvent.click(screen.getByRole("button", { name: "Asleep" }));
  expect(document.querySelector(".glass")?.getAttribute("data-background")).toBe("glass");
  expect(document.querySelector("[data-mood]")?.getAttribute("data-mood")).toBe("asleep");
  expect(calls.some(([command]) => command === "set_glass")).toBe(false); // only a preview

  await open("Model");
  expect(screen.getByRole<HTMLInputElement>("radio", { name: /^OpenAI/ }).checked).toBe(true);
  fireEvent.click(screen.getByRole("radio", { name: /^Demo/ }));
  fireEvent.click(screen.getByText("Save"));
  const appearance = { ...PLAIN_LOOK.appearance, background: "glass", accent: "rose" };
  await waitFor(() =>
    expect(calls).toContainEqual([
      "save_settings",
      { settings: expect.objectContaining({ appearance }) },
    ]),
  );
});

it("shows the history and clears it", async () => {
  render(<Settings />);
  await open("History");
  await screen.findByText("Click “Send” (you allowed it)");
  fireEvent.click(screen.getByText("Clear history"));
  await screen.findByText("Nothing yet.");
});

it("welcomes new people, and saves what they chose at the end", async () => {
  welcomed = false;
  render(<Settings />);
  await screen.findByText("Meet Dex");
  const next = (name = "Continue") => fireEvent.click(screen.getByRole("button", { name }));
  next("Get started");
  screen.getByText("Screen Recording");
  next();
  screen.getByRole("radio", { name: /^Demo/ });
  next();
  fireEvent.click(screen.getByRole("radio", { name: /^Guide/ }));
  next();
  fireEvent.click(screen.getByRole("radio", { name: "rose" }));
  next();
  expect(calls.some(([command]) => command === "save_settings")).toBe(false);
  next("Start Dex");
  await waitFor(() => expect(calls).toContainEqual(["set_session", { active: true }]));
  const appearance = { ...PLAIN_LOOK.appearance, accent: "rose" };
  expect(calls).toContainEqual([
    "save_settings",
    { settings: { ...view.settings, control: "guide", appearance, welcomed: true } },
  ]);
  screen.getByRole("button", { name: "General" });
});

it("keeps a key that was typed during the welcome, or says why not", async () => {
  welcomed = false;
  refused = "The keychain is locked.";
  render(<Settings />);
  fireEvent.click(await screen.findByRole("button", { name: "Get started" }));
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  fireEvent.click(screen.getByRole("radio", { name: /^Google/ }));
  fireEvent.change(screen.getByLabelText("API key"), { target: { value: "test-value" } });
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  await screen.findByText("The keychain is locked.");
  screen.getByText("Choose a brain");

  refused = null;
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  await screen.findByText("Who is in charge?");
  expect(calls).toContainEqual(["set_key", { slot: "gemini", key: "test-value" }]);
});

it("skips the welcome even if a model is only half chosen", async () => {
  welcomed = false;
  render(<Settings />);
  fireEvent.click(await screen.findByRole("button", { name: "Get started" }));
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  fireEvent.click(screen.getByRole("radio", { name: /^Anthropic/ }));
  fireEvent.click(screen.getByRole("button", { name: "Skip" }));
  await screen.findByRole("button", { name: "General" });
  expect(calls).toContainEqual([
    "save_settings",
    { settings: { ...view.settings, welcomed: true } },
  ]);
  screen.getByText("Unsaved changes");
});

it("keeps what is changed while it saves", async () => {
  render(<Settings />);
  fireEvent.click(await screen.findByRole("radio", { name: /^Guide/ }));
  let saved = () => {};
  saving = new Promise((done) => {
    saved = done;
  });
  fireEvent.click(screen.getByText("Save"));
  fireEvent.click(screen.getByRole("radio", { name: /^Ask always/ }));
  saved();
  await new Promise((done) => setTimeout(done, 20));
  expect(screen.getByRole<HTMLInputElement>("radio", { name: /^Ask always/ }).checked).toBe(true);
  screen.getByText("Unsaved changes");
});

it("begins with the sign-in, until it is skipped", async () => {
  localStorage.clear();
  welcomed = false;
  render(<Settings />);
  fireEvent.click(await screen.findByRole("button", { name: "Skip for now" }));
  await screen.findByText("Meet Dex");
  cleanup();
  render(<Settings />);
  await screen.findByText("Meet Dex");
  expect(screen.queryByRole("button", { name: "Skip for now" })).toBeNull();
});

it("neither keeps nor sends what is typed while no accounts are connected", async () => {
  localStorage.clear();
  render(<Settings />);
  fireEvent.click(await screen.findByRole("button", { name: "Sign up" }));
  screen.getByText("Sign up for Dex");
  const password = screen.getByLabelText<HTMLInputElement>("Password");
  const email = screen.getByLabelText<HTMLInputElement>("Email");
  fireEvent.change(email, { target: { value: "ada@example.com" } });
  fireEvent.change(password, { target: { value: "not-a-real-one" } });
  const before = calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Sign up" }));
  await screen.findByText(/not connected yet/);
  expect([email.value, password.value]).toEqual(["", ""]);
  expect(JSON.stringify(calls.slice(before))).not.toContain("not-a-real-one");
  expect(JSON.stringify(localStorage)).not.toContain("ada@example.com");

  fireEvent.click(screen.getByRole("button", { name: /Back/ }));
  screen.getByText("Sign in to Dex");
});

it("signs in with what the project offers", async () => {
  localStorage.clear();
  welcomed = false;
  account = { available: true, profile: null };
  render(<Settings />);
  const github = await screen.findByRole("button", { name: "Continue with GitHub" });
  expect(screen.queryByText("Continue with Google")).toBeNull();
  expect(screen.queryByLabelText("Password")).toBeNull();
  fireEvent.click(github);
  await screen.findByText("Hello, Ada");
  expect(calls).toContainEqual(["sign_in", { way: "github" }]);
});

it("says on the sign-in page why Dex did not start", async () => {
  localStorage.clear();
  render(<Settings />);
  await screen.findByRole("button", { name: "Skip for now" });
  await emit("dex", { type: "problem", message: "The key is missing" });
  await screen.findByText("The key is missing");
});

it("shows the sign-in again when asked to", async () => {
  render(<Settings />);
  await open("Account");
  const row = screen.getByText("Show the sign-in page").closest(".row") as HTMLElement;
  fireEvent.click(within(row).getByText("Show"));
  await screen.findByRole("button", { name: "Skip for now" });
});

it("signs out", async () => {
  account = { available: true, profile: { name: null, email: "ada@example.com" } };
  render(<Settings />);
  await open("Account");
  screen.getByText("ada@example.com");
  fireEvent.click(screen.getByText("Sign out"));
  await screen.findByRole("button", { name: "Continue with GitHub" });
  expect(calls.some(([command]) => command === "sign_out")).toBe(true);
});
