import { useState } from "react";
import { type AccountView, ipc, type Profile } from "../lib/ipc";
import { Card, Problem, Row, Section } from "./parts";
import { SignIn } from "./SignIn";

type Props = {
  account: AccountView;
  onChange: (profile: Profile | null) => void;
  onGate: () => void;
  onWelcome: () => void;
};

/** Who is signed in. Dex works the same without. */
export function AccountSection({ account, onChange, onGate, onWelcome }: Props) {
  const [problem, setProblem] = useState<string | null>(null);
  const { available, profile } = account;
  const signOut = () =>
    ipc.signOut().then(
      () => onChange(null),
      (reason: unknown) => setProblem(String(reason)),
    );
  return (
    <>
      <Section
        title="Your account"
        hint="Signing in happens in your browser, so Dex never sees your password. Your keys and your history stay on this computer."
      >
        <Card>
          {profile ? (
            <Row
              title={profile.name ?? profile.email ?? "Signed in"}
              hint={profile.name ? (profile.email ?? undefined) : undefined}
            >
              <button type="button" className="button" onClick={() => void signOut()}>
                Sign out
              </button>
            </Row>
          ) : available ? (
            <SignIn onDone={onChange} />
          ) : (
            <Row
              title="This build has no accounts"
              hint="Everything works without one. docs/ACCOUNTS.md says how to switch them on."
            >
              {null}
            </Row>
          )}
        </Card>
        {problem && <Problem>{problem}</Problem>}
      </Section>
      <Section title="Welcome">
        <Card>
          {!profile && (
            <Row title="Show the sign-in page" hint="The first thing Dex shows on a new computer.">
              <button type="button" className="button" onClick={onGate}>
                Show
              </button>
            </Row>
          )}
          <Row title="Show the welcome again" hint="Goes through the first steps once more.">
            <button type="button" className="button" onClick={onWelcome}>
              Show
            </button>
          </Row>
        </Card>
      </Section>
    </>
  );
}
