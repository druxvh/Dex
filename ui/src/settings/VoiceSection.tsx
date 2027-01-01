import type { KeySlot } from "../bindings/KeySlot";
import type { Settings } from "../bindings/Settings";
import { keySlot, modelSlot, slotName } from "./keys";
import { LanguagePicker } from "./LanguagePicker";
import { Card, Field, KeyField, Section, Segments, useKept } from "./parts";

const OPENAI = "https://api.openai.com/v1";
/** Where `whisper.cpp` is, if it runs on this computer. */
const WHISPER = { base_url: "http://127.0.0.1:8910/v1", model: "small" };

type Props = {
  settings: Settings;
  onChange: (change: Partial<Settings>) => void;
};

/** How Dex hears and speaks. */
export function VoiceSection({ settings, onChange }: Props) {
  const { model, transcriber, listening, voice } = settings;
  const swapTranscriber = useKept<Settings["transcriber"]>();
  const swapEngine = useKept<NonNullable<Settings["transcriber"]>>();
  const swapVoice = useKept<Settings["voice"]>();
  // One field per server. The model section already has one for the model's.
  const shown = modelSlot(model);
  const server = transcriber && "base_url" in transcriber ? transcriber : null;
  const slots = [server, voice.type === "server" ? voice : null]
    .map((server) => server && keySlot(server.base_url))
    .filter((slot) => slot !== null)
    .filter((slot, index, all) => all.findIndex((other) => same(other, slot)) === index)
    .filter((slot) => !shown || !same(shown, slot));
  return (
    <>
      <Section
        title="Hearing"
        hint={
          settings.connection.type === "livekit"
            ? "With a LiveKit room, what you say goes to dex-worker, and the speech service there turns it into text."
            : server
              ? "Speech is detected on this computer, and only speech is sent to the server that turns it into text."
              : "Your voice never leaves this computer. The model only gets the words that are for Dex."
        }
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
              const empty = to === "on" ? { language: spoken() } : null;
              onChange({
                ...(from !== to && { transcriber: swapTranscriber(from, transcriber, to, empty) }),
                ...(value !== "off" && { listening: value }),
              });
            }}
          />
          {transcriber && (
            <Segments
              label="Speech to text"
              value={server ? "server" : "built_in"}
              options={[
                {
                  value: "built_in",
                  title: "TinyASR",
                  hint: "By Telegram, and part of Dex. Fast, free, offline, and it knows over 70 languages.",
                },
                {
                  value: "server",
                  title: "Whisper",
                  hint: "Or any other server with an OpenAI-style API, on this computer or elsewhere.",
                },
              ]}
              onChange={(to) => {
                const empty = to === "server" ? WHISPER : { language: spoken() };
                const from = server ? "server" : "built_in";
                onChange({ transcriber: swapEngine(from, transcriber, to, empty) });
              }}
            />
          )}
          {transcriber && "language" in transcriber && (
            <LanguagePicker
              value={transcriber.language}
              byName={listening === "by_name"}
              onChange={(language) => onChange({ transcriber: { language } })}
            />
          )}
          {server && (
            <div className="fields grid-cols-2">
              <Field
                label="Transcription server"
                value={server.base_url}
                onChange={(base_url) => onChange({ transcriber: { ...server, base_url } })}
              />
              <Field
                label="Transcription model"
                value={server.model}
                placeholder="whisper-1"
                onChange={(model) => onChange({ transcriber: { ...server, model } })}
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

/** The language of this computer, as Dex calls it. The list decides whether Dex knows it. */
function spoken() {
  const { language, script } = new Intl.Locale(navigator.language).maximize();
  if (language === "nb") return "no-Bokmål";
  if (language === "nn") return "no-Nynorsk";
  // These are written in two ways, and the country often tells which.
  const isWritten = ["zh", "uz"].includes(language) || (language === "sr" && script === "Latn");
  return isWritten ? `${language}-${script}` : language;
}

const same = (one: KeySlot, other: KeySlot) => slotName(one) === slotName(other);
