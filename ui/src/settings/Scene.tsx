import { useEffect, useRef, useState } from "react";
import { blur, HEIGHT, painter, WIDTH } from "./landscape";

/** The moments of a round, side by side and one below the other. settings.css has the same. */
const COLUMNS = 8;
const ROWS = 6;
/** Moments that are worked out at once, so that the window stays quick while it opens. */
const AT_ONCE = 3;

/**
 * The picture, in motion. All of its moments are drawn once, and from then on the graphics chip
 * only moves the sheet behind a frame. So it costs next to nothing while it is shown.
 */
export function Scene() {
  const sheet = useRef<HTMLCanvasElement>(null);
  const [isComplete, setComplete] = useState(false);

  useEffect(() => {
    const context = sheet.current?.getContext("2d");
    if (!context) return;
    const paint = painter();
    let next = 0;
    let timer = 0;
    const draw = () => {
      for (const end = next + AT_ONCE; next < Math.min(end, COLUMNS * ROWS); next++) {
        const [column, row] = [next % COLUMNS, Math.floor(next / COLUMNS)];
        context.putImageData(paint(next / (COLUMNS * ROWS)), column * WIDTH, row * HEIGHT);
      }
      if (next === COLUMNS * ROWS) setComplete(true);
      else timer = window.setTimeout(draw);
    };
    draw();
    return () => window.clearTimeout(timer);
  }, []);

  return (
    <div className="scene" aria-hidden="true">
      <div className="scene-frame">
        <div className="scene-rows" data-moving={isComplete}>
          <canvas ref={sheet} width={WIDTH * COLUMNS} height={HEIGHT * ROWS} />
        </div>
      </div>
    </div>
  );
}

/** The same place, out of focus. */
export function Backdrop() {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const { current } = canvas;
    current?.getContext("2d")?.putImageData(blur(current.width, current.height), 0, 0);
  }, []);
  return (
    <div className="backdrop" aria-hidden="true">
      <canvas ref={canvas} width={88} height={64} />
    </div>
  );
}
