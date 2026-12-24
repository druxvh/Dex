import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ActionRecord } from "../bindings/ActionRecord";
import type { Event } from "../bindings/Event";
import type { KeySlot } from "../bindings/KeySlot";
import type { ModelChoice } from "../bindings/ModelChoice";
import type { Rect } from "../bindings/Rect";
import type { Settings } from "../bindings/Settings";

/** What the overlay needs for its first frame. */
export type OverlayStart = { active: boolean; inset: number; actions: ActionRecord[] };

/** Everything the settings window shows. */
export type SettingsView = {
  settings: Settings;
  /** Slots that hold a key. The keys themselves are never sent here. */
  keys: KeySlot[];
  screen_allowed: boolean;
  control_allowed: boolean;
  active: boolean;
};

/** Calls into the Rust side. Every function rejects with a message meant for the user. */
export const ipc = {
  overlayReady: () => invoke<OverlayStart>("overlay_ready"),
  notchBounds: (area: Rect | null) => invoke<void>("notch_bounds", { area }),
  sendText: (text: string) => invoke<void>("send_text", { text }),
  closeComposer: () => invoke<void>("close_composer"),
  loadSettings: () => invoke<SettingsView>("load_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  setKey: (slot: KeySlot, key: string | null) => invoke<void>("set_key", { slot, key }),
  listModels: (choice: ModelChoice) => invoke<string[]>("list_models", { choice }),
  openPermission: (permission: "screen" | "control") =>
    invoke<void>("open_permission", { permission }),
  setSession: (active: boolean) => invoke<void>("set_session", { active }),
};

/** Subscribes to everything on Dex's event bus. Returns the function that unsubscribes. */
export function onEvent(handle: (event: Event) => void): () => void {
  const listening = listen<Event>("dex", ({ payload }) => handle(payload));
  return () => {
    void listening.then((stop) => stop());
  };
}
