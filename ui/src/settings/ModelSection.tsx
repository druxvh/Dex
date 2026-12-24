import { useState } from "react";
import type { KeySlot } from "../bindings/KeySlot";
import type { ModelChoice } from "../bindings/ModelChoice";
import type { Provider } from "../bindings/Provider";
import { ipc } from "../lib/ipc";
import { Choices, Field, KeyField, Problem, Section } from "./parts";

const PROVIDERS: { value: Provider | "demo"; title: string; hint: string }[] = [
  { value: "demo", title: "Demo", hint: "A script. No key needed." },
  { value: "anthropic", title: "Anthropic", hint: "Claude models" },
  { value: "openai", title: "OpenAI", hint: "GPT models" },
  { value: "gemini", title: "Google", hint: "Gemini models" },
  { value: "compatible", title: "Other", hint: "OpenRouter, Groq, Ollama, LM Studio" },
];

type Props = {
  choice: ModelChoice | null;
  keys: KeySlot[];
  onChange: (choice: ModelChoice | null) => void;
  onStored: (slot: KeySlot, stored: boolean) => void;
};

/** Which model drives Dex, and the key to reach it. */
export function ModelSection({ choice, keys, onChange, onStored }: Props) {
  const [models, setModels] = useState<string[]>([]);
  const [status, setStatus] = useState<"ready" | "loading" | { problem: string }>("ready");

  const pick = (provider: Provider | "demo") => {
    setModels([]);
    setStatus("ready");
    // Model names mean nothing to another provider.
    onChange(provider === "demo" ? null : { provider, model: "", base_url: null });
  };
  const load = (from: ModelChoice) => {
    setStatus("loading");
    ipc.listModels(from).then(
      (found) => {
        setModels(found);
        setStatus(found.length > 0 ? "ready" : { problem: "The server lists no models." });
      },
      (reason: unknown) => setStatus({ problem: String(reason) }),
    );
  };

  return (
    <Section
      title="Model"
      hint="Bring your own key. Choose a model that can see images and use tools."
    >
      <Choices
        label="Provider"
        value={choice?.provider ?? "demo"}
        options={PROVIDERS}
        onChange={pick}
      />
      {choice && (
        <>
          {choice.provider === "compatible" && (
            <Field
              label="Server address"
              value={choice.base_url ?? ""}
              placeholder="http://localhost:11434/v1"
              onChange={(url) => onChange({ ...choice, base_url: url || null })}
            />
          )}
          <KeyField
            key={choice.provider}
            label={
              choice.provider === "compatible" ? "API key (if the server needs one)" : "API key"
            }
            slot={choice.provider}
            stored={keys.includes(choice.provider)}
            onStored={onStored}
          />
          <div className="flex items-end gap-2">
            <div className="flex-1">
              <Field
                label="Model"
                value={choice.model}
                placeholder={
                  models.length > 0 ? "Pick one of the list" : "Type a name or load the list"
                }
                suggestions={models}
                onChange={(model) => onChange({ ...choice, model })}
              />
            </div>
            <button
              type="button"
              className="button"
              disabled={status === "loading"}
              onClick={() => load(choice)}
            >
              {status === "loading" ? "Loading…" : "Load models"}
            </button>
          </div>
          {models.length > 0 && (
            <p className="text-[12px] text-white/50">{models.length} models available.</p>
          )}
          {typeof status === "object" && <Problem>{status.problem}</Problem>}
        </>
      )}
    </Section>
  );
}
