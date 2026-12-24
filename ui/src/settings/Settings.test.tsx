import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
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
  screen_allowed: true,
  control_allowed: false,
  active: false,
};

let calls: [string, unknown][] = [];

beforeEach(() => {
  calls = [];
  mockWindows("settings");
  mockIPC(
    (command, args) => {
      calls.push([command, args]);
      if (command === "load_settings") return view;
      if (command === "has_key") return false;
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

it("asks for one key per server, and never carries a typed one over", async () => {
  render(<Settings />);
  fireEvent.click(await screen.findByRole("radio", { name: /^Other/ }));
  expect(screen.queryByText("Save key")).toBeNull();
  const address = screen.getByLabelText("Server address");
  fireEvent.change(address, { target: { value: "https://openrouter.ai/api/v1" } });
  const key = () => screen.getByLabelText<HTMLInputElement>(/^API key \(if/);
  fireEvent.change(key(), { target: { value: "for-openrouter" } });
  fireEvent.change(address, { target: { value: "https://openrouter.ai.evil.example/v1" } });
  expect(key().value).toBe("");

  fireEvent.change(address, { target: { value: "https://api.groq.com/openai/v1" } });
  fireEvent.click(screen.getByRole("radio", { name: /^Listen/ }));
  fireEvent.click(screen.getByRole("radio", { name: /^Server voice/ }));
  expect(screen.getAllByText("Save key")).toHaveLength(2); // the model's, and OpenAI's for both
  const server = screen.getByLabelText("Transcription server");
  fireEvent.change(server, { target: { value: "https://api.groq.com/openai/v1" } });
  expect(screen.getAllByText("Save key")).toHaveLength(2);
  fireEvent.change(server, { target: { value: "https://other.example/v1" } });
  expect(screen.getAllByText("Save key")).toHaveLength(3);
});

it("keeps what was entered while looking at another option", async () => {
  render(<Settings />);
  fireEvent.click(await screen.findByRole("radio", { name: /^OpenAI/ }));
  fireEvent.change(screen.getByLabelText("Model"), { target: { value: "model-b" } });
  fireEvent.click(screen.getByRole("radio", { name: /^Google/ }));
  expect(screen.getByLabelText<HTMLInputElement>("Model").value).toBe("");
  fireEvent.click(screen.getByRole("radio", { name: /^OpenAI/ }));
  expect(screen.getByLabelText<HTMLInputElement>("Model").value).toBe("model-b");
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
