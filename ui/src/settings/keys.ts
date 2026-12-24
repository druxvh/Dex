import type { KeySlot } from "../bindings/KeySlot";
import type { ModelChoice } from "../bindings/ModelChoice";

const KNOWN: Record<string, KeySlot> = {
  "https://api.anthropic.com": "anthropic",
  "https://api.openai.com": "openai",
  "https://generativelanguage.googleapis.com": "gemini",
};

/**
 * Whose key the server at `url` gets, or null while the address is incomplete. This only
 * decides which field to show: the Rust side works it out again before it sends a key.
 */
export function keySlot(url: string): KeySlot | null {
  if (!/^https?:\/\//i.test(url) || !URL.canParse(url)) return null;
  const { origin } = new URL(url);
  return KNOWN[origin] ?? { server: origin };
}

/** Whose key the model needs, or null if it needs none or the address is incomplete. */
export function modelSlot(choice: ModelChoice | null): KeySlot | null {
  if (choice?.provider !== "compatible") return choice?.provider ?? null;
  return keySlot(choice.base_url ?? "");
}

/** A name for the slot, which also tells slots apart. */
export function slotName(slot: KeySlot): string {
  if (typeof slot === "object") return slot.server.replace(/^https:\/\//, "");
  return NAMES[slot];
}

const NAMES: Record<Extract<KeySlot, string>, string> = {
  anthropic: "Anthropic",
  openai: "OpenAI",
  gemini: "Google",
  livekit_key: "LiveKit key",
  livekit_secret: "LiveKit secret",
};
