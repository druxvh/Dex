import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it } from "vitest";
import type { SettingsView } from "../lib/ipc";
import { Settings } from "./Settings";

const view: SettingsView = {
  settings: {
    model: null,
    transcriber: null,
    voice: { type: "system" },
    control: "guarded",
    connection: { type: "local" },
  },
  keys: [],
  screen_allowed: true,
  control_allowed: false,
  active: false,
};

let calls: [string, unknown][] = [];

beforeEach(() => {
  calls = [];
  mockIPC(
    (command, args) => {
      calls.push([command, args]);
      if (command === "load_settings") return view;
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

it("stores a key without keeping it in the page", async () => {
  render(<Settings />);
  fireEvent.click(await screen.findByRole("radio", { name: /^OpenAI/ }));
  const field = screen.getByLabelText("API key");
  fireEvent.change(field, { target: { value: "test-value" } });
  fireEvent.click(screen.getByText("Save key"));

  await screen.findByText("Remove");
  expect(calls).toContainEqual(["set_key", { slot: "openai", key: "test-value" }]);
  expect((field as HTMLInputElement).value).toBe("");
});

it("saves the chosen model before starting", async () => {
  render(<Settings />);
  fireEvent.click(await screen.findByRole("radio", { name: /^Anthropic/ }));
  fireEvent.click(screen.getByText("Load models"));
  await screen.findByText("2 models available.");
  fireEvent.change(screen.getByLabelText("Model"), { target: { value: "model-b" } });
  fireEvent.click(screen.getByText("Start Dex"));

  await waitFor(() => expect(calls).toContainEqual(["set_session", { active: true }]));
  const saved = { provider: "anthropic", model: "model-b", base_url: null };
  expect(calls).toContainEqual([
    "save_settings",
    { settings: expect.objectContaining({ model: saved }) },
  ]);
});
