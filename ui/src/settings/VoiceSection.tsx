import type { KeySlot } from "../bindings/KeySlot";
import type { Settings } from "../bindings/Settings";
import { keySlot, modelSlot, slotName } from "./keys";
import { Card, Field, KeyField, Section, Segments, useKept } from "./parts";

const OPENAI = "https://api.openai.com/v1";

type Props = {
  settings: Settings;
  onChange: (change: Partial<Settings>) => void;
};

/** How Dex hears and speaks. */
export function VoiceSection({ settings, onChange }: Props) {
  const { model, transcriber, listening, voice } = settings;
  const swapTranscriber = useKept<Settings["transcriber"]>();
  const swapVoice = useKept<Settings["voice"]>();
  // One field per server. The model section already has one for the model's.
  const shown = modelSlot(model);
  const slots = [transcriber, voice.type === "server" ? voice : null]
    .map((server) => server && keySlot(server.base_url))
    .filter((slot) => slot !== null)
    .filter((slot, index, all) => all.findIndex((other) => same(other, slot)) === index)
    .filter((slot) => !shown || !same(shown, slot));
  return (
    <>
      <Section
        title="Hearing"
        hint="Speech is detected on this computer, and only speech is sent to the server that turns it into text."
      >
        <Card>
          <Segments
            label="Microphone"
            value={transcriber ? listening : "off"}
            options={[
              {
                value: "by_name",
                title: "“Hey Dex”",
                hint: "Dex rests until it hears its name. Music and other people are ignored.",
              },
              {
                value: "always",
                title: "Always",
                hint: "Every word is a request, and speaking interrupts Dex.",
              },
              { value: "off", title: "Typing only", hint: "The microphone stays off." },
            ]}
            onChange={(value) => {
              const [from, to] = [transcriber ? "on" : "off", value === "off" ? "off" : "on"];
              const empty = to === "on" ? { base_url: OPENAI, model: "whisper-1" } : null;
              onChange({
                ...(from !== to && { transcriber: swapTranscriber(from, transcriber, to, empty) }),
                ...(value !== "off" && { listening: value }),
              });
            }}
          />
          {transcriber && (
            <div className="fields grid-cols-2">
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
        </Card>
      </Section>
      <Section title="Speaking">
        <Card>
          <Segments
            label="Voice output"
            value={voice.type}
            options={[
              { value: "system", title: "System voice", hint: "Built in, free and offline." },
              { value: "server", title: "Server voice", hint: "Any OpenAI-style speech API." },
              { value: "silent", title: "Captions only", hint: "Dex makes no sound." },
            ]}
            onChange={(type) => {
              const empty =
                type === "server"
                  ? { type, base_url: OPENAI, model: "tts-1", voice: "alloy" }
                  : { type };
              onChange({ voice: swapVoice(voice.type, voice, type, empty) });
            }}
          />
          {voice.type === "server" && (
            <div className="fields grid-cols-3">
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
        </Card>
      </Section>
      {slots.length > 0 && (
        <Section title="Keys for speech" hint="Local servers usually need none.">
          <Card>
            <div className="fields">
              {slots.map((slot) => (
                <KeyField
                  key={slotName(slot)}
                  slot={slot}
                  label={`API key for ${slotName(slot)}`}
                />
              ))}
            </div>
          </Card>
        </Section>
      )}
    </>
  );
}

const same = (one: KeySlot, other: KeySlot) => slotName(one) === slotName(other);
