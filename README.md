<div align="center">
  <img src="src-tauri/icons/dex.svg" width="96" alt="" />
  <h1>Dex</h1>
  <p>A desktop agent that lives in a notch. It sees your screen, talks with you, points at things,<br/>and clicks and types when you let it.</p>
</div>

> [!NOTE]
> Dex is an early foundation for macOS 13 and later, developed on Apple silicon. It has not been
> built on Windows or Linux yet, and there is no signed release.

## Run it

You need [Rust](https://rustup.rs), Node 22.22, 24.15 or 26 and later, CMake and the Xcode Command
Line Tools.

```bash
npm ci
npm run app
```

The first build downloads WebRTC and takes several minutes. Dex starts with a scripted demo that
needs no key. Settings opens every time you open Dex, and from the menu bar icon.

To install Dex as an app, build it with a certificate of your own, so that macOS keeps its
permissions from one build to the next:

```bash
scripts/setup-signing.sh # once
npm run app:build -- --bundles app
```

The app is then in `target/release/bundle/macos`.

| Shortcut                      |                                      |
| ----------------------------- | ------------------------------------ |
| <kbd>⌥D</kbd>                 | Open the box, like a click on Dex    |
| <kbd>⌥⇧D</kbd>                | Start or stop a session              |
| <kbd>Esc</kbd> <kbd>Esc</kbd> | Stop Dex at once                     |
| <kbd>⌥Y</kbd> / <kbd>⌥N</kbd> | Allow or refuse, while Dex is asking |

## Just say its name

"Hey Dex, open Safari and play some music." Dex rests until it hears its name, and ignores music and
other people until then. When it asks you something, you can answer without the name. Ask for
several things in a row, and it does one after the other. "Dex, stop" stops it.

It hears you over a video or a song, too. For that, allow Dex under **System Audio Recording** when macOS asks:
Dex then knows what your Mac plays and takes it out of what it hears.

Take your time. Simple things happen a third of a second after your last word, and if you stop to think
in the middle of a sentence, you can just go on.

Talk to it like you would to a pet: "hello", "thanks", "you're so cute", "haha", "boo", "let's dance",
"good night". It follows your pointer with its eyes, and it likes to be stroked. None of that costs a
token.

If you'd rather have it react to every word, choose **Always** in **Settings → Voice**.

### Or type

<kbd>⌥D</kbd> opens a box out of the notch. Ask for something, or type the first letters of an app and
press <kbd>↵</kbd>. Much of what you type is worked out while you type, on your Mac and without tokens:

| Type                                 | And get                                 |
| ------------------------------------ | --------------------------------------- |
| `15% of 240`, `₹1,200 + 18%`         | the sum                                 |
| `$100 in rupees`, `euro rate`        | 160 currencies, with the rates of today |
| `10 km in miles`, `5'11 in cm`       | lengths, weights, data and much more    |
| `3pm London in Tokyo`                | times elsewhere                         |
| `45 days from today`                 | dates                                   |
| `#ff7d9c`                            | a colour, in every notation             |
| `password 24`, `uuid`, `roll a dice` | something that nobody could have picked |

<kbd>↵</kbd> copies the answer, <kbd>⌘K</kbd> shows what else can be done with it, and
<kbd>⌘↵</kbd> asks Dex whatever you typed.

Or just say it: "Hey Dex, what's 100 dollars in rupees?" Dex tells you, and the box shows the answer for a
moment without getting in your way. No AI model is asked for any of this, so it costs nothing.

### Let it read for you

"What's on my screen?", "summarise this page", "what is this email about?" Dex reads all of it, also what
is scrolled out of sight, tells you in a sentence or two what it comes down to, and shows the points in
the box. They stay for as long as it takes to read them, and one click copies them.

"Listen to this and summarise it" does the same for a video, a podcast or a call. Say "that's enough" when
you want the summary, or let it play to the end. Dex never listens to what your Mac plays unless you ask.

### Lean back

"Endless scroll", and the page glides on by itself. Say "faster", "slower", "back" or "stop", without its
name. Each "faster" at least doubles the speed, and posts begin faster than articles. In reels and shorts,
Dex waits until each video is over and then goes to the next. "Next" skips one.

### Simple things happen at once

"Open Safari, Notes and Spotify", "quit Mail", "open YouTube and play some jazz", "volume up", "mute",
"pause", "scroll down": Dex understands these on your Mac, without asking a model. They cost no tokens and
work without a key. If any part is unclear, the model gets the whole request.

### Commands, if you want them

"How full is my disk?", "find the invoice from March", "is there anything to commit?" Switch on **Run
commands** in **Settings → General**, and Dex can answer with a command in the background. A few that only
look run at once. It shows you any other one exactly as it is and asks. With full control it asks about
none of them, and macOS keeps them away from your passwords, your keys and whatever starts by itself.

## Bring your own model

Choose Anthropic, OpenAI, Google, or any server that speaks OpenAI's Chat Completions protocol,
such as OpenRouter, Groq, Ollama or LM Studio. The model has to accept images and tool calls.
Keys are stored in your keychain, each for one server, and never sent anywhere else.

Speech is separate. Dex hears by itself, with [TinyASR](https://github.com/dkaraush/tinyasr) by Telegram: it
is fast, works offline and knows over 70 languages. Pick yours in **Settings → Voice**, and Dex fetches it
once, with 30 to 40 MB. "Hey Dex" works best in English, Hindi, French, German, Russian, Korean, Bengali and a
few more; Settings tells you where Dex may miss it. Whisper, or any other server with OpenAI's audio API, is
the second choice there. macOS's own voice speaks offline, and such a server can do that as well.

## Make it yours

**Settings → Appearance** has a live preview: black or real frosted glass, accent colour, light,
eyes, moods, size, place, and what the notch shows.

The first start walks you through all of it. People can sign in, once you connect a project of your
own: see [docs/ACCOUNTS.md](docs/ACCOUNTS.md). Without an account everything works too.

## You stay in control

- **Guide** only points. **Guarded** asks before anything that looks hard to undo, or that it
  can't identify.
  **Ask always** asks before every action. **Full control** does everything you say and never asks.
  A few things it refuses instead: typing passwords, answering what macOS asks you, changing its own
  settings, and erasing a disk or all of a folder like Documents. Commands that nobody has looked at
  can't get at keys or at your applications, and into a terminal it only types what you said.
- In **Guarded** it also asks before it opens a website, and shows you the whole address: the site
  learns everything in it.
- You see what it does: the pointer glides with a ring around it, as fast as you like, and the notch
  says what is next. Both follow you to another display.
- Moving the mouse while Dex acts stops it, and so does <kbd>Esc</kbd> <kbd>Esc</kbd>.
- Dex never types into password fields, in any mode.
- **Settings → History** lists what Dex did. It stays on your Mac, without the text Dex typed, for
  30 days, 7 days or not at all.
- While Dex works on something with a real model, screenshots go to the provider you chose. When it
  is idle it does not look at the screen. Your voice stays on your Mac, unless you choose a speech server
  elsewhere or a LiveKit room. Then only speech is sent there.

macOS asks for Screen Recording, Accessibility and Microphone access. Dex works without them, with
less: it can always be typed to.

## Run the agent elsewhere

The agent can run on another machine and join the desktop over WebRTC through
[LiveKit](https://livekit.io). Copy `.env.example` to `.env`, fill it in, and:

```bash
set -a; source .env; set +a
cargo run --release --bin dex-worker
```

Then choose **LiveKit room** in Settings.

## The landing page

`site` has it, with the real notch, the real box and photos of the app's own window. `npm run site`
shows it on http://localhost:1430, and `npm run site:build` puts it into `site/dist`, ready for any
web host. Once there is a signed disk image, put its address into `DOWNLOAD` in `site/src/links.tsx`.

The valley is no photo: `site/art/valley.glsl` draws it, by day and by night. `site/art/render.html`
says how to draw the pictures again after a change.

## Develop

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the parts fit together.
[CLAUDE.md](CLAUDE.md) has the commands, rules and which skill to use for what. The skills are
pinned in `.claude/skills.lock`, and `scripts/setup-skills.sh` installs them.

To see how fast Dex is on your Mac and with your model, quit it and run
`open -a Dex --args --speed-test`. It works on thirteen harmless tasks while you watch, which takes a
few minutes, and then opens a table with the times and the tokens. `--speed-test=3` stops after three. Moving the mouse stops the task it is working on.
