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
  ask: "M2.5 3.5h11V11H7.6L5 13.4V11H2.500z",
  app: "M3 3h4v4H3zM9 3h4v4H9zM3 9h4v4H3zM9 9h4v4H9z",
  sum: "M4 2.500h8v11H4zM6 5h4M6 8h.01M8 8h.01M10 8h.01M6 10.700h.01M8 10.700h.01M10 10.700h.01",
  unit: "M2.500 5.500h10M10 3l2.500 2.500L10 8M13.500 10.500h-10M6 8l-2.500 2.500L6 13",
  money:
    "M2.500 4.500h11v7h-11zM8 6.200a1.800 1.800 0 1 0 0 3.600 1.800 1.800 0 0 0 0-3.600zM4.500 8h.01M11.500 8h.01",
  date: "M2.800 3.800h10.400v9.400H2.800zM2.800 6.800h10.400M5.500 2.300v2.600M10.500 2.300v2.600",
  time: "M8 2.500a5.500 5.500 0 1 0 0 11 5.500 5.500 0 0 0 0-11zM8 5v3.200l2.200 1.300",
  colour: "M8 2.300c2.600 2.900 4 5 4 7a4 4 0 0 1-8 0c0-2 1.400-4.100 4-7z",
  chance:
    "M3 3h10v10H3zM5.800 5.800h.01M10.200 5.800h.01M8 8h.01M5.800 10.200h.01M10.200 10.200h.01",
  code: "M5.500 4.500 2 8l3.500 3.500M10.500 4.500 14 8l-3.500 3.500",
  copy: "M5.500 5.500H13V13H5.500zM10.500 5.500V3H3v7.500h2.500",
  again: "M13 8a5 5 0 1 1-1.500-3.500M13 2.500v2.800h-2.800",
  enter: "M12.500 4v4.500H4M6.500 6 4 8.500 6.500 11",
  leave: "M4.500 4.500l7 7M11.500 4.500l-7 7",
  arrow: "M3 8h10M9.500 4.500 13 8l-3.500 3.500",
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
