import { useCallback, useEffect, useState } from "react";
import type { KeySlot } from "../bindings/KeySlot";
import type { Settings as Saved } from "../bindings/Settings";
import { ipc, onEvent, type SettingsView } from "../lib/ipc";
import { ModelSection } from "./ModelSection";
import { Choices, Field, KeyField, Problem, Section } from "./parts";
import { VoiceSection } from "./VoiceSection";

/** The settings window. */
export function Settings() {
  const [view, setView] = useState<SettingsView | null>(null);
  const [draft, setDraft] = useState<Saved | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const refresh = useCallback(
    () =>
      ipc.loadSettings().then(
        (loaded) => {
          setView(loaded);
          setDraft((current) => current ?? loaded.settings);
        },
        (reason: unknown) => setProblem(String(reason)),
      ),
    [],
  );

  useEffect(() => {
    void refresh();
    // Permissions are granted in System Settings, so look again when the user comes back.
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    const stop = onEvent((event) => {
      if (event.type === "session") {
        setView((current) => current && { ...current, active: event.active });
      }
      if (event.type === "problem") setProblem(event.message);
    });
    return () => {
      window.removeEventListener("focus", onFocus);
      stop();
    };
  }, [refresh]);

  if (!view || !draft) return problem && <Problem>{problem}</Problem>;

  const change = (part: Partial<Saved>) => setDraft({ ...draft, ...part });
  const stored = (slot: KeySlot, isStored: boolean) => {
    const others = view.keys.filter((key) => key !== slot);
    setView({ ...view, keys: isStored ? [...others, slot] : others });
  };
  const changed = JSON.stringify(draft) !== JSON.stringify(view.settings);

  const save = async () => {
    setProblem(null);
    try {
      await ipc.saveSettings(draft);
      setView({ ...view, settings: draft });
      return true;
    } catch (reason) {
      setProblem(String(reason));
      return false;
    }
  };
  const toggle = async () => {
    if (!view.active && !(await save())) return;
    ipc.setSession(!view.active).catch((reason: unknown) => setProblem(String(reason)));
  };

  return (
    <div className="flex h-screen flex-col">
      <main className="flex-1 overflow-y-auto px-7">
        <Section title="Permissions" hint="macOS asks once. You can take them back any time.">
          <Permission
            title="Screen Recording"
            hint="Lets Dex see what you are talking about."
            allowed={view.screen_allowed}
            onOpen={() => ipc.openPermission("screen")}
          />
          <Permission
            title="Accessibility"
            hint="Lets Dex click and type, and lets Esc Esc stop it."
            allowed={view.control_allowed}
            onOpen={() => ipc.openPermission("control")}
          />
        </Section>
        <ModelSection
          choice={draft.model}
          keys={view.keys}
          onChange={(model) => change({ model })}
          onStored={stored}
        />
        <VoiceSection settings={draft} keys={view.keys} onChange={change} onStored={stored} />
        <Section
          title="Control"
          hint="Press Esc twice to stop Dex at once. Moving the mouse while it acts does the same."
        >
          <Choices
            label="Control"
            value={draft.control}
            options={[
              {
                value: "guide",
                title: "Guide",
                hint: "Dex only points. It never clicks or types.",
              },
              { value: "guarded", title: "Guarded", hint: "Asks before anything hard to undo." },
              { value: "ask_always", title: "Ask always", hint: "Asks before every action." },
            ]}
            onChange={(control) => change({ control })}
          />
        </Section>
        <Section
          title="Connection"
          hint="Dex can think inside this app, or on another machine over WebRTC."
        >
          <Choices
            label="Connection"
            value={draft.connection.type}
            options={[
              { value: "local", title: "This computer", hint: "Calls the model directly." },
              { value: "livekit", title: "LiveKit room", hint: "For a separate dex-worker." },
            ]}
            onChange={(type) =>
              change({ connection: type === "local" ? { type } : { type, url: "", room: "dex" } })
            }
          />
          {draft.connection.type === "livekit" && (
            <LivekitFields
              connection={draft.connection}
              keys={view.keys}
              onChange={(connection) => change({ connection })}
              onStored={stored}
            />
          )}
        </Section>
      </main>
      <footer className="flex items-center gap-3 border-t border-white/8 px-7 py-3.5">
        <div className="flex-1">{problem && <Problem>{problem}</Problem>}</div>
        <button type="button" className="button" disabled={!changed} onClick={() => void save()}>
          Save
        </button>
        <button type="button" className="button button-primary" onClick={() => void toggle()}>
          {view.active ? "Stop Dex" : "Start Dex"}
        </button>
      </footer>
    </div>
  );
}

type Livekit = Extract<Saved["connection"], { type: "livekit" }>;

function LivekitFields(props: {
  connection: Livekit;
  keys: KeySlot[];
  onChange: (connection: Livekit) => void;
  onStored: (slot: KeySlot, stored: boolean) => void;
}) {
  const { connection, keys, onChange, onStored } = props;
  return (
    <>
      <div className="grid grid-cols-2 gap-2">
        <Field
          label="Server address"
          value={connection.url}
          placeholder="wss://your-project.livekit.cloud"
          onChange={(url) => onChange({ ...connection, url })}
        />
        <Field
          label="Room"
          value={connection.room}
          onChange={(room) => onChange({ ...connection, room })}
        />
      </div>
      <KeyField
        label="LiveKit API key"
        slot="livekit_key"
        stored={keys.includes("livekit_key")}
        onStored={onStored}
      />
      <KeyField
        label="LiveKit API secret"
        slot="livekit_secret"
        stored={keys.includes("livekit_secret")}
        onStored={onStored}
      />
    </>
  );
}

function Permission(props: {
  title: string;
  hint: string;
  allowed: boolean;
  onOpen: () => Promise<void>;
}) {
  return (
    <div className="flex items-center gap-3 text-[13px]">
      <div className="flex-1">
        <p className="font-medium">{props.title}</p>
        <p className="text-[12px] text-white/50">{props.hint}</p>
      </div>
      {props.allowed ? (
        <span className="text-mint">Allowed</span>
      ) : (
        <button
          type="button"
          className="button"
          onClick={() => props.onOpen().catch(console.error)}
        >
          Open System Settings
        </button>
      )}
    </div>
  );
}
