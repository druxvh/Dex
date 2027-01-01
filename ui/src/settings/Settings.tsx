import { useCallback, useEffect, useRef, useState } from "react";
import type { Settings as Saved } from "../bindings/Settings";
import { Icon, type IconName } from "../lib/Icon";
import { type AccountView, ipc, onEvent, type Profile, type SettingsView } from "../lib/ipc";
import { AccountSection } from "./AccountSection";
import { AppearanceSection } from "./AppearanceSection";
import { Gate, wasSkipped } from "./Gate";
import { HistorySection } from "./HistorySection";
import { ModelSection } from "./ModelSection";
import {
  Card,
  Choices,
  Field,
  KeyField,
  Problem,
  Row,
  Section,
  Segments,
  Toggle,
  useKept,
} from "./parts";
import { VoiceSection } from "./VoiceSection";
import { Welcome } from "./Welcome";

const PAGES = {
  General: { icon: "general", about: "What Dex may do, and where it thinks." },
  Model: { icon: "model", about: "Who answers when you ask for something." },
  Voice: { icon: "voice", about: "How Dex hears you and talks back." },
  Appearance: { icon: "appearance", about: "How Dex looks on your screen." },
  History: { icon: "history", about: "What Dex did on this computer." },
  Account: { icon: "account", about: "Who you are to Dex. You do not need one." },
} satisfies Record<string, { icon: IconName; about: string }>;
type Page = keyof typeof PAGES;

/** The settings window. */
export function Settings() {
  const [view, setView] = useState<SettingsView | null>(null);
  const [draft, setDraft] = useState<Saved | null>(null);
  const [account, setAccount] = useState<AccountView>({ available: false, profile: null });
  const [problem, setProblem] = useState<string | null>(null);
  const [page, setPage] = useState<Page>("General");
  const [isAtGate, setAtGate] = useState(() => !wasSkipped());

  const refresh = useCallback(
    () =>
      Promise.all([ipc.loadSettings(), ipc.loadAccount()]).then(
        ([loaded, account]) => {
          setAccount(account);
          // Pages load again when this changes, so keep it as long as nothing did.
          setView((current) =>
            JSON.stringify(current) === JSON.stringify(loaded) ? current : loaded,
          );
          setDraft((current) => current ?? loaded.settings);
        },
        (reason: unknown) => setProblem(String(reason)),
      ),
    [],
  );

  const saves = useRef(0);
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

  const isMissing =
    view !== null && !(view.screen_allowed && view.control_allowed && view.sound_allowed !== false);
  useEffect(() => {
    if (!isMissing) return;
    // System Settings usually stays in front, so do not wait for the focus.
    const timer = setInterval(() => void refresh(), 1500);
    return () => clearInterval(timer);
  }, [isMissing, refresh]);

  if (!view || !draft)
    return (
      problem && (
        <div className="p-6 pt-14">
          <Problem>{problem}</Problem>
        </div>
      )
    );

  const change = (part: Partial<Saved>) => setDraft({ ...draft, ...part });
  const changed = JSON.stringify(draft) !== JSON.stringify(view.settings);

  const save = async (settings = draft) => {
    setProblem(null);
    saves.current += 1;
    const turn = saves.current;
    try {
      await ipc.saveSettings(settings);
      // Something newer was saved while this one waited for a language.
      if (turn !== saves.current) return true;
      // Saving can take a while, so keep what was changed meanwhile.
      setDraft((current) => current && { ...current, welcomed: settings.welcomed });
      // The session may have started or ended meanwhile.
      setView((current) => current && { ...current, settings });
      return true;
    } catch (reason) {
      if (turn === saves.current) setProblem(String(reason));
      return false;
    }
  };
  const toggle = async () => {
    if (!view.active && !(await save())) return;
    ipc.setSession(!view.active).catch((reason: unknown) => setProblem(String(reason)));
  };
  const setProfile = (profile: Profile | null) => setAccount({ ...account, profile });

  if (isAtGate && !account.profile) {
    return (
      <Gate
        account={account}
        problem={problem}
        onSignedIn={setProfile}
        onSkip={() => setAtGate(false)}
      />
    );
  }
  if (!draft.welcomed) {
    const finish = async (start: boolean) => {
      if (await save({ ...draft, welcomed: true })) {
        if (!start || view.active) return;
        ipc.setSession(true).catch((reason: unknown) => setProblem(String(reason)));
      } else if (!start) {
        // Something is not filled in yet. It stays as an unsaved change.
        await save({ ...view.settings, welcomed: true });
      }
    };
    return (
      <Welcome
        view={view}
        draft={draft}
        account={account}
        problem={problem}
        onChange={change}
        onDone={(start) => void finish(start)}
      />
    );
  }

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="titlebar" data-tauri-drag-region />
        <p className="brand">
          <span className="brand-eyes" aria-hidden="true" />
          Dex
        </p>
        <nav className="grid gap-0.5">
          {(Object.keys(PAGES) as Page[]).map((name) => (
            <button
              key={name}
              type="button"
              className="nav"
              aria-current={page === name ? "page" : undefined}
              onClick={() => setPage(name)}
            >
              <Icon name={PAGES[name].icon} />
              {name}
            </button>
          ))}
        </nav>
        <div className="mt-auto grid gap-2.5">
          <p className="status" data-active={view.active}>
            {view.active ? "Running" : "Not running"}
          </p>
          <button
            type="button"
            className={view.active ? "button" : "button button-primary"}
            onClick={() => void toggle()}
          >
            {view.active ? "Stop Dex" : "Start Dex"}
          </button>
        </div>
      </aside>
      <div className="content">
        <header className="page-head" data-tauri-drag-region>
          <h1 data-tauri-drag-region>{page}</h1>
          <p className="hint" data-tauri-drag-region>
            {PAGES[page].about}
          </p>
        </header>
        {page === "Appearance" && (
          <main className="page">
            <AppearanceSection
              appearance={draft.appearance}
              onChange={(appearance) => change({ appearance })}
            />
          </main>
        )}
        {page === "History" && (
          <main className="page">
            <HistorySection
              keep={draft.history}
              version={view}
              onChange={(history) => change({ history })}
            />
          </main>
        )}
        {page === "Account" && (
          <main className="page">
            <AccountSection
              account={account}
              onChange={setProfile}
              onGate={() => setAtGate(true)}
              onWelcome={() => change({ welcomed: false })}
            />
          </main>
        )}
        {/* These stay, so that a key that was typed but not saved is not lost. */}
        <main className="page" hidden={page !== "Model"}>
          <ModelSection choice={draft.model} onChange={(model) => change({ model })} />
        </main>
        <main className="page" hidden={page !== "Voice"}>
          <VoiceSection settings={draft} onChange={change} />
        </main>
        <main className="page" hidden={page !== "General"}>
          <General view={view} draft={draft} onChange={change} />
        </main>
        {(changed || problem) && (
          <footer className="save-bar">
            <div className="min-w-0 flex-1">
              {problem ? <Problem>{problem}</Problem> : <p className="hint">Unsaved changes</p>}
            </div>
            {changed && (
              <>
                <button
                  type="button"
                  className="button button-quiet"
                  onClick={() => {
                    setDraft(view.settings);
                    setProblem(null);
                  }}
                >
                  Discard
                </button>
                <button type="button" className="button button-primary" onClick={() => void save()}>
                  Save
                </button>
              </>
            )}
          </footer>
        )}
      </div>
    </div>
  );
}

type GeneralProps = {
  view: SettingsView;
  draft: Saved;
  onChange: (part: Partial<Saved>) => void;
};

function General({ view, draft, onChange }: GeneralProps) {
  const swapConnection = useKept<Saved["connection"]>();
  const { connection } = draft;
  return (
    <>
      <Section
        title="Permissions"
        hint="After an update, macOS may show Dex as switched on but still block it. The button asks it again."
      >
        <Permissions view={view} />
      </Section>
      <Section
        title="Control"
        hint="Press Esc twice to stop Dex at once. Moving the mouse while it acts does the same."
      >
        <ControlChoices value={draft.control} onChange={(control) => onChange({ control })} />
        <Card>
          <Segments
            label="Pointer speed"
            value={draft.pointer}
            options={[
              { value: "fast", title: "Fast", hint: "Half the time to each click." },
              { value: "normal", title: "Normal", hint: "At most 0.4 seconds to each click." },
              { value: "slow", title: "Slow", hint: "Twice the time, easy to follow." },
            ]}
            onChange={(pointer) => onChange({ pointer })}
          />
          <Toggle
            title="Run commands"
            hint={`For files, disk space, the battery or git. ${
              draft.control === "full_control"
                ? "With full control they run at once, but can't get at passwords and keys."
                : "A few that only look run at once. Dex shows you every other one first and asks."
            } The AI model gets to read what they print.`}
            value={draft.commands}
            onChange={(commands) => onChange({ commands })}
          />
        </Card>
      </Section>
      <Section
        title="Connection"
        hint="Dex can think inside this app, or on another machine over WebRTC."
      >
        <Choices
          label="Connection"
          value={connection.type}
          options={[
            { value: "local", title: "This computer", hint: "Calls the model directly." },
            { value: "livekit", title: "LiveKit room", hint: "For a separate dex-worker." },
          ]}
          onChange={(type) => {
            const empty = type === "local" ? { type } : { type, url: "", room: "dex" };
            onChange({ connection: swapConnection(connection.type, connection, type, empty) });
          }}
        />
        {connection.type === "livekit" && (
          <Card>
            <div className="fields">
              <LivekitFields
                connection={connection}
                onChange={(connection) => onChange({ connection })}
              />
            </div>
          </Card>
        )}
      </Section>
    </>
  );
}

/** What macOS has to allow, and whether it does. */
export function Permissions({ view }: { view: SettingsView }) {
  return (
    <Card>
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
      {view.sound_allowed !== null && (
        <Permission
          title="System Audio Recording"
          hint="Lets Dex hear you over a video or a song. It only listens to them itself when you ask."
          allowed={view.sound_allowed}
          onOpen={() => ipc.openPermission("sound")}
        />
      )}
    </Card>
  );
}

/** How much Dex may do without asking. */
export function ControlChoices(props: {
  value: Saved["control"];
  onChange: (value: Saved["control"]) => void;
}) {
  return (
    <>
      <Choices
        label="Control"
        value={props.value}
        options={[
          { value: "guide", title: "Guide", hint: "Dex only points. It never clicks or types." },
          { value: "guarded", title: "Guarded", hint: "Asks before anything hard to undo." },
          { value: "ask_always", title: "Ask always", hint: "Asks before every action." },
          {
            value: "full_control",
            title: "Full control",
            hint: "Does everything you say, and never asks.",
          },
        ]}
        onChange={props.onChange}
      />
      {props.value === "full_control" && (
        <p className="note">
          Dex can delete, send and buy things, and a web page or email could trick it into that.
          Keep an eye on it. A few things it refuses: it never types passwords, never changes its
          own settings, and never erases a disk or all of a folder like Documents.
        </p>
      )}
    </>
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
    <Row title={props.title} hint={props.hint}>
      {props.allowed ? (
        <span className="allowed">
          <Icon name="check" />
          Allowed
        </span>
      ) : (
        <button
          type="button"
          className="button"
          onClick={() => props.onOpen().catch(console.error)}
        >
          Allow
        </button>
      )}
    </Row>
  );
}
