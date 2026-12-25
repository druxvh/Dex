const PATHS = {
  general: "M2.5 5h6M12 5h1.5M2.5 11H4M7.5 11h6M10.2 3.3v3.4M5.8 9.3v3.4",
  model: "M5 4.5h6v7H5zM8 2v2.5M8 11.5V14M2.5 6.5H5M2.5 9.5H5M11 6.5h2.5M11 9.5h2.5M7 6.8h2v2.4H7z",
  voice:
    "M8 2.2a1.8 1.8 0 0 1 1.8 1.8v3.6a1.8 1.8 0 0 1-3.6 0V4A1.8 1.8 0 0 1 8 2.2zM3.8 7.4a4.2 4.2 0 0 0 8.4 0M8 11.6V14",
  appearance: "M8 2.5a5.5 5.5 0 1 0 0 11zM8 2.5a5.5 5.5 0 0 1 0 11M8 5.5h4.6M8 8h5.4M8 10.5h4.6",
  history: "M2.8 8A5.2 5.2 0 1 0 4.5 4.2L2.8 5.7M2.8 2.9v2.8h2.8M8 5.2V8l2 1.4",
  account:
    "M8 7.6a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM3.2 13.4c.5-2.3 2.4-3.6 4.8-3.6s4.3 1.3 4.8 3.6",
  check: "M3.5 8.4l3 3 6-6.6",
  mail: "M2.5 4h11v8h-11zM2.8 4.4 8 8.6l5.2-4.2",
} as const;

export type IconName = keyof typeof PATHS;

/** A line drawing the size of a letter, in the colour of the text around it. */
export function Icon({ name }: { name: IconName }) {
  return (
    <svg viewBox="0 0 16 16" className="icon" aria-hidden="true">
      <path d={PATHS[name]} />
    </svg>
  );
}
