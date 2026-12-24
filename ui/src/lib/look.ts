import type { CSSProperties } from "react";
import type { Accent } from "../bindings/Accent";
import type { Appearance } from "../bindings/Appearance";
import type { NotchSize } from "../bindings/NotchSize";

/** How a window should look. */
export type Look = {
  appearance: Appearance;
  /** Whether this system can blur what is behind a window. */
  can_blur: boolean;
};

/** What Dex looks like until the settings are read. The Rust side has the same defaults. */
export const PLAIN_LOOK: Look = {
  appearance: {
    background: "black",
    tint: 45,
    size: "medium",
    position: "center",
    accent: "mint",
    beam: "glow",
    eyes: "pill",
    expressive: true,
    show_name: true,
    show_captions: true,
    show_hands: true,
    when_idle: "stay",
  },
  can_blur: false,
};

export const SCALE: Record<NotchSize, number> = { small: 0.84, medium: 1, large: 1.22 };

/** Each accent and the colour that trails it in the beam. */
export const ACCENTS: Record<Accent, [string, string]> = {
  mint: ["#8ef3e3", "#93a4ff"],
  blue: ["#7cc4ff", "#8b8cff"],
  violet: ["#c3a6ff", "#ff9ce0"],
  rose: ["#ff9db5", "#ffb884"],
  amber: ["#ffd37a", "#ff9a76"],
  white: ["#ffffff", "#a9b4c8"],
};

/** Glass has to be this dark, in percent, where nothing can blur what is behind it. */
const UNBLURRED_TINT = 92;

/** The variables that style.css draws the notch, the highlights and the composer with. */
export function lookStyle({ appearance, can_blur }: Look): CSSProperties {
  const [accent, trail] = ACCENTS[appearance.accent];
  const scale = SCALE[appearance.size];
  const tint = Math.min(
    100,
    can_blur ? appearance.tint : Math.max(UNBLURRED_TINT, appearance.tint),
  );
  return {
    "--accent": accent,
    "--accent-trail": trail,
    "--size": scale,
    "--spacing": `${0.25 * scale}rem`, // Tailwind measures with it
    "--tint": `${tint}%`,
  } as CSSProperties;
}
