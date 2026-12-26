import type { Answer } from "./types";

/** Red, green and blue from 0 to 255, and how solid it is from 0 to 1. */
type Colour = { red: number; green: number; blue: number; alpha: number };

const HEX = /^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const NOTATION = /^(rgb|hsl)a?\(\s*([^()]+)\)$/i;

const clamp = (value: number, most: number) => Math.min(most, Math.max(0, value));
const round = (value: number, digits = 0) => Math.round(value * 10 ** digits) / 10 ** digits;

function read(text: string): Colour | null {
  const digits = HEX.exec(text)?.[1];
  if (digits) {
    const full = digits.length <= 4 ? digits.replace(/./g, "$&$&") : digits;
    const [red = 0, green = 0, blue = 0, alpha = 255] = (full.match(/../g) ?? []).map((pair) =>
      Number.parseInt(pair, 16),
    );
    return { red, green, blue, alpha: round(alpha / 255, 3) };
  }
  const [, kind = "", list = ""] = NOTATION.exec(text) ?? [];
  const parts = list.split(/[\s,/]+/).filter(Boolean);
  if (parts.length < 3 || parts.length > 4) return null;
  /** A number, or a percentage of `whole`. */
  const value = (index: number, whole: number) => {
    const part = parts[index] ?? "1";
    const number = Number(part.replace(/%$|deg$/, ""));
    return part.endsWith("%") ? (number / 100) * whole : number;
  };
  const alpha = clamp(value(3, 1), 1);
  const three =
    kind.toLowerCase() === "rgb"
      ? [value(0, 255), value(1, 255), value(2, 255)]
      : fromHsl(value(0, 360), value(1, 1), value(2, 1));
  if ([...three, alpha].some(Number.isNaN)) return null;
  const [red = 0, green = 0, blue = 0] = three.map((part) => clamp(Math.round(part), 255));
  return { red, green, blue, alpha };
}

function fromHsl(hue: number, saturation: number, lightness: number): number[] {
  const most = saturation * Math.min(lightness, 1 - lightness);
  return [0, 8, 4].map((from) => {
    const place = (((from + hue / 30) % 12) + 12) % 12;
    return 255 * (lightness - most * Math.max(-1, Math.min(place - 3, 9 - place, 1)));
  });
}

function toHsl({ red, green, blue }: Colour): [number, number, number] {
  const [r, g, b] = [red / 255, green / 255, blue / 255];
  const [high, low] = [Math.max(r, g, b), Math.min(r, g, b)];
  const [range, lightness] = [high - low, (high + low) / 2];
  if (range === 0) return [0, 0, lightness];
  const sector =
    high === r ? (g - b) / range : high === g ? (b - r) / range + 2 : (r - g) / range + 4;
  return [(sector * 60 + 360) % 360, range / (1 - Math.abs(2 * lightness - 1)), lightness];
}

/** Undoes the curve of the screen, so that light can be added up. */
const linear = (value: number) => {
  const part = value / 255;
  return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
};

function toOklch({ red, green, blue }: Colour): [number, number, number] {
  const [r, g, b] = [linear(red), linear(green), linear(blue)];
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const c = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const chroma = Math.hypot(a, c);
  const hue = chroma < 0.0004 ? 0 : ((Math.atan2(c, a) * 180) / Math.PI + 360) % 360;
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, chroma, hue];
}

/** How well text in one of two brightnesses can be read on the other, from 1 to 21. From 4.5 on
 * it is fine. */
const contrast = (one: number, other: number) =>
  (Math.max(one, other) + 0.05) / (Math.min(one, other) + 0.05);

/** Shows "#ff7d9c", "rgb(255 125 156)" and "hsl(346 100% 75%)", and writes it in every way. */
export function colour(text: string): Answer | null {
  const asked = text.trim();
  const found = read(asked);
  if (!found) return null;
  const { red, green, blue, alpha } = found;
  const hex = [red, green, blue, ...(alpha < 1 ? [Math.round(alpha * 255)] : [])]
    .map((part) => part.toString(16).padStart(2, "0"))
    .join("");
  const solid = alpha < 1 ? ` / ${round(alpha, 2)}` : "";
  const [hue, saturation, lightness] = toHsl(found);
  const [light, chroma, angle] = toOklch(found);
  const rgb = `rgb(${red} ${green} ${blue}${solid})`;
  const hsl = `hsl(${round(hue)} ${round(saturation * 100)}% ${round(lightness * 100)}%${solid})`;
  const oklch = `oklch(${round(light, 3)} ${round(chroma, 3)} ${round(angle, 1)}${solid})`;
  const bright = 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
  const [onWhite, onBlack] = [contrast(bright, 1), contrast(bright, 0)];
  return {
    kind: "colour",
    asked,
    value: `#${hex.toUpperCase()}`,
    copy: `#${hex}`,
    swatch: rgb,
    note: `${onWhite.toFixed(1)} on white, ${onBlack.toFixed(1)} on black`,
    details: [
      { label: "RGB", value: rgb },
      { label: "HSL", value: hsl },
      { label: "OKLCH", value: oklch },
    ],
  };
}
