/** A point on the outline of a rounded rectangle, relative to its top left corner. */
export type Spot = { x: number; y: number };

/**
 * Returns `count + 1` spots at equal distances along the outline, clockwise from the middle
 * of the top edge. The last spot is the first one again, so the path can loop.
 *
 * Equal distances matter: the browser moves between keyframes in equal time, so this is what
 * makes the beam travel at a constant speed on the long edges and around the corners.
 */
export function perimeter(width: number, height: number, radius: number, count: number): Spot[] {
  const r = Math.min(radius, width / 2, height / 2);
  const across = width - 2 * r;
  const down = height - 2 * r;
  const corner = (Math.PI / 2) * r;
  const total = 2 * (across + down) + 4 * corner;

  const arc = (cx: number, cy: number, from: number) => (along: number) => {
    const angle = from + along / r;
    return { x: cx + r * Math.cos(angle), y: cy + r * Math.sin(angle) };
  };
  const pieces: [number, (along: number) => Spot][] = [
    [across / 2, (along) => ({ x: width / 2 + along, y: 0 })],
    [corner, arc(width - r, r, -Math.PI / 2)],
    [down, (along) => ({ x: width, y: r + along })],
    [corner, arc(width - r, height - r, 0)],
    [across, (along) => ({ x: width - r - along, y: height })],
    [corner, arc(r, height - r, Math.PI / 2)],
    [down, (along) => ({ x: 0, y: height - r - along })],
    [corner, arc(r, r, Math.PI)],
    [across / 2, (along) => ({ x: r + along, y: 0 })],
  ];

  return Array.from({ length: count + 1 }, (_, index) => {
    let along = (total * (index % count)) / count;
    for (const [length, at] of pieces) {
      if (along < length) return at(along);
      along -= length;
    }
    return { x: width / 2, y: 0 }; // only reached through rounding
  });
}
