import { type FormEvent, useEffect, useState } from "react";
import { Icon } from "../lib/Icon";
import { ipc, type Profile, type Way, type Ways } from "../lib/ipc";
import { Problem } from "./parts";

const BROWSER: { way: "google" | "github" | "apple"; name: string }[] = [
  { way: "google", name: "Google" },
  { way: "github", name: "GitHub" },
  { way: "apple", name: "Apple" },
];

/** Signs in through the browser, in the ways that the project behind this build offers. */
export function SignIn({ onDone }: { onDone: (profile: Profile) => void }) {
  const [ways, setWays] = useState<Ways | null>(null);
  const [email, setEmail] = useState("");
  const [waiting, setWaiting] = useState<Way | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [round, setRound] = useState(0);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `round` counts the tries
  useEffect(() => {
    ipc.signInWays().then(setWays, (reason: unknown) => setProblem(String(reason)));
  }, [round]);
  // Whoever leaves this page does not want to sign in any more.
  useEffect(() => () => void ipc.cancelSignIn().catch(console.error), []);

  const start = (way: Way) => {
    setWaiting(way);
    setProblem(null);
    ipc
      .signIn(way)
      .then(
        (profile) => profile && onDone(profile),
        (reason: unknown) => setProblem(String(reason)),
      )
      .finally(() => setWaiting(null));
  };

  if (waiting) {
    const mailed = typeof waiting === "object" ? waiting.email : null;
    return (
      <div className="sign-in">
        <p className="row-title">{mailed ? "Check your email" : "Finish in your browser"}</p>
        <p className="hint">
          {mailed
            ? `Open the link we sent to ${mailed}, on this computer.`
            : "Dex goes on by itself as soon as you are signed in."}
        </p>
        <button type="button" className="button" onClick={() => void ipc.cancelSignIn()}>
          Cancel
        </button>
      </div>
    );
  }
  return (
    <div className="sign-in">
      {ways &&
        BROWSER.filter(({ way }) => ways[way]).map(({ way, name }) => (
          <button key={way} type="button" className="button" onClick={() => start(way)}>
            Continue with {name}
          </button>
        ))}
      {ways?.email && (
        <form
          className="flex gap-2"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            start({ email: email.trim() });
          }}
        >
          <input
            type="email"
            required
            className="field"
            aria-label="Email address"
            placeholder="you@example.com"
            value={email}
            onChange={(event) => setEmail(event.target.value)}
          />
          <button type="submit" className="button">
            <Icon name="mail" />
            Email me a link
          </button>
        </form>
      )}
      {ways && !Object.values(ways).some(Boolean) && (
        <p className="hint">No way to sign in is switched on for this build yet.</p>
      )}
      {!ways && !problem && <p className="hint">One moment…</p>}
      {problem && <Problem>{problem}</Problem>}
      {!ways && problem && (
        <button
          type="button"
          className="button"
          onClick={() => {
            setProblem(null);
            setRound(round + 1);
          }}
        >
          Try again
        </button>
      )}
    </div>
  );
}
