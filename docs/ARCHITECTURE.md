# Architecture

One process, four loops, one bus. The agent runs in the app by default, and can move to
another machine over WebRTC without the other loops noticing.

```mermaid
flowchart LR
  subgraph desktop["Dex.app"]
    P["1 Perception<br/>screen, microphone, context"]
    A["3 Safety and actuation"]
    B(("Event bus"))
    O["4 Overlay"]
    K["Kill switch<br/>Esc Esc, or the mouse"]
  end
  W["2 Agent<br/>in-process or dex-worker"]
  P -- "Uplink, latest frame" --> W
  W -- "AgentMessage, speech" --> A
  A -- "results" --> W
  A --> B
  B --> O
  K -. "new generation" .-> A
  K -. "Cancel" .-> W
```

## The loops

1. **Perception** (`dex-perception`). Looks at the screen five times a second and passes a
   frame on only if a 64 by 36 grid of samples changed. The notch's own area is ignored.
   Silero VAD runs locally on the microphone, and only audio around speech leaves this loop.
   When the user starts talking, playback stops at once: that is barge-in.
2. **Agent** (`dex-agent`). Runs a turn: transcribe if needed, call the model with the
   conversation, the screen and the desktop context, stream sentences to the voice, and turn
   tool calls into actions. It waits for each result before going on.
3. **Safety and actuation** (`dex-runtime/src/actuate.rs`, `dex-actuation`). Finds out what is
   under the pointer, asks the safety gate, asks the user if the gate says so, then acts.
4. **Overlay** (`src-tauri`, `ui`). Shows what is on the bus. It has no command that could
   start, approve or change anything.

`dex-runtime::Engine` starts and stops a session, and is all the desktop shell knows about. A
session can be stopped while it is still starting, and the old one is always gone before the
next one begins.

## Links

`dex-transport` hands out two ends made of channels, `DesktopEnd` and `AgentEnd`.

|                  | In-process (default)               | LiveKit                                  |
| ---------------- | ---------------------------------- | ---------------------------------------- |
| Screen           | `watch` channel, newest frame wins | video track                              |
| Voice, both ways | `mpsc` channels                    | audio tracks                             |
| `ClientMessage`  | `mpsc` channel                     | data channel `context`                   |
| `AgentMessage`   | `mpsc` channel                     | data channels `actions` and `transcript` |

WebRTC inside one process would only add encoding, latency and a server to run, so the default
skips it. Choose LiveKit in Settings when `dex-worker` runs somewhere else.

An interruption silences both ends: the desktop empties its speakers, and the worker drops the
sentence it is sending and those queued behind it.

## Safety

**Generations.** The kill switch is a counter. Each request is stamped with the current value,
and the stamp travels to the agent and back on every action. Triggering the switch raises the
counter, so an action that was already on its way is stale when it arrives. The check runs
before every click and every few typed characters. The counter starts at a random number, so a
remote worker that missed a restart of the app cannot hit a stamp that is in use again.

**Triggers.** Esc twice within 400 ms, the tray menu, moving the mouse while Dex uses it, or the
end of the session for any reason.

**The gate** (`dex_core::safety::evaluate`) is a pure function of the action, the control under
it and the mode the user chose:

|                                                               | Guide | Guarded (default) | Ask always |
| ------------------------------------------------------------- | ----- | ----------------- | ---------- |
| Point, highlight                                              | yes   | yes               | yes        |
| Ordinary clicks, typing, scrolling                            | no    | yes               | asks       |
| Delete, send, pay, install, close and the like                | no    | asks              | asks       |
| Unknown target, Dex's own windows                             | no    | asks              | asks       |
| Double-clicks, except to select a word                        | no    | asks              | asks       |
| Typing where there is no text field                           | no    | asks              | asks       |
| Text that contains a line break, long text, unusual shortcuts | no    | asks              | asks       |
| Typing into a password field                                  | no    | never             | never      |

Pasting asks, whether by shortcut or by clicking Paste, because the clipboard can hold what the
checks on typing would catch.

A question expires after 30 seconds and counts as a no. A yes counts only once the question has
been on screen for 0.6 seconds, so the answer to one question never approves the next.

**What was approved is what gets hit.** An approval covers one element: its names, role, process
and place. Dex looks it up again after a yes, and once more with the pointer in position, because
hovering can reveal a button that was not there before. While typing, it checks before every few
characters that the focus is still on the same element. If anything differs, it stops.

Known limits:

- The word list behind "delete, send, pay" is English and works on accessibility names, which
  the application or web page chooses. It is a safety net, not a guarantee. People who need one
  should choose **Ask always**.
- Where an application reports nothing, there is nothing to compare. Dex says that it can't tell
  what an action would change, and asks each time.
- A terminal is a text field, so a program in it that reads single keys gets them unasked.

## Keys and settings

Settings are a JSON file in the app's config folder. API keys are in the OS keychain. The
settings window can write a key and see that one exists, never read it.

A key is filed under whoever may get it: a named provider, or the origin of a server, such as
`https://openrouter.ai`. Changing an address therefore never sends an old key to a new place:
there simply is no key for it yet. Only a compatible server has an address to change, addresses
have to be encrypted or on this computer, and redirects are not followed.

OpenAI, Gemini and compatible servers share one adapter for the Chat Completions protocol.
Claude uses Anthropic's own SDK.

## Decisions

- **No SQLite.** The action log is a ring buffer of 200 entries in memory, without the text that
  was typed. What was on the user's screen should not outlive the app unless they ask for it.
- **The notch is a full-screen transparent window** that lets every click through, because it
  also draws highlights anywhere on the screen.
- **No live blur.** A web view cannot blur other apps' windows. The glass is a gradient that
  reads as frosted on light and dark backgrounds.
- **Approval is a shortcut, not a button.** The overlay never takes clicks, and ⌥Y and ⌥N are
  registered only while a question is open.
