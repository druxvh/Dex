# Gemini Live: a design

Status: a plan. None of this is built. Facts about the API are from Google's documentation as of
December 2026; the limits in particular change often.

## Why

Today a spoken request goes through four steps, one after the other:

1. The microphone notices that you stopped talking.
2. A transcriber turns the recording into text.
3. The model reads text and screenshot, and answers.
4. A voice reads the answer out.

A Live model does all four in one connection. It hears audio while you talk, sees the screen as a
slow video, and answers with audio. That removes steps 2 and 4 and the pause between them, and it
is what makes a conversation feel immediate. **Clicking does not get faster by itself:** the model
still has to look at the result of each action.

## What the API offers

|                     |                                                                                                                                                    |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| Connection          | WebSocket (`wss://generativelanguage.googleapis.com/v1beta/interactions/live`) or WebRTC                                                           |
| Audio in, out       | 16-bit PCM at 16 kHz, 16-bit PCM at 24 kHz                                                                                                         |
| Video in            | JPEG, at most one picture per second                                                                                                               |
| Tools               | yes; `gemini-live-1` runs them in the background unless told to wait                                                                               |
| Length of a session | 15 minutes with audio, 2 with audio and video; longer with session management                                                                      |
| Free plan           | `gemini-live-1`: 5 requests a minute and 20 a day. `gemini-live-duplex-1`: 5 a day, one at a time. `gemini-4-live`: no number of requests is given |
| Free plan, privacy  | Google may use what is sent to improve its products                                                                                                |

Two of these decide the design:

- **One picture per second is too slow to act on.** After a click Dex needs to see the result
  within a few hundred milliseconds.
- **Two minutes with video** is shorter than many tasks.

## Design

**Live talks, the existing agent acts.** The Live model holds the conversation and gets one tool,
`do_on_screen(request)`. That starts a turn of today's agent loop, with the model from Settings,
real screenshots and all its checks. Progress goes back to the Live model as text, so it can say
what is happening and answer questions meanwhile.

```mermaid
flowchart LR
    M["Microphone"] -- "PCM 16 kHz" --> L["Live model"]
    L -- "PCM 24 kHz" --> S["Speakers"]
    L -- "do_on_screen(request)" --> A["Agent loop, as today"]
    A -- "progress, result" --> L
    A -- "actions" --> G["Safety gate"]
    G --> H["Mouse and keyboard"]
```

What this buys:

- Conversation at the speed of the Live model, and actions with the precision of today.
- The session needs audio only, so it lasts 15 minutes instead of 2. When the user asks about the
  screen, Dex sends one screenshot with the question instead of a video.
- **No rule about safety changes.** Actions still come from the agent loop only, with a generation,
  through `safety::evaluate`. The Live model can't click, and can't say yes to a question.
- The model for conversation and the one for actions can be from different companies.

What it costs: two models, so two keys or two uses of one, and a second or so at the start of a
task that needs the screen.

### Where it goes

| Part                          | Change                                                                           |
| ----------------------------- | -------------------------------------------------------------------------------- |
| `dex-core/settings.rs`        | `Conversation { Turns, Live { model } }`. _Turns_ stays the default              |
| `dex-agent/src/live.rs` (new) | The connection: audio both ways, the tool, resuming a session                    |
| `dex-agent/src/agent.rs`      | A turn can start from a tool call, and reports progress to whoever started it    |
| `dex-perception`              | Passes audio on all the time while the user speaks, not one recording at the end |
| `ui`                          | A choice under Voice, with the note about privacy on the free plan               |

### Rules that have to hold

- **Esc Esc closes the connection** as well as everything it does today, and a new generation
  starts. Audio that arrives for an old one is dropped.
- The key goes to `generativelanguage.googleapis.com` and nowhere else, in a header and not in the
  address, because addresses end up in logs.
- The local voice detection keeps deciding when audio leaves the computer. The microphone is not
  streamed while nobody speaks.
- What the Live model says about the screen, and what it passes to `do_on_screen`, is untrusted text
  like any other.

## Steps

1. **Measure.** Log the time from the end of speech to the first sound, today and with a small
   program that talks to the Live API. Go on only if it at least halves.
2. **Talk only.** `live.rs` with audio both ways and interruption, against a mock server in tests.
3. **Act.** `do_on_screen`, progress and cancelling.
4. **Last.** Resuming a session after 15 minutes or a lost connection.

## Open questions

- Is 20 requests a day per _session_ or per _turn_? If per turn, the free plan is only good for a
  try, and Live has to say so before someone switches it on.
- Does `gemini-4-live` follow the instruction to call the tool instead of describing the steps?
- Echo: without headphones the model hears itself. Dex stops talking when the user starts, which
  relies on the local voice detection. Is that enough while audio streams all the time?
