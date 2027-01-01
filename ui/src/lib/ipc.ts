import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { Event } from "../bindings/Event";
import type { KeySlot } from "../bindings/KeySlot";
import type { ModelChoice } from "../bindings/ModelChoice";
import type { Point } from "../bindings/Point";
import type { Rect } from "../bindings/Rect";
import type { Settings } from "../bindings/Settings";
import type { Look } from "./look";

/** What the overlay needs for its first frame. */
export type OverlayStart = { active: boolean; inset: number; look: Look };

/** What the box needs each time it opens. `active` says whether the notch is there. */
export type ComposerStart = { active: boolean; inset: number; look: Look };

/** An application on this computer, with its icon as a `data:` address. */
export type App = { name: string; icon: string | null };

/** Everything the settings window shows. */
export type SettingsView = {
  settings: Settings;
  screen_allowed: boolean;
  control_allowed: boolean;
  /** Null where the system has no such thing. */
  sound_allowed: boolean | null;
  active: boolean;
};

/** Where a window wants blurred glass behind it, in points from its top left corner. */
export type Pane = {
  x: number;
  y: number;
  width: number;
  height: number;
  radius: number;
  opacity: number;
};

/** One line of the history. */
export type HistoryEntry = {
  id: number;
  /** Milliseconds since 1970. */
  at: number;
  kind: "started" | "ended" | "stopped" | "done" | "denied" | "cancelled" | "failed";
  summary: string;
  detail: string;
  asked: boolean;
};

/** A language that Dex can hear without a server. */
export type Language = {
  code: string;
  name: string;
  own_name: string;
  /** "Hey Dex" was heard in it, in a test. Otherwise Dex may miss its name. */
  knows_name: boolean;
  /** Bytes to fetch for it, or null if it is there. */
  missing: number | null;
};

/** Who is signed in. The sign-in itself is never sent here. */
export type Profile = { name: string | null; email: string | null };

/** `available` is false for a build without accounts. */
export type AccountView = { available: boolean; profile: Profile | null };

/** A way to sign in. */
export type Way = "google" | "github" | "apple" | { email: string };

/** Which ways to sign in are switched on. */
export type Ways = { google: boolean; github: boolean; apple: boolean; email: boolean };

/** Calls into the Rust side. Every function rejects with a message meant for the user. */
export const ipc = {
  overlayReady: () => invoke<OverlayStart>("overlay_ready"),
  /**
   * `area` is what the notch and its light cover, `rest` where it can be clicked, and `watches`
   * whether it wants to know where the pointer is.
   */
  notchBounds: (area: Rect | null, rest: Rect | null, watches: boolean) =>
    invoke<void>("notch_bounds", { area, rest, watches }),
  setGlass: (pane: Pane | null) => invoke<void>("set_glass", { pane }),
  sendText: (text: string) => invoke<void>("send_text", { text }),
  closeComposer: () => invoke<void>("close_composer"),
  composerReady: () => invoke<ComposerStart>("composer_ready"),
  findApps: (text: string) => invoke<App[]>("find_apps", { text }),
  /** What money is worth. The page checks it, as it comes from outside. */
  loadRates: () => invoke<unknown>("load_rates"),
  /**
   * Answers what Dex asked in a `lookup` event: with what it should say, or with null if that is
   * nothing the box knows. Shows the window of the box in the first case.
   */
  answered: (id: number, say: string | null) => invoke<void>("answered", { id, say }),
  /** Where the box is in its window. Clicks next to it go to whatever is behind it. */
  fitAnswer: (area: { x: number; y: number; width: number; height: number }) =>
    invoke<void>("fit_answer", { area }),
  loadSettings: () => invoke<SettingsView>("load_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  /** Whether a key is stored. The key itself is never sent here. */
  hasKey: (slot: KeySlot) => invoke<boolean>("has_key", { slot }),
  setKey: (slot: KeySlot, key: string | null) => invoke<void>("set_key", { slot, key }),
  listModels: (choice: ModelChoice) => invoke<string[]>("list_models", { choice }),
  listLanguages: () => invoke<Language[]>("list_languages"),
  /** Resolves once the language is there. Until then, `onProgress` gets how much of it is, in percent. */
  fetchLanguage: (code: string, onProgress: (share: number) => void) => {
    const progress = new Channel<number>();
    progress.onmessage = onProgress;
    return invoke<void>("fetch_language", { code, progress });
  },
  openPermission: (permission: "screen" | "control" | "sound") =>
    invoke<void>("open_permission", { permission }),
  setSession: (active: boolean) => invoke<void>("set_session", { active }),
  loadHistory: () => invoke<HistoryEntry[]>("load_history"),
  clearHistory: () => invoke<void>("clear_history"),
  loadAccount: () => invoke<AccountView>("load_account"),
  signInWays: () => invoke<Ways>("sign_in_ways"),
  /** Takes until the user is back from the browser. Null if they gave up. */
  signIn: (way: Way) => invoke<Profile | null>("sign_in", { way }),
  cancelSignIn: () => invoke<void>("cancel_sign_in"),
  signOut: () => invoke<void>("sign_out"),
};

/** Subscribes to what Dex tells this window. Returns the function that unsubscribes. */
export function onEvent(handle: (event: Event) => void): () => void {
  const listening = getCurrentWebviewWindow().listen<Event>("dex", ({ payload }) =>
    handle(payload),
  );
  return () => {
    void listening.then((stop) => stop());
  };
}

/** Tells when the pointer comes to the notch or leaves it. Returns the function that unsubscribes. */
export const onHover = (handle: (isNear: boolean) => void) => listen("hover", handle);

/** Tells where the pointer is, as a fraction of the screen, while Dex has time to watch it. */
export const onPointer = (handle: (at: Point) => void) => listen("pointer", handle);

function listen<Payload>(channel: string, handle: (payload: Payload) => void): () => void {
  const listening = getCurrentWebviewWindow().listen<Payload>(channel, ({ payload }) =>
    handle(payload),
  );
  return () => {
    void listening.then((stop) => stop());
  };
}
