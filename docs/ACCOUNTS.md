# Accounts

People can sign in to Dex with Google, GitHub, Apple or a link by email. It is optional: without
an account everything works.

The sign-in page is the first thing Dex shows, until somebody signs in or presses **Skip for now**. It
comes back with **Settings → Account → Show the sign-in page**. A build with a project offers the ways
below there. One without shows an email and a password field, which are only a design so far: what is
typed there is neither kept nor sent.

The accounts live in a [Supabase](https://supabase.com) project of your own.

## Switch them on

1. Create a project on supabase.com. Use one that is only for Dex.
2. Under **Project Settings → API Keys**, copy the project's address and its **publishable** key
   into [`src-tauri/account.json`](../src-tauri/account.json):

   ```json
   {
     "url": "https://your-project.supabase.co",
     "publishable_key": "sb_publishable_…"
   }
   ```

   Both end up in the application, and may: the publishable key is made for that. Never put a
   **secret** key there. Dex refuses it, and `cargo test` fails.
3. Under **Authentication → URL Configuration**, add `http://127.0.0.1:*/**` to the redirect URLs.
   The browser comes back to Dex on a port of this computer that is different every time.
4. Under **Authentication → Sign In / Providers**, switch on what you want to offer. Google, GitHub
   and Apple each ask for a client ID and a secret, which you create on their side. Dex shows a
   button for each one that is on.
5. Build Dex again: `npm run app:build`.

Supabase's own mail server is for trying things out: it sends very few emails, and only to members
of your project's team. Set up your own under **Authentication → Emails → SMTP Settings** before you invite people.

## How it works

```mermaid
sequenceDiagram
    participant D as Dex
    participant B as Browser
    participant S as Supabase
    D->>D: Makes a secret, listens on 127.0.0.1
    D->>B: Opens the sign-in page with the hash of the secret
    B->>S: The person signs in
    S->>B: Sends the browser to 127.0.0.1 with a code
    B->>D: Brings the code
    D->>S: Exchanges the code and the secret for a session
```

- Dex never sees a password.
- The code is worthless without the secret, which never leaves Dex (PKCE).
- The address on this computer contains 32 random bytes, works for one sign-in and is gone after
  15 minutes.
- The session is in the keychain. The windows only learn a name and an email address.
- Dex checks the session once when it starts. Without a connection people stay signed in.
- Signing out ends the session on this computer and on the server, and leaves others alone.

The code is in [`crates/dex-account`](../crates/dex-account) and
[`src-tauri/src/account.rs`](../src-tauri/src/account.rs).
