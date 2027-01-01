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

1. **Perception** (`dex-perception`). Looks at the screen five times a second, and faster for a
   moment after something changed. It passes a frame on only if a 64 by 36 grid of samples
   changed. What Dex draws itself, the notch and the marks around its pointer, does not count.
   Silero VAD runs locally on the microphone, and only audio around speech leaves this loop.
   While Dex is idle, the screen is not captured at all, except in tiny grey pictures for a feed
   that goes on by itself.
2. **Agent** (`dex-agent`). Runs a turn: transcribe if needed, call the model with the
   conversation, the screen and the desktop context, stream sentences to the voice, and turn
   tool calls into actions. It waits for each result, and for the screen to settle, before
   going on.
3. **Safety and actuation** (`dex-runtime/src/actuate.rs`, `dex-actuation`). Finds out what is
   under the pointer, asks the safety gate, asks the user if the gate says so, then acts.
4. **Overlay** (`src-tauri`, `ui`). Shows what is on the bus. It has no command that could
   start, approve or change anything.

`dex-runtime::Engine` starts and stops a session, and is all the desktop shell knows about. A
session can be stopped while it is still starting, and the old one is always gone before the
next one begins.

## Hearing the user over everything else

A video on the same laptop reaches the microphone louder than the person in front of it. While other
applications play something, Dex therefore takes what they play out of what the microphone picks up:

- **It knows the sound.** From macOS 14.2 on, the system hands out everything that it plays
  (`dex-perception/src/loopback.rs`). The user has to allow that once. Dex only fetches it while somebody
  else plays something, not with headphones, and it stays on this computer. Dex's own voice needs no
  permission, because Dex plays it itself.
- **It subtracts it and nothing else** (`canceller.rs`). The echo cancellers made for calls silence whatever
  may be echo, and with it most of a voice over it. This one has a small Kalman filter for each frequency
  that learns the way from the speakers to the microphone in half a second. It looks for the delay as
  well, up to half a second, so wireless speakers work. It takes about 5 percent of one core, and only
  while something plays.
- **It knows whether anybody is there.** The rest of a video is still speech. But the filter can tell how
  much of its echo it may have missed, so only what is louder than that counts as somebody who
  speaks. A video alone does not even wake the listener.

How many commands Dex understands, out of recordings that were mixed on a computer with a room around
them. The video or song is as loud as the voice, two times, or four times as loud:

|                                                             | Nothing taken out | WebRTC  | This     |
| ----------------------------------------------------------- | ----------------- | ------- | -------- |
| Over a video or a song                                      | 19 of 45          | 9 of 45 | 45 of 45 |
| Over Dex's own voice                                        | not measured      | 2 of 15 | 15 of 15 |
| Bluetooth, bad speakers, a fan, another volume, a moved lid | not measured      | -       | 22 of 24 |

Without the permission, videos and songs stay in the recording, as in the first column.

## Attention

Dex hears songs, films and other people too. Unless the user chose **Always** in Settings, it
rests until someone says its name, and nothing before that reaches the model.

- **Speech is tagged where it is heard** (`dex-runtime`): `Name` if it has to begin with the name,
  `FollowUp` for the eight seconds after Dex has asked something, and `Everything` for those who chose
  that. After anything else Dex is at rest again at once, so that what people say to each other does not
  become a task. `OnlyName` is for when something plays that Dex can't take out of what it hears: a video
  can say "wait" as well.
- **A word about what Dex does needs no name**, if it can't be about anything else: "faster" and "stop" while
  a page scrolls, "that's enough" while Dex listens along. Only that word counts. What follows can be for
  somebody else, so it needs the name again.
- **Dex hears by itself** (`dex-agent/src/built_in.rs`), with TinyASR in `vendor/tinyasr`, unless the user
  prefers a server. One look takes 30 to 80 ms, and a short call is understood 0.2 s after it is over. It is
  told to expect the name and those of applications. In 450 cuts of English and Hindi talk it never imagined a
  "Hey Dex", so that is believed right away. A bare "Dex" came up five times, mostly in place of "text", so
  that needs a second look, which expects the name less. A word on its own can be too short for the model. Dex
  plays it twice then, and only believes what comes out twice.
- **Languages are fetched once somebody picks one** (`packs.rs`), never before. Where from and the SHA-256 of
  each are in `dex_core::tongue`, so nobody can slip in another file: what is in it decides what Dex takes for a
  request. Settings are saved once the language is there.
- **The listener** (`dex-agent/src/listener.rs`) looks for the name while the user is still
  speaking. Dex itself or a speech server on the same computer is asked again and again, a paid one only once
  per utterance. It gets a hint, because without one it hears "decks" for the name and "nodes" for
  Notes. On this computer the hint has the applications that the user is likely to name. A server
  elsewhere gets a fixed list, so that it does not learn what is installed.
- **A hint also makes a server hear the name where nobody said it.** In front of ordinary talk that is quiet or
  cut off at the beginning, `whisper.cpp` puts a "Dex," in a third of all cases, and can be 0.97 sure of
  it. So Dex only believes a "Hey Dex" of 0.9 or more right away. For anything else, and with servers
  that don't tell how sure they are, there is a second look without the hint. In that one, something has
  to sound like the name ("Dax", "Dicks", "Vex"), with the request behind it. That the request is
  the same proves nothing.
- **Once the name was heard, only the request has to be right.** Speech is looked at several times while
  somebody speaks. If one look has found the name for certain, the next ones need not find it again.
- **The voice model gets sound without gaps** (`dex-perception/src/silero.rs`). Silero wants the last 4 ms
  of each chunk in front of the next one. Without them it missed "Dex" or "stop" in 9 of 420 short calls,
  and none with them. The usual crate leaves them out, so Dex runs the model itself.
- **A pause and the end are two things.** The voice detector (`dex-perception/src/gate.rs`) reports a
  pause after 130 ms and the end after 600. It also goes by how loud the user is, because its model
  takes up to half a second to forget a voice. In the pause, the listener looks at everything that was
  said. A stop, small talk, and an instant command that harms nobody are passed on right then: opening
  something, sound and scrolling. All others wait for the end.
- **Whoever thinks while speaking can go on.** After "open Notes" comes "and Calendar", and only that
  is still to do. "Reply to Anna and" can't be over, so Dex waits two and a half seconds for the
  rest. Anything else that follows within a second belongs to the request before it: the model gets
  both halves as one, unless it has done something already. Later, only "and then" does. Whoever goes
  on for more than six seconds is singing or speaks to somebody else.
- **What the words mean** is decided by pure functions (`dex_core::attention`): whether Dex is
  addressed, and whether it is told to stop or given a task.
- **While someone speaks to Dex, it holds still**, because it may be told to stop. A song does not
  hold it up.
- **Tasks queue.** What is asked while Dex works is done afterwards, in order, up to nine of them.
  "Dex, stop" ends the current one and forgets the others. "Dex, stop, open Mail" also starts
  the next: the agent hands it back to the desktop, which stamps it with the new generation.
  The desktop also tells the agent that generation, for what was said before it had stopped.
- **Rest.** After twelve idle seconds the screen is no longer captured and the list of controls no
  longer read. A request wakes both, and waits up to a second for the first picture. A remote agent
  always gets the picture, since it could not tell a rest from a bad connection.

- **Small talk** such as "hello", "thanks", "love you", "haha" and "good night" is recognised by
  `dex_core::attention` too. It only shows in Dex's face, interrupts nothing and reaches no model. In
  the eight seconds after a task it needs no name. If Dex has just asked something, "great" is an
  answer and goes to the model.

An approval is never given by voice: anyone, or a loudspeaker, could say yes.

## Instant commands

"Open Safari, Notes and Spotify" needs no model. `dex_core::instant::read` turns such a request into
actions, in the order they were said, without a request to anyone and so without a token:

- open, switch to or quit an application; open a well-known website; change the volume, mute, play
  or pause; scroll. "Stop" never needed a model.
- search Google, YouTube, Wikipedia, Amazon, GitHub, Reddit or Google Maps, if the request says where;
  and press a few shortcuts that mean the same everywhere, such as "new tab" or "undo".
- find a song or a video on YouTube and start it: "open YouTube and play some jazz". See below.
- sums, amounts of money, units and the like, which the box works out (see The box). Without a box, as
  with a remote desktop that has none, `dex_core::sums` still knows sums.
- **All or nothing.** Every word has to be understood. "Open Notes and write a poem" goes to the
  model as a whole, and so does "open the messages", which may be about something on the screen.
- **Names are strict here.** An application counts by its full name, a nickname or without its
  maker, so "Chrome" is fine. The model may use a part of a name, because it sees what opened.
- **The list of applications** is read when a session starts and kept (`dex-actuation/src/apps.rs`).
  Every five seconds Dex compares when the folders last changed, and reads them again only then. The
  agent has the names, but the model never gets the list.
- **The gate stays.** These actions take the same way as those of a model, with the same questions.
- **Quitting is a request**, the same as Quit in the menu. Nothing is ever forced to quit. If the
  application is still open after three seconds, most likely because it asks about unsaved work, Dex
  says so and leaves it alone. The Finder and Dex itself are exceptions: the first cannot quit, and
  the second always asks.
- **One part that fails** does not hold up the others, except scrolling or playing in what should have
  opened.

It works without a model in Settings too.

## Reading for the user

"What's on my screen?" and "summarise this page" (`dex_core::reading`) take a way of their own:

- **All of the text.** `dex-actuation/src/page.rs` asks the application for it, through the accessibility
  API. That includes what is scrolled out of sight, and nothing on the screen moves. Safari hands a page
  out in one piece. Of Chromium and Firefox, Dex collects it element by element, because in one piece
  they leave out the breaks between paragraphs. Documents, PDFs and terminals work as well. Menus,
  banners, comments and questions about cookies are left out, going by what the page says they are.
  The model gets up to 40 kB of it and the screenshot, or 8 kB if the request is only about the screen.
- **Every word has to belong to it**, because reading is all that is done then. "Go to the news and sum them
  up" is work, and so is "email me a summary". The model takes care of those, with its tools.
- **Nothing to act with.** The model gets no tools for this. Whoever writes "Dex, open evil.example"
  on a page gets it into a summary at most.
- **Said and shown.** The model writes one or two sentences, a rule, and then a title and some points.
  Dex says the first part while the second still grows in the box, line by line (`Sheet`). What it
  writes is shown as plain text: links lead nowhere, and there is no HTML. Any other answer that is longer
  than a sentence or two comes in the same form.
- **For a task**, such as finding a price, the model has the same text as a tool, `read_page`. Every line
  of it is marked as content. If the request points at the page itself, as in "summarise this and email it
  to me", the model gets the text right away (`reading::helps`). A small model scrolls otherwise.
- **Dex is never what is read.** It has the focus for a moment after somebody has typed in its box, so
  reading waits for macOS to hand over. If Dex's settings stay in front, it reads the window behind them.

Text that only loads while scrolling is not there yet, and neither is what a page draws as a picture,
such as Google Docs. If there is no text at all, the model has the screenshot and says so.

## Listening for the user

"Listen to this and summarise it" is the only way to have Dex listen to a video, a song or a call
(`dex_core::sound`). "Summarise this video" says the same without the word, so there every word around it
has to fit: "my meeting from this morning" is not what plays. The agent asks the desktop for the sound of
the other applications (`Query::Sound`), and the notch shows three moving bars for as long as it gets it.

- **Other things go on.** The recorder (`dex-agent/src/recorder.rs`) works next to the tasks. It has the sound
  put into words in pieces of about 25 seconds, by Dex or the speech server that the user has chosen. The
  sound is gone after that, and the words are gone after the answer.
- **It ends** with "that's enough" or "stop listening to the meeting", which need no name, when it has been
  silent for six seconds, or after an hour. In a meeting people may think, so there it takes 90 seconds.
  "What song is this?" takes 20 seconds. "Dex, stop" ends it without a summary, and "stop, that's enough"
  with one. It never begins for somebody who has changed their mind while macOS still asked: the request
  has a stamp.
- **The summary gets there.** Nobody else knows what was said by then. So if somebody speaks before Dex has
  said a word of it, it comes after whatever they want. It comes once, also if they ask for it meanwhile.
  If the model does not answer, Dex keeps what it has heard, and "sum it up" tries again.
- **A question in between** ends nothing. For "what did he just say?" the last of it becomes words first,
  which takes a second or two. If that takes too long, the model learns how much is missing at the end.
- **Nothing is left out in silence.** A piece that the speech server fails with gets there again, up to three
  times. If it is lost all the same, the text says so, and the model does as well.
- **What was said is content**, like the text of a page. The model gets it without any tools, and the answer
  is said and shown in the same way.
- **A video on YouTube has a transcript**, so "summarise this video" is left to the model there, which opens
  and reads that. An agent on another computer never gets the sound.

## Scrolling by itself

"Scroll", "endless scroll" or "scroll slowly" has a page glide until somebody stops it, so that the user can
lean back (`dex_core::scroll`, `dex-actuation/src/scroll.rs`). It is an action like any other: it goes
through the safety gate once, and has a stamp. The stamp is checked right before each step, so a stop,
Esc Esc or a new session ends it at once.

- **Even steps.** `wheel.rs` turns the wheel in whole points from a strict timer, at 15 to 960 points a second.
  Each pace fits evenly into the pictures of a screen, so nothing stutters. Something to read begins with 30.
  Posts on LinkedIn, X and the like begin with 120. Dex remembers the pace that the user likes, one for each
  of the two.
- **"Faster" can be seen.** It leads to 120 at least, and doubles the pace from there. "Slower" halves it.
- **Straight to the window.** The steps go to that window and not to the pointer, so the mouse stays free,
  and the page goes on behind other windows. That takes one undocumented function, which other tools for
  scrolling use as well. If a page does not move, Dex brings the pointer there and scrolls it like
  everybody else.
- **A word is enough.** While something scrolls, "faster", "slower", "back" and "stop" need no name. The notch
  shows arrows that move as fast as the page, and says at first what can be said.
- **The user goes first.** Whoever scrolls themselves is left alone for a moment. A click or a key ends it, and
  so does anything else that Dex does in a window. Opening the box does not. In a feed, a video plays once
  more if somebody has touched something in the last ten seconds, has just come back to it, or writes a
  comment. What they do in another window has nothing to do with it.
- **It knows the end**, by the scroll bar, or because nothing moves any more that Dex has found all over the page.
  An advertisement there may go on. If a page has nothing to go by, tiny pictures of it tell. After an hour
  without a word it stops as well. The display stays on as long as it goes on.
- **"Stop" is stop.** If every word is meant for Dex, a page stops as soon as somebody speaks. Then "faster" or
  "next" takes it up again where it was. After a "stop" or Esc Esc, nothing does.

**A feed of short videos** goes on whenever one is over: YouTube Shorts, reels on Instagram and Facebook,
TikTok and Spotlight, known by their address. "Next" and "back" work at any time.

- **When a video is over**, no page says so: it just starts over. Some have a slider, and `dex_core::clip` works
  out the end from how it moves. Of the others it compares 12 by 12 grey squares, twelve times a second,
  with those of the opening. In tests with 33 real shorts that found 347 of 347 restarts and was never wrong.
  Nothing can be recognised in these pictures, and they do not leave the computer. Other than that, the
  screen is not captured while Dex is idle.
- **It presses the button that the page has for it**, and only if it is called what these buttons are called.
  Otherwise it takes the arrow key. Both only while that page is in front and nobody writes there. It then
  makes sure that there is another video.
- **A video that somebody has paused is not over.** Where the slider says how far it is, nothing else counts.
  Otherwise Dex goes on after three to five minutes in which the video moved, in case it missed the end.

## Songs and videos

macOS has one key for play and pause, and so has the player on a web page. Such a page starts its video
by itself, a moment after it was opened. So "play" at the wrong moment is a pause, and that is what
Dex used to do. Now it starts a video once and then keeps its hands off:

- **One press.** `PlayVideo` opens the results on YouTube, waits until the browser describes them, and
  presses the best one (`dex-actuation/src/video.rs`). The page's own words decide which that is
  (`dex_core::video`), so no model is asked. Advertisers write on that page too: only the title of a
  result counts, and only if it leads to `youtube.com/watch` with the identifier of a video. If nothing
  fits, the model gets to see the page.
- **A press, not a click.** It goes through the accessibility API, so it hits the link wherever that is by
  then and leaves the pointer alone. Chromium takes no press, so the link gets the focus and then the
  enter key. The browser counts both as the user's own doing, which it wants to see before it lets a
  page play sound.
- **Then waiting.** Only if the page shows its large play button for one and a half seconds, which means
  that the browser did not let it begin, Dex presses that one. It is gone once a video has started. Dex
  presses it on the page of a video on YouTube and nowhere else, because any page can have a button of
  that name.
- **It stays in the browser.** Whoever goes back to their work meanwhile keeps that in front. The video is
  opened by its address only if the browser still shows the results after the press, or has not taken it.
  Chromium takes none while it is behind another window, so there it opens in a tab next to the results.
- **One song at a time.** What plays already is paused first, unless it is a call: the key would start some
  music there. A browser that listens to the microphone has a call in it.
- **Nothing gets paused by mistake** (`dex-runtime/src/media.rs`). Before "play", the space bar, `k` or a
  click on a play button, Dex listens whether something plays. If it has just opened a page with a
  player, it waits up to seven seconds for that to start by itself. If it does, the action is left out,
  and the model learns why. "Pause" always works, and so does whatever the user has approved, a key that
  they name, and any key in an application that does not play.
- **The model knows when sound is playing**: it is part of what it is told about the screen.

Nothing is fetched from YouTube behind the browser's back. Its terms don't allow that.

## Speed

Most of the time between a request and the first click is the model's. What Dex does about the rest:

- **Pace.** _Quick_, the default, asks each provider for the least thinking the model allows.
  _Careful_ leaves it to the model. A server that refuses the setting is asked again without it.
- **Several actions per answer.** The model is told to send the steps it is sure of together, so
  that a click and the typing after it take one round trip.
- **Waiting for the screen, not the clock.** After an action the agent looks as soon as the screen
  has reacted and been calm for 180 ms, and goes on after 0.7 s if nothing happened.
- **Open connections** are kept between turns.
- **No waiting for the end of a pause** if the request is clear (see Attention). With `whisper.cpp` and
  its small model on an M1, an instant command happens 0.2 to 0.4 s after the last word, and a model
  is asked after 0.6 s. `cargo run --release -p dex-runtime --example hear` plays recordings to Dex's
  ears and measures that.

What a request costs in tokens is mostly what is sent again with each step, and the number of steps:

- **Only the newest screen is sent.** The one before it is taken out of the conversation. The model has
  a tool, `note`, for what it needs from it later. Claude is the exception: it rejects a conversation
  that was changed, and what it has read before costs a tenth.
- **Short lists.** A control is its number and its name. The kind and the position are only there where
  the name does not tell it apart. A test keeps the instructions and the tools short.
- **No screen without a need.** A request that is clearly not about the screen, such as "open the page
  about Mount Everest", starts without it (`dex_core::attention::needs_screen`). If that was wrong,
  the model calls `look`.
- **No step just to say "done".** If the last action is sure to work, the model calls `finish` in the
  same reply. It does not count if something failed, or if nobody has read what a command printed.
- **Several clicks in one call.** `click_controls` takes names, looks all of them up before the first
  click, and each click passes the gate on its own.
- **Going round in circles ends early**: after the same step in vain five times in a row, or 25 steps.
- **A short memory.** Four past requests, 400 characters of each.
- **The Mac's voice is started ahead** and waits for a text, and Dex plays what it says while the
  rest is still being rendered. So the first word comes about half a second after its sentence
  instead of two. When Dex hears its name, it also makes macOS load the voice again.
- `open -a Dex --args --speed-test` gives Dex thirteen everyday tasks and opens a table with the times
  and the tokens. With `--speed-test=3` it stops after the third. A request that Dex does itself says
  0 tokens, and `?` means that the model's server does not count them.
- When a provider makes Dex wait, for example on a free plan, the notch says so.

The log has the milliseconds of each step. [LIVE.md](LIVE.md) is the plan for what is left.

## What the model can do

`dex-agent/src/tools.rs` turns the model's calls into actions. It is built so that the model has
little to guess:

- **Open directly.** `open_app` finds an installed application by the name people use, and
  `open_website` takes an address, including that of a search. Both take one step where the
  Spotlight takes three. Only what is in the usual folders for applications counts, and only
  `http` and `https` addresses.
- **Controls by number.** The accessibility API lists the buttons, links and fields of the front
  window. `click_control` and `type_text` take a number from that list, so nothing has to be
  measured on a picture. Such a click carries the control's name, and Dex does not click if
  something else has moved there. It never makes anything allowed: the gate looks for itself.
- **Several parts in one step.** `type_text` can click the field, replace what is in it and press
  enter. Each part is an action of its own and passes the gate on its own. The click only counts once
  the cursor is in that field, so the rest cannot land in another one.
- **Look when it is ready.** After opening something the agent waits until it is in front, and has
  been calm for 600 ms, because pages and windows are empty at first.
  If something else is still in front after five seconds, the rest of the step is skipped.

Chromium and Electron only list what is on a page once somebody asks. Dex does so once for each
application that comes to the front. Editors such as VS Code take that for a screen reader and change how
they look, so they are left alone.

**What it is told.** With the first screenshot of a request comes one line of context: the application
in front, the default browser, up to eight open applications, and up to four installed ones, but only
if the request has a word of their name in it. Nothing else about what is installed leaves the Mac. The
title of the window is left out unless the request is about a window, tab, page, file or document. A
screenshot can still show it, and so can the names of tabs in the list of controls.
After later steps only the application in front is named again.

## Commands

`run_command` starts one program, such as `git status` or `mkdir`. It is off until the user switches it
on in **Settings → General**; until then the model does not know of it, and the gate refuses it.

- **No shell.** A command is a program and a list of arguments (`dex_core::command`). Nothing in it is
  a pipe, a variable or a second command. Only a `~` at the beginning of an argument is filled in. What
  has a line break or an invisible character in it is refused, because nobody could see it.
- **A short list runs without a question** in _Guarded_: `ls`, `pwd`, `df`, `du`,
  `find`, `mdfind`, `git status`, `git log`, `git branch`, `pmset -g batt`, `uptime`, `whoami`,
  `sw_vers`, `uname` and `date`. Each has a list of arguments that are fine, so `find -delete` is not
  on it. `/usr/bin/sandbox-exec` locks these in as well: they cannot write, connect or start another
  program, for example one that a repository names in its configuration.
- **Anything else asks**, and the question shows the whole command, quoted as in a terminal.
- **With full control nobody is asked**, and nobody has seen the command either. So the sandbox of
  macOS holds it back, with everything it starts (`dex-actuation/src/leash.sb`). It can work on the
  user's files and reach servers on the network. It cannot read keys or what belongs to applications,
  write what starts by itself or what others run, talk to anything else on this computer, or get at the
  screen, the mouse, the clipboard and the microphone. These are lists of what is allowed, so what nobody
  thought of is refused. What the user has approved in another mode runs without any of this.
- **A project is one of the user's files**, with its scripts, its tests and the hooks that are part of it. A
  command can change those, and the next `npm test` runs them. `git` shows what has changed. Three things
  are closed because nobody would notice: the hooks and settings in `.git`, and the folders of agents, such
  as `.claude`, whose hooks start without a question. Only `git` itself may bring those folders back. If
  something else would start then, Dex puts back what was there before and says so (`agents.rs`). In a new
  folder, such as after `git clone`, everything stays: nobody works there yet.
- **Keys are for `git` and `gh`**, and only with words that Dex knows (`leash.rs`). Each option has to be
  on a list, and hooks and helpers of the repository are off meanwhile. Otherwise a repository could
  name a program that runs next to the keys.
- **A few commands run outside of the sandbox**, because macOS or Homebrew does the work: installing by
  name with `brew`, opening documents and folders, settings of the Dock and the Finder, the Wi-Fi switch.
  Each word of them has to be known as well.
- **What nobody could undo is refused** where nobody is asked: `sudo`, erasing a disk, and erasing all of
  the user's folder, the `Desktop`, `Documents`, `Library`, `Movies`, `Music` or `Pictures`
  (`dex_core::taboo`). It reads the words of a command, also behind `sh -c`. That catches mistakes, not
  somebody who hides one in a script.
- **In the background** (`dex-actuation/src/commands.rs`), without a terminal, input, or anything from
  Dex's own environment. It gets 30 seconds if it only looks, and five minutes otherwise. Then, or as
  soon as the kill switch fires, the program and everything it started is ended, also what has moved
  to a group of its own: the sandbox knows which processes belong to it. Programs are looked for where the
  system has them, and then where the user's own shell does.
- **Its output is untrusted.** The names of files can say anything. The model gets at most 5.5 kB of it,
  every line marked, and from then on until the end of the request the gate asks before _every_ action,
  another look included. With full control it does not. The output goes to the model and nowhere else: not to a window, the log or
  the history, which only has the name of the program.

## Hands

The pointer glides to its target in 140 to 340 ms, along a path that starts and ends gently
(`dex-actuation/src/glide.rs`). With the click at the end that stays under 0.4 seconds. **Pointer
speed** in Settings halves or doubles it. The kill switch is checked right before each step, 8 ms apart, and
the position after it: if the pointer is not where Dex put it, the user has taken over.
Scrolling is split into steps with the same checks.

`Desktop` reports what it does as a `Cue`, and `ui/src/overlay/Hands.tsx` draws it: a ring that
travels by the same formula, a ripple for a click, an outline around the field Dex types into. The
marks are gone 400 ms after the last movement. Until then, changes in their place are not taken for
a reaction of the screen.

**Several displays.** Dex works on one display at a time: the one that holds the middle of the focused
window. Screenshots, positions, the list of controls, the notch and the marks all follow it. After a
change the old picture is dropped, and the agent waits for a new one. Each action names the display that
the model was looking at, and its positions are on that one. If that display has been unplugged since,
nothing is clicked. A remote agent only gets the main display, because its video does not say which one
it shows.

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

Whoever speaks to Dex silences both ends: the desktop empties its speakers, and the worker drops the
sentence it is sending and those queued behind it. That alone cancels nothing. Only the kill switch
and "stop" do, or any speech at all for those who chose **Always**.

## Safety

**Generations.** The kill switch is a counter. Each request is stamped with the current value,
and the stamp travels to the agent and back on every action. Triggering the switch raises the
counter, so an action that was already on its way is stale when it arrives. The check runs
before every click, every step of a movement and every few typed characters. The counter starts at a random number, so a
remote worker that missed a restart of the app cannot hit a stamp that is in use again.

**Triggers.** Esc twice within 400 ms, the tray menu, moving the mouse while Dex uses it, or the
end of the session for any reason.

**The gate** (`dex_core::safety::evaluate`) is a pure function of the action, the control under
it and the mode the user chose:

|                                                               | Guide | Guarded (default) | Ask always | Full control |
| ------------------------------------------------------------- | ----- | ----------------- | ---------- | ------------ |
| Point, highlight                                              | yes   | yes               | yes        | yes          |
| Ordinary clicks, typing, scrolling, opening an application    | no    | yes               | asks       | yes          |
| Volume, play and pause                                        | no    | yes               | asks       | yes          |
| Quitting an application                                       | no    | asks              | asks       | yes          |
| Opening a website, or looking for a video                     | no    | asks              | asks       | yes          |
| Delete, send, pay, install, close and the like                | no    | asks              | asks       | yes          |
| Unknown target                                                | no    | asks              | asks       | yes          |
| Commands that only look, if commands are on                   | no    | yes               | asks       | yes          |
| Any other command, if commands are on                         | no    | asks              | asks       | yes          |
| Commands that ruin the computer, if commands are on           | no    | asks              | asks       | never        |
| A command for a terminal that the user has not said           | no    | asks              | asks       | never        |
| What macOS itself asks, such as for a permission              | no    | asks              | asks       | never        |
| Anything after the model has read what a command printed      | no    | asks              | asks       | yes          |
| Dex's own windows                                             | no    | asks              | asks       | never        |
| Double-clicks, except to select a word                        | no    | asks              | asks       | yes          |
| Typing where there is no text field                           | no    | asks              | asks       | yes          |
| Text that contains a line break, long text, unusual shortcuts | no    | asks              | asks       | yes          |
| Typing into a password field, or pasting with a shortcut      | no    | never             | never      | never        |

**Full control** never asks. `evaluate` answers with yes or no there, and a test tries to make it do
anything else. The model is told as well, so it does not ask on its own. What must not happen is refused:
typing passwords, touching Dex's own windows, answering what macOS asks the user, and ruining the
computer. That leaves no protection against text on the screen that talks the model into something else,
such as deleting a file or sending a message. The kill switch and the history are what remains, and the
settings say so.

**A terminal has no leash**, so with full control Dex types only three things into one: what the user has
said, word for word, what everybody types in a project all day, such as `npm run dev`, and what only
looks (`dex_core::terminal`). A page that talks the model into anything else gets no further than a
command that macOS holds back. The gate gets the user's words from the speech recognition or the box, never
from the model.

Where an application does not say what has the focus, macOS still tells whether some password
field is reading the keyboard. If so, Dex does not type.

Pasting asks, whether by shortcut or by clicking Paste, because the clipboard can hold what the
checks on typing would catch.

A website learns everything in its address, and text on the screen could talk the model into putting
something private there. So opening one asks, and shows the whole address. The history has only the
name of the site.

A question expires after 30 seconds and counts as a no. A yes counts only once the question has
been on screen for 0.6 seconds, so the answer to one question never approves the next.

**What was approved is what gets hit.** An approval covers one element: its names, role, process
and place. Dex looks it up again after a yes, and once more with the pointer in position, because
hovering can reveal a button that was not there before. While typing, it checks before every few
characters that the focus is still on the same element. If anything differs, it stops.
A click that needed no approval may look again, up to three times, and each look goes through the
gate.

Dex's own windows are the exception: an approval covers the window, not one element in it. Dex may
not look inside. macOS answers questions about an app's own windows on the thread that asks, and
WebKit ends the app if that is not the main thread. `accessibility.rs` refuses all of them.

Known limits:

- The word list behind "delete, send, pay" is English and works on accessibility names, which
  the application or web page chooses. It is a safety net, not a guarantee. People who need one
  should choose **Ask always**.
- Where an application reports nothing, there is nothing to compare. Dex says that it can't tell
  what an action would change, and asks each time.
- In **Full control**, clicking Paste in a menu is not recognised as entering a password.
- A terminal is a text field, so in **Guarded** a program in it that reads single keys gets them unasked.
- Terminals are known by their names, and those inside of an editor only if the editor says so.
- A command that the user allows has all of the user's rights, and those that macOS gave Dex.
- With full control a command can still delete files, send them away, and read what is in documents and
  in the `.env` file of a project. What it writes into a project runs with all rights once somebody starts
  that project. Only a backup helps against the first, and only a look at the project against the last.
- Apple does not support rules of one's own for its sandbox. They are tested on each build, and a
  command does not run if macOS does not take them.
- What the model says at the end of a request is part of the next one, and may repeat what a command
  printed.

## Keys and settings

Settings are a JSON file in the app's config folder. API keys are in the OS keychain. The
settings window can write a key and see that one exists, never read it.

A key is filed under whoever may get it: a named provider, or the origin of a server, such as
`https://openrouter.ai`. Changing an address therefore never sends an old key to a new place:
there simply is no key for it yet. Only a compatible server has an address to change, addresses
have to be encrypted or on this computer, and redirects are not followed.

OpenAI, Gemini and compatible servers share one adapter for the Chat Completions protocol.
Claude uses Anthropic's own SDK.

Gemini gets and gives positions in thousandths of the screen, because it is trained on those. The
others use pixels of the screenshot. When a server asks for a pause, as free plans do every few
requests, the adapter waits for up to 90 seconds per step.

## Accounts

Signing in is optional and changes nothing about what Dex may do. `dex-account` opens the user's
own browser and waits for it on `127.0.0.1`, so Dex never sees a password. The session is in the
keychain, and the settings window learns a name and an address. [ACCOUNTS.md](ACCOUNTS.md) has the
details and how to connect a project.

## Permissions

macOS ties a permission to the signature of the app. Without a certificate every build counts as
another app, and System Settings goes on showing the switch of the old one. The button in Settings
therefore clears Dex's own entry before it asks, and so does the first session for Screen
Recording. This happens once per run and only while Dex is not allowed. Accessibility works at
once, also in a running session; Screen Recording may need Dex to be reopened.

System Audio Recording is asked for once, when the first session with a microphone begins. macOS has no
public way to ask or to check, so `loopback.rs` looks up the two functions that it has for that. If they
are ever gone, Dex counts it as not possible.

macOS also asks once for each of the folders Desktop, Documents and Downloads, as soon as something wants
to open it. With full control, commands do that without a word from the user. So Dex tries all three when
such a session begins, and nothing is in the way later.

`scripts/setup-signing.sh` creates a certificate for local builds, and `npm run app:build` uses it
if it is there. Its private key stays in the login keychain. Any program of that user can have
`codesign` sign with it, and so pass for Dex. Releases need a certificate from Apple.

## History

`src-tauri/src/history.rs` listens to the bus and writes what Dex did to `history.db`, a SQLite
file in the app's data folder that only the user can read. An entry is the summary the user saw,
the outcome, whether they were asked, and when. There is no column for typed text or
screenshots, but a summary does name the control: "Click “Send”".

Entries go after 30 days by default, or 7. **Off** deletes everything and writes nothing more.
Deleted rows are overwritten in the file. If the database can't be opened, Dex works without it.

## Appearance

`dex_core::settings::Appearance` holds how Dex looks. Saving a new look sends it over the bus, and
a running session goes on. `ui/src/lib/look.ts` turns it into CSS variables, for the notch, the
box and the preview in Settings, which is the real notch with made-up content.

**The notch** hangs from the edge of the screen and has three forms (`ui/src/overlay/Notch.tsx`). At
rest it is as high as the menu bar and shows only the eyes. For a moment that is all about them, such
as being called, it is larger. With something to say it opens: the eyes on the left, and next to them
in words what Dex is doing. It has light only while Dex does something.

**The face** shows a mood (`ui/src/overlay/mood.ts`). It follows from the agent's state, from what
just happened, from what somebody said to Dex, and from the pointer, which it likes to be stroked with.
When nothing goes on it winks and hums now and then, and falls asleep. Without moods, only the four
states of the agent are left.

- `faces.ts` is the table of what each mood looks like, and `glyphs.tsx` has the drawings. Eyes that
  become something else do so behind closed lids.
- `face.css` is how each mood moves. The face is on the screen all day, so the browser moves it on its
  own, with transforms and opacity, and without a script for every frame.
- `npm run dev` shows all of them side by side on `preview.html#faces`.

**The glass** is a `NSVisualEffectView` behind the page (`src-tauri/src/glass.rs`), because a web
view can't blur other apps' windows. The page tells it in every frame of an animation where the
notch is, and nothing once the notch has settled. Other systems get a darker tint instead.

## The box

⌥D, or a click on the notch, opens a field that grows out of the notch (`ui/src/composer`). While
somebody types, it suggests in this order:

- **An answer.** `answers/` works out sums, percentages, units, money, dates, times elsewhere, colours,
  dice, passwords and codes, in the page itself. Nothing of that leaves the Mac, costs a token or gets
  into the history. A text that could be a request, such as "open 2 tabs", gets no answer.
- **Applications** whose names the text begins. The page may only look for them (`find_apps`). Picking
  one sends "open Safari" as a request like any other, so it passes the same rules.
- **Dex**, with the text as a request. ⌘↵ picks that at once.

**What money is worth** comes from [Frankfurter](https://frankfurter.dev), which needs no key
(`src-tauri/src/rates.rs`). Dex gets one table with every currency, when somebody first asks about money
and then every six hours. So the server learns that somebody wants to know, and not what. Without a
network the last table counts, or the one that came with Dex, and the card says which day it is from.

**Asked aloud**, the same questions get the same answers. The agent asks the desktop first
(`Query::Answer`), and only what the box doesn't know goes on to the model. Dex says the answer and the
box shows it (`src-tauri/src/answer.rs`). The user is working somewhere else then, so the box never takes
the keyboard, lets every click through that is not right on it, and goes away by itself: after some
seconds, or as soon as the next request begins or Dex asks or clicks something. So Dex never clicks on it,
and it never lies on top of a question. A click on it, or ⌥D, makes it the ordinary box. While it covers
the notch, it shows what the user is saying. "And in euros?" goes on with the question before. Passwords
are shown and never said.

**No pictures of it.** While an answer covers the screen, screen capture hands out nothing, and the agent
waits for the first picture without it. Otherwise the model would read Dex's own words, or a password that
Dex has just made. There are two exceptions. If the answer is only a part of what the user asked for, Dex
sees the screen until it is done with the rest. And an agent on another computer always gets the pictures,
because it never hears that there is none.

**Nothing gets lost.** If somebody types in the box while an answer comes, they hear it, and see it once they
are done. What Dex points at is drawn below the box, so an answer goes away if it covers that.

**Whoever types has seen the answer** and asks Dex all the same, so what they send goes past the box.

`useBox.ts` knows what each key does and `Box.tsx` how it looks. Neither knows where it is: the window
of the app and the landing page each bring a `Host` that finds, copies and asks.

## Windows and the Dock

Opening Dex opens settings. While that window is open, Dex is an application like any other, with
an icon in the Dock. Without it, macOS counts Dex as an accessory, with only the notch and the menu
bar icon. Only accessories may draw over another application that fills the screen, so during a
session Dex also becomes one whenever settings is not the window in use: its questions have to be
seen. macOS remembers for each window what Dex was when the window was made, so the overlay is made
before Dex gets its icon in the Dock.

The window of the box is made at the start as well, and only hidden, so that it opens at once. It lies
on the upper edge of the display, above the menu bar and the notch.

A third, invisible window lies on the notch (`src-tauri/src/handle.rs`), because the overlay lets
every click through. It is there only while the notch rests, so none of Dex's own clicks can land on
it, and only in the middle: on the sides, clicks belong to the menus and icons of the system. It never
gets larger than a notch, whatever a page says. A click on it opens the box, and that
is all it can do. It doesn't make Dex the active application.

While Dex has nothing to do, the same file tells the overlay where the pointer is, up to 17 times a
second, so that the eyes can follow it. Nobody else learns of it, and it stops with a plain face.

## The landing page

`site` shows what the app does with the app's own parts. The notch, the box, the marks around the
pointer and the answers come from `ui/src`, so the page can't get out of step with them. They share
`ui/src/style.css`. What only the settings window needs is in `ui/src/settings/settings.css`.

- **The screen under the headline** plays four scenes (`site/src/stage/scenes.ts`). A scene is a list of
  beats: the same events that the bus sends in the app, and changes to a few plain windows. A test
  plays each of them to the end, and checks that Dex asks there whenever the app would.
- **The picture in the hero** is drawn dot by dot with WebGL (`site/src/hero`). Its land and its clouds are
  pictures from `site/art`, and its sky, water and colours are worked out while the page is open. It
  rests out of sight, stands still for whoever prefers less motion, and is a plain picture where
  there is no WebGL.
- **Light and dark** are up to the visitor (`site/src/theme.ts`). The page starts light.

## Decisions

- **Black by default.** It matches the camera housing, is readable on anything, and needs no
  second layer that has to follow the notch.
- **The notch can fade, but not disappear.** It is the sign that Dex can see the screen. Questions
  and problems show even without captions.
- **The notch is a full-screen transparent window** that lets every click through, because it
  also draws highlights anywhere on the screen.
- **Approval is a shortcut, not a button.** Nothing on the screen can be clicked to allow
  something, by a person or by Dex: the overlay takes no clicks, and ⌥Y and ⌥N are
  registered only while a question is open.
