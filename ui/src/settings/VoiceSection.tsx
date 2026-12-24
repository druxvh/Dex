import type { KeySlot } from "../bindings/KeySlot";
import type { Settings } from "../bindings/Settings";
import { Choices, Field, KeyField, Section } from "./parts";

const OPENAI = "https://api.openai.com/v1";

type Props = {
  settings: Settings;
  keys: KeySlot[];
  onChange: (change: Partial<Settings>) => void;
  onStored: (slot: KeySlot, stored: boolean) => void;
};

/** How Dex hears and speaks. */
export function VoiceSection({ settings, keys, onChange, onStored }: Props) {
  const { transcriber, voice } = settings;
  const usesServer = transcriber !== null || voice.type === "server";
  return (
    <Section
      title="Voice"
      hint="Speech is detected on this computer. Only what you say is sent to be transcribed."
    >
      <Choices
        label="Hearing"
        value={transcriber ? "on" : "off"}
        options={[
          { value: "off", title: "Typing only", hint: "The microphone stays off." },
          { value: "on", title: "Listen", hint: "Talk to Dex, and interrupt it any time." },
        ]}
        onChange={(value) =>
          onChange({ transcriber: value === "on" ? { base_url: OPENAI, model: "" } : null })
        }
      />
      {transcriber && (
        <div className="grid grid-cols-2 gap-2">
          <Field
            label="Transcription server"
            value={transcriber.base_url}
            onChange={(base_url) => onChange({ transcriber: { ...transcriber, base_url } })}
          />
          <Field
            label="Transcription model"
            value={transcriber.model}
            placeholder="whisper-1"
            onChange={(model) => onChange({ transcriber: { ...transcriber, model } })}
          />
        </div>
      )}
      <Choices
        label="Speaking"
        value={voice.type}
        options={[
          { value: "system", title: "System voice", hint: "Built in, free and offline." },
          { value: "server", title: "Server voice", hint: "Any OpenAI-style speech API." },
          { value: "silent", title: "Captions only", hint: "Dex makes no sound." },
        ]}
        onChange={(type) =>
          onChange({
            voice:
              type === "server" ? { type, base_url: OPENAI, model: "", voice: "alloy" } : { type },
          })
        }
      />
      {voice.type === "server" && (
        <div className="grid grid-cols-3 gap-2">
          <Field
            label="Speech server"
            value={voice.base_url}
            onChange={(base_url) => onChange({ voice: { ...voice, base_url } })}
          />
          <Field
            label="Speech model"
            value={voice.model}
            placeholder="tts-1"
            onChange={(model) => onChange({ voice: { ...voice, model } })}
          />
          <Field
            label="Voice"
            value={voice.voice}
            onChange={(name) => onChange({ voice: { ...voice, voice: name } })}
          />
        </div>
      )}
      {usesServer && (
        <KeyField
          label="Speech API key (OpenAI’s server can use your OpenAI key instead)"
          slot="speech"
          stored={keys.includes("speech")}
          onStored={onStored}
        />
      )}
    </Section>
  );
}
