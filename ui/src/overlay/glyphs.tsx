import type { ReactNode } from "react";
import type { EyeShape } from "../bindings/EyeShape";

/**
 * What an eye can be. `open` is the shape from the settings, the others are the same for all:
 * `smile` and `shut` are closed, upwards and downwards. `squint` is one half of `> <`.
 */
export type EyeGlyph =
  "open" | "smile" | "shut" | "flat" | "squint" | "wide" | "puppy" | "heart" | "star" | "spiral";

/** What the mouth can be. Most of the time Dex has none. */
export type MouthGlyph =
  | "smile"
  | "grin"
  | "cat"
  | "round"
  | "yawn"
  | "wavy"
  | "sad"
  | "hmm"
  | "smirk"
  | "tongue"
  | "talk";

const line = (path: string, width: number) => (
  <path
    d={path}
    fill="none"
    stroke="currentColor"
    strokeWidth={width}
    strokeLinecap="round"
    strokeLinejoin="round"
  />
);

/** The corners of a star with five points, around the middle. */
const STAR = Array.from({ length: 10 }, (_, index) => {
  const radius = index % 2 === 0 ? 6.6 : 3.5;
  const angle = (index * Math.PI) / 5;
  return `${(radius * Math.sin(angle)).toFixed(2)},${(-radius * Math.cos(angle)).toFixed(2)}`;
}).join(" ");

export const HEART =
  "M0 6.400C-1.500 5.300-7 1.900-7-2.300-7-4.700-5.300-6.300-3.300-6.300-1.900-6.300-.6-5.600 0-4.300.6-5.600 1.900-6.300 3.300-6.300 5.300-6.300 7-4.700 7-2.300 7 1.900 1.500 5.300 0 6.400z";

const INK = "#0a0b0d";
const ROSE = "#ff6f91";

/** Everything is drawn around the middle of its box, in points at medium size. */
const EYES: Record<Exclude<EyeGlyph, "open">, ReactNode> = {
  smile: line("M-4.700 2C-3.700-3.300 3.700-3.300 4.700 2", 3.2),
  shut: line("M-4.700-1.400C-3.600 3.200 3.600 3.200 4.700-1.400", 3),
  flat: line("M-4 0H4", 3),
  // The left one. The right one is its mirror image.
  squint: line("M-3.400-4 3.200 0-3.400 4", 3),
  wide: (
    <>
      <circle r="6.600" fill="currentColor" />
      <circle r="1.900" fill={INK} />
    </>
  ),
  puppy: (
    <>
      <circle r="7" fill="currentColor" />
      <circle r="5.700" fill={INK} />
      <path
        d="M-4.700 1.800a5 5 0 0 0 9.400 0c-2.600 1.500-6.800 1.500-9.400 0z"
        className="eye-iris"
      />
      <circle cx="-1.800" cy="-2" r="2.100" fill="currentColor" />
      <circle cx="2.100" cy="1.300" r="1" fill="currentColor" />
    </>
  ),
  heart: (
    <>
      <path d={HEART} fill={ROSE} stroke={ROSE} strokeWidth="0.800" strokeLinejoin="round" />
      <ellipse
        cx="-3.600"
        cy="-3"
        rx="1.700"
        ry="1.100"
        fill="#fff"
        transform="rotate(-38 -3.600 -3)"
      />
    </>
  ),
  star: (
    <>
      <polygon
        points={STAR}
        fill="#ffd45e"
        stroke="#ffd45e"
        strokeWidth="2.200"
        strokeLinejoin="round"
      />
      <ellipse
        cx="-1.700"
        cy="-1.900"
        rx="1.500"
        ry="0.900"
        fill="#fff"
        transform="rotate(-38 -1.700 -1.900)"
      />
    </>
  ),
  spiral: line(
    "M0 0a1.200 1.200 0 0 1 2.400 0 2.400 2.400 0 0 1-4.800 0 3.600 3.600 0 0 1 7.200 0 4.800 4.800 0 0 1-9.600 0 6 6 0 0 1 12 0",
    1.3,
  ),
};

const MOUTHS: Record<MouthGlyph, ReactNode> = {
  smile: line("M-3-.8C-2 1.700 2 1.700 3-.8", 1.9),
  grin: (
    <>
      <path
        d="M-4.400-1.800H4.400C4.400 1.900 2.500 4 0 4S-4.400 1.900-4.400-1.800z"
        fill="currentColor"
        stroke="currentColor"
        strokeWidth="0.900"
        strokeLinejoin="round"
      />
      <path
        d="M-2.600 2.600C-1.700 1.200 1.700 1.200 2.600 2.600 1.900 3.500 1 4 0 4S-1.900 3.500-2.600 2.600z"
        fill={ROSE}
      />
    </>
  ),
  cat: line("M-3.900-.8C-3.500 1.400-.5 1.400 0-.7.5 1.400 3.500 1.400 3.900-.8", 1.7),
  round: <ellipse rx="1.500" ry="1.800" fill="currentColor" />,
  yawn: <ellipse rx="2.500" ry="3" fill="currentColor" />,
  wavy: line("M-3.900.5C-3.200-1-2-1-1.300.1S.7 1.200 1.400.1 3.200-1 3.900.5", 1.7),
  sad: line("M-2.700 1C-1.800-1.100 1.800-1.100 2.700 1", 1.8),
  hmm: line("M-2.200.5 2.200-.4", 1.8),
  smirk: line("M-3.400.1C-1.400 1.300 1.700 1 3.400-1.500", 1.8),
  tongue: (
    <>
      <path d="M.1-.2V1.500a1.600 1.600 0 0 0 3.200 0V-.2z" fill={ROSE} />
      {line("M-3-.3H3.300", 1.8)}
    </>
  ),
  talk: <ellipse rx="2.700" ry="2.200" fill="currentColor" />,
};

/** One eye. */
export function EyeDrawing({ glyph, shape }: { glyph: EyeGlyph; shape: EyeShape }) {
  if (glyph === "open") return <span className="eye-open" data-shape={shape} />;
  return (
    <svg viewBox="-10 -10 20 20" className="eye-drawing" data-glyph={glyph} aria-hidden="true">
      {EYES[glyph]}
    </svg>
  );
}

export function MouthDrawing({ glyph }: { glyph: MouthGlyph }) {
  return (
    <svg viewBox="-6 -6 12 12" className="mouth-drawing" aria-hidden="true">
      {MOUTHS[glyph]}
    </svg>
  );
}

/** Mirrored glasses over both eyes, with a light that runs across them. */
export function Shades({ id }: { id: string }) {
  const lens =
    "M-19-5.200H-2.200C-2 1.200-4.700 6.500-10.300 6.500-16.300 6.500-19.200 1.200-19-5.200z";
  return (
    <svg viewBox="-21 -8 42 16" className="eye-shades" aria-hidden="true">
      <defs>
        <linearGradient id={`${id}-lens`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="var(--accent)" />
          <stop offset="1" stopColor="var(--accent-trail)" />
        </linearGradient>
        <clipPath id={`${id}-clip`}>
          <path d={lens} />
          <path d={lens} transform="scale(-1 1)" />
        </clipPath>
      </defs>
      <path d={lens} fill={`url(#${id}-lens)`} />
      <path d={lens} transform="scale(-1 1)" fill={`url(#${id}-lens)`} />
      <g clipPath={`url(#${id}-clip)`}>
        <path
          d="M-17 8-10-8h3.500L-13.500 8zM-11.500 8-4.500-8h1.300L-10.200 8z"
          className="eye-glint"
        />
        <path d="M4 8 11-8h3.500L7.500 8zM9.500 8 16.500-8h1.300L10.800 8z" className="eye-glint" />
      </g>
      <path d="M-20-5.400H20" stroke="#fff" strokeWidth="2.200" strokeLinecap="round" />
    </svg>
  );
}
