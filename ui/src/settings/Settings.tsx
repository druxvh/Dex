import { useCallback, useEffect, useState } from "react";
import type { Settings as Saved } from "../bindings/Settings";
import { ipc, onEvent, type SettingsView } from "../lib/ipc";
import { AppearanceSection } from "./AppearanceSection";
import { HistorySection } from "./HistorySection";
import { ModelSection } from "./ModelSection";
import { Choices, Field, KeyField, Problem, Section, useKept } from "./parts";
import { VoiceSection } from "./VoiceSection";

const TABS = ["General", "Appearance", "History"] as const;
type Tab = (typeof TABS)[number];

/** The settings window. */
export function Settings() {
  const [view, setView] = useState<SettingsView | null>(null);
  const [draft, setDraft] = useState<Saved | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("General");
  const swapConnection = useKept<Saved["connection"]>();

  const refresh = useCallback(
    () =>
      ipc.loadSettings().then(
        (loaded) => {
          // Tabs load again when this changes, so keep it as long as nothing did.
          setView((current) =>
            JSON.stringify(current) === JSON.stringify(loaded) ? current : loaded,
          );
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

  const isMissing = view !== null && !(view.screen_allowed && view.control_allowed);
  useEffect(() => {
    if (!isMissing) return;
    // System Settings usually stays in front, so do not wait for the focus.
    const timer = setInterval(() => void refresh(), 1500);
    return () => clearInterval(timer);
  }, [isMissing, refresh]);

  if (!view || !draft) return problem && <Problem>{problem}</Problem>;

  const change = (part: Partial<Saved>) => setDraft({ ...draft, ...part });
  const changed = JSON.stringify(draft) !== JSON.stringify(view.settings);

  const save = async () => {
    setProblem(null);
    try {
      await ipc.saveSettings(draft);
      // The session may have started or ended meanwhile.
      setView((current) => current && { ...current, settings: draft });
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
      <div role="tablist" className="flex justify-center gap-1 border-b border-white/8 py-2.5">
        {TABS.map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            className="tab"
            aria-selected={tab === name}
            onClick={() => setTab(name)}
          >
            {name}
          </button>
        ))}
      </div>
      {tab === "Appearance" && (
        <main className="flex-1 overflow-y-auto px-7">
          <AppearanceSection
            appearance={draft.appearance}
            onChange={(appearance) => change({ appearance })}
          />
        </main>
      )}
      {tab === "History" && (
        <main className="flex-1 overflow-y-auto px-7">
          <HistorySection
            keep={draft.history}
            version={view}
            onChange={(history) => change({ history })}
          />
        </main>
      )}
      {/* Stays, so that a key that was typed but not saved is not lost. */}
      <main className="flex-1 overflow-y-auto px-7" hidden={tab !== "General"}>
        <Section
          title="Permissions"
          hint="After an update, macOS may show Dex as switched on but still block it. The button asks it again."
        >
          <Permission
            title="Screen Recording"
            hint="Lets Dex see what you are talking about. Reopen Dex after you allow it."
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
        <ModelSection choice={draft.model} onChange={(model) => change({ model })} />
        <VoiceSection settings={draft} onChange={change} />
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
              {
                value: "full_control",
                title: "Full control",
                hint: "Clicks, types and sends without asking.",
              },
            ]}
            onChange={(control) => change({ control })}
          />
          {draft.control === "full_control" && (
            <p className="text-[12px] text-white/60">
              Dex can delete, send and buy things, and a web page or email could trick it into that.
              Keep an eye on it. It still never types passwords, and asks before it changes its own
              settings.
            </p>
          )}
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
            onChange={(type) => {
              const { connection } = draft;
              const empty = type === "local" ? { type } : { type, url: "", room: "dex" };
              change({ connection: swapConnection(connection.type, connection, type, empty) });
            }}
          />
          {draft.connection.type === "livekit" && (
            <LivekitFields
              connection={draft.connection}
              onChange={(connection) => change({ connection })}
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

function LivekitFields(props: { connection: Livekit; onChange: (connection: Livekit) => void }) {
  const { connection, onChange } = props;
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
      <KeyField label="LiveKit API key" slot="livekit_key" />
      <KeyField label="LiveKit API secret" slot="livekit_secret" />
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
