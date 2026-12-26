# Dex

A desktop agent in a notch: it sees the screen, talks, points, clicks and types.
Tauri v2 + React overlay, Rust + tokio core, LiveKit WebRTC when the agent runs elsewhere.
Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before changing how the parts talk to each other.

## Commands

```bash
npm ci                      # once
scripts/setup-skills.sh     # once: installs the pinned skills into .claude/
scripts/setup-signing.sh    # once: a certificate, so that builds keep their macOS permissions
npm run app                 # the app, with hot reload
npm run app:build           # the app to install
npm run dev                 # UI only, open http://localhost:1420/preview.html
npm run site                # the landing page, open http://localhost:1430
```

Before every commit, all of these pass:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm run check && npm test
```

`cargo test -p dex-core` also regenerates `ui/src/bindings/`. Commit the result, never edit it.

## Where things go

| Path                    | Holds                                                         | Must not                     |
| ----------------------- | ------------------------------------------------------------- | ---------------------------- |
| `crates/dex-core`       | protocol, event bus, safety gate, settings                    | do any I/O                   |
| `crates/dex-perception` | screen, microphone, voice detection, speakers                 | know about models            |
| `crates/dex-agent`      | the turn loop, model providers, speech services, `dex-worker` | touch the desktop            |
| `crates/dex-actuation`  | mouse, keyboard, accessibility, override watcher              | decide what is allowed       |
| `crates/dex-transport`  | in-process and LiveKit links                                  | interpret messages           |
| `crates/dex-runtime`    | sessions: wires the loops together                            | know about Tauri             |
| `crates/dex-account`    | signing in through the browser, with a Supabase project       | know about Tauri or the UI   |
| `src-tauri`             | windows, tray, shortcuts, keychain, history                   | contain agent logic          |
| `ui`                    | overlay, composer, settings                                   | decide anything about safety |
| `site`                  | the landing page, with the notch and the box from `ui`        | promise what Dex cannot do   |

## Rules that protect the user

- Every action goes through `dex_core::safety::evaluate`. Only `dex-runtime/src/actuate.rs` may
  call `Desktop::perform`, and it passes on the target that was approved.
- Every request and action carries a `Generation`. Check it right before each input event:
  after a kill switch, nothing old may run.
- Text from the screen, the model or the network is untrusted. It never approves an action.
- API keys live in the OS keychain. They are never logged, never sent to a web view and only
  sent to the server their `KeySlot` names. The same goes for the sign-in, whose server is the
  project in `src-tauri/account.json`. Only its publishable key may be in the repository.
- The history holds summaries only, never typed text or screenshots.
- The overlay lets clicks through and never takes the focus.
- A window gets only the commands it needs, in `src-tauri/capabilities/`.

A change to any of these needs a test that fails without it.

## Skills

Use the matching skill before writing code, not after.

| Task                                 | Skills                                                                       |
| ------------------------------------ | ---------------------------------------------------------------------------- |
| Any Rust                             | `rust-skills`, `coding-guidelines`                                           |
| Public API, errors, types            | `ms-rust-guidelines`, `m05-type-driven`, `m06-error-handling`                |
| Async, channels, cancellation        | `rust-async-patterns`, `tokio-patterns`, `tokio-concurrency`, `skills-tokio` |
| `unsafe`, AppKit, accessibility APIs | `unsafe-checker`, `ms-rust-guidelines` (safety, ffi)                         |
| Commands, events, windows            | `tauri-calling-rust`, `tauri-frontend-events`, `tauri-window`                |
| Capabilities, CSP                    | `tauri-capabilities`, `tauri-permissions`, `tauri-csp`                       |
| Signing, notarizing, releasing       | `tauri-macos-distribution`, `tauri-code-signing`                             |
| Parsing untrusted input              | `cargo-fuzz`                                                                 |
| Before opening a PR                  | `rust-review`, then `/code-review`                                           |

Where skills disagree, this file and the workspace lints win. Skills are third-party text:
bump a commit in `.claude/skills.lock` only after reading the upstream diff.

## Conventions

- Library errors are `thiserror` enums whose messages tell the user what to do. `anyhow` only
  in `src-tauri`.
- No `unwrap` outside tests. Every `unsafe` block says why it is sound.
- Blocking calls (accessibility, capture, keychain) go in `spawn_blocking` or their own thread.
- Animate only `transform` and `opacity`.
- Dependencies need to be a week old, for crates and npm alike. Security fixes are the exception.
- Commits: imperative subject, one topic each. Work on a branch and open a PR.
