import { motion } from "motion/react";
import { type ReactNode, useState } from "react";
import type { Settings } from "../bindings/Settings";
import type { AccountView, Profile, SettingsView } from "../lib/ipc";
import { Look } from "./AppearanceSection";
import { ModelSection } from "./ModelSection";
import { Problem, TypedKeys } from "./parts";
import { ControlChoices, Permissions } from "./Settings";
import { SignIn } from "./SignIn";

type Props = {
  view: SettingsView;
  draft: Settings;
  account: AccountView;
  problem: string | null;
  onChange: (part: Partial<Settings>) => void;
  onSignedIn: (profile: Profile) => void;
  /** Saves everything and ends the welcome. */
  onDone: (start: boolean) => void;
};

const SHORTCUTS = [
  ["⌥ ⇧ D", "Start or stop Dex"],
  ["⌥ D", "Type a request"],
  ["Esc Esc", "Stop everything at once"],
];

/** The first steps with Dex: who you are, what it may do and how it looks. */
export function Welcome(props: Props) {
  const { view, draft, account, problem, onChange, onDone } = props;
  const [at, setAt] = useState(0);
  const [typed] = useState(() => new Set<() => Promise<boolean>>());
  /** Saves a key that was typed on this step, which is gone after it. Says if that worked. */
  const keep = async () => {
    const saved = await Promise.all([...typed].map((save) => save()));
    return saved.every(Boolean);
  };
  const go = async (to: number) => {
    if (typed.size === 0 || (await keep())) setAt(to);
  };
  const name = account.profile?.name?.split(" ")[0];

  const steps: { title: string; text: string; body: ReactNode }[] = [
    {
      title: name ? `Hello, ${name}` : "Meet Dex",
      text: "It sees your screen, talks with you, and points, clicks and types for you.",
      body: account.available && !account.profile && (
        <div className="card">
          <SignIn
            onDone={(profile) => {
              props.onSignedIn(profile);
              setAt(1);
            }}
          />
        </div>
      ),
    },
    {
      title: "Let Dex see and act",
      text: "macOS asks you for both. You can take them back at any time.",
      body: <Permissions view={view} />,
    },
    {
      title: "Choose a brain",
      text: "Dex works with the model you like, paid with your own key. The demo needs none.",
      body: <ModelSection choice={draft.model} onChange={(model) => onChange({ model })} />,
    },
    {
      title: "Who is in charge?",
      text: "You can stop Dex with Esc Esc, or by moving the mouse, whatever you choose.",
      body: <ControlChoices value={draft.control} onChange={(control) => onChange({ control })} />,
    },
    {
      title: "Make it yours",
      text: "This is how Dex shows up on your screen. There is more under Appearance.",
      body: (
        <Look appearance={draft.appearance} onChange={(appearance) => onChange({ appearance })} />
      ),
    },
    {
      title: "Ready when you are",
      text: "These work in every app. Dex also has a menu at the top of your screen.",
      body: (
        <ul className="card">
          {SHORTCUTS.map(([keys, what]) => (
            <li key={keys} className="row">
              <span className="flex-1">{what}</span>
              <kbd>{keys}</kbd>
            </li>
          ))}
        </ul>
      ),
    },
  ];
  const step = steps[at];
  if (!step) return null;
  const isLast = at === steps.length - 1;

  return (
    <div className="welcome">
      <header className="titlebar flex justify-end" data-tauri-drag-region>
        <button
          type="button"
          className="button button-quiet"
          onClick={() => void keep().then(() => onDone(false))}
        >
          Skip
        </button>
      </header>
      <main className="welcome-page">
        <motion.div
          key={at}
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.25, ease: "easeOut" }}
          className="welcome-step"
        >
          {at === 0 && <span className="brand-eyes welcome-eyes" aria-hidden="true" />}
          <h1>{step.title}</h1>
          <p className="welcome-text">{step.text}</p>
          <TypedKeys value={typed}>{step.body}</TypedKeys>
        </motion.div>
      </main>
      <footer className="save-bar">
        <ol className="progress" aria-label={`Step ${at + 1} of ${steps.length}`}>
          {steps.map(({ title }, index) => (
            <li key={title} data-done={index <= at} />
          ))}
        </ol>
        <div className="min-w-0 flex-1">{problem && <Problem>{problem}</Problem>}</div>
        {at > 0 && (
          <button type="button" className="button button-quiet" onClick={() => void go(at - 1)}>
            Back
          </button>
        )}
        {isLast && (
          <button type="button" className="button" onClick={() => onDone(false)}>
            Later
          </button>
        )}
        <button
          type="button"
          className="button button-primary"
          onClick={() => (isLast ? onDone(true) : void go(at + 1))}
        >
          {isLast ? "Start Dex" : at === 0 ? withoutAccount(account) : "Continue"}
        </button>
      </footer>
    </div>
  );
}

const withoutAccount = ({ available, profile }: AccountView) =>
  available && !profile ? "Continue without an account" : "Get started";
