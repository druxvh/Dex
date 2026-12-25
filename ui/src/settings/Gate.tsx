import { motion } from "motion/react";
import { type FormEvent, useState } from "react";
import type { AccountView, Profile } from "../lib/ipc";
import { Problem } from "./parts";
import { Backdrop, Scene } from "./Scene";
import { SignIn } from "./SignIn";

const SKIPPED = "sign-in-skipped";
/** Whether the user went on without an account before. */
export const wasSkipped = () => localStorage.getItem(SKIPPED) !== null;

const WORDS = {
  in: {
    title: "Sign in to Dex",
    action: "Sign in",
    ask: "Don’t have an account?",
    other: "Sign up",
  },
  up: { title: "Sign up for Dex", action: "Sign up", ask: "Have an account?", other: "Sign in" },
};

type Props = {
  account: AccountView;
  /** Why Dex did not start, for example. */
  problem: string | null;
  onSignedIn: (profile: Profile) => void;
  onSkip: () => void;
};

/** The first thing people see: who they are, or a way around that. */
export function Gate({ account, problem, onSignedIn, onSkip }: Props) {
  const [mode, setMode] = useState<keyof typeof WORDS>("in");
  const { title, action, ask, other } = WORDS[mode];
  return (
    <div className="gate">
      <Backdrop />
      <div className="gate-drag" data-tauri-drag-region />
      <main className="gate-card">
        <Scene />
        <div className="gate-side">
          <div className="gate-top">
            {mode === "up" && (
              <button type="button" className="gate-link" onClick={() => setMode("in")}>
                <span aria-hidden="true">←</span> Back
              </button>
            )}
            {/* Until accounts are connected. */}
            <button
              type="button"
              className="gate-link ml-auto"
              onClick={() => {
                localStorage.setItem(SKIPPED, "yes");
                onSkip();
              }}
            >
              Skip for now
            </button>
          </div>
          <motion.div
            key={mode}
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.25, ease: "easeOut" }}
            className="gate-body"
          >
            <h1>
              <span className="gate-kicker">{title}</span> Your Mac, <br />
              hands free
            </h1>
            {account.available ? (
              <SignIn onDone={onSignedIn} />
            ) : (
              <>
                <Fields action={action} isNew={mode === "up"} />
                <p className="gate-ask">
                  {ask}{" "}
                  <button
                    type="button"
                    className="gate-other"
                    onClick={() => setMode(mode === "in" ? "up" : "in")}
                  >
                    {other}
                  </button>
                </p>
              </>
            )}
            {problem && (
              <div className="mt-4">
                <Problem>{problem}</Problem>
              </div>
            )}
          </motion.div>
          <footer className="gate-foot">
            <span className="brand-eyes" aria-hidden="true" />
            <span className="gate-mark">Dex</span>
            <span className="gate-about">
              Sees your screen.
              <br />
              Does what you say.
            </span>
          </footer>
        </div>
      </main>
    </div>
  );
}

/**
 * An address and a password. Nothing is behind them yet, so what is typed goes nowhere: it is
 * neither kept nor sent.
 */
function Fields({ action, isNew }: { action: string; isNew: boolean }) {
  const [isTold, setTold] = useState(false);
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    event.currentTarget.reset();
    setTold(true);
  };
  return (
    <form className="gate-fields" onSubmit={submit}>
      <input
        type="email"
        className="gate-field"
        required
        autoComplete="username"
        aria-label="Email"
        placeholder="Enter email"
      />
      <input
        type="password"
        className="gate-field"
        required
        autoComplete={isNew ? "new-password" : "current-password"}
        aria-label="Password"
        placeholder={isNew ? "Choose a password" : "Enter password"}
      />
      <button type="submit" className="gate-submit">
        {action}
      </button>
      <p role="status" className="gate-note">
        {isTold && "Accounts are not connected yet. Skip for now: everything works without one."}
      </p>
    </form>
  );
}
