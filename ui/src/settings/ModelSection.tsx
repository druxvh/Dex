import { useState } from "react";
import type { ModelChoice } from "../bindings/ModelChoice";
import type { Pace } from "../bindings/Pace";
import type { Provider } from "../bindings/Provider";
import { ipc } from "../lib/ipc";
import { modelSlot } from "./keys";
import { Card, Choices, Field, KeyField, Problem, Section, Segments, useKept } from "./parts";

const PROVIDERS: { value: Provider | "demo"; title: string; hint: string }[] = [
  { value: "demo", title: "Demo", hint: "A script. No key needed." },
  { value: "anthropic", title: "Anthropic", hint: "Claude models" },
  { value: "openai", title: "OpenAI", hint: "GPT models" },
  { value: "gemini", title: "Google", hint: "Gemini models" },
  { value: "compatible", title: "Other", hint: "OpenRouter, Groq, Ollama, LM Studio" },
];

const PACES: { value: Pace; title: string; hint: string }[] = [
  { value: "quick", title: "Quick", hint: "Thinks as little as it can" },
  { value: "careful", title: "Careful", hint: "Thinks longer, for hard tasks" },
];

type Props = {
  choice: ModelChoice | null;
  onChange: (choice: ModelChoice | null) => void;
};

/** Which model drives Dex, and the key to reach it. */
export function ModelSection({ choice, onChange }: Props) {
  const [models, setModels] = useState<string[]>([]);
  const [status, setStatus] = useState<"ready" | "loading" | { problem: string }>("ready");

  const swap = useKept<ModelChoice | null>();
  const slot = modelSlot(choice);

  const pick = (provider: Provider | "demo") => {
    setModels([]);
    setStatus("ready");
    // Model names mean nothing to another provider.
    const pace = choice?.pace ?? "quick";
    const empty = provider === "demo" ? null : { provider, model: "", base_url: null, pace };
    onChange(swap(choice?.provider ?? "demo", choice, provider, empty));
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
    <>
      <Section title="Provider" hint="Bring your own key. It stays in your keychain.">
        <Choices
          label="Provider"
          value={choice?.provider ?? "demo"}
          options={PROVIDERS}
          onChange={pick}
        />
      </Section>
      {choice && (
        <Section title="Model" hint="It has to see images and use tools.">
          <Card>
            <div className="fields">
              {choice.provider === "compatible" && (
                <Field
                  label="Server address"
                  value={choice.base_url ?? ""}
                  placeholder="http://localhost:11434/v1"
                  onChange={(url) => onChange({ ...choice, base_url: url || null })}
                />
              )}
              {slot && (
                <KeyField
                  slot={slot}
                  label={typeof slot === "object" ? "API key (if the server needs one)" : "API key"}
                />
              )}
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
              {choice.provider === "gemini" && /\blive\b/.test(choice.model) && (
                <Problem>
                  Live models need another Google API than the one Dex uses. Pick a Flash or
                  Flash-Lite model.
                </Problem>
              )}
              {models.length > 0 && <p className="hint">{models.length} models available.</p>}
              {typeof status === "object" && <Problem>{status.problem}</Problem>}
            </div>
            {choice.provider !== "compatible" && (
              <Segments
                label="Pace"
                value={choice.pace}
                options={PACES}
                onChange={(pace) => onChange({ ...choice, pace })}
              />
            )}
          </Card>
        </Section>
      )}
    </>
  );
}
