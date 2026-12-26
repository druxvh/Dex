import { useCallback, useEffect, useState } from "react";
import { MIXTURES } from "./colours";
import { Dither } from "./Dither";
import { type Field, letters } from "./fields";
import { useTheme } from "./theme";

/** The name in very large letters, made of dots in all colours. */
export function Wordmark() {
  const { theme } = useTheme();
  const [isReady, setReady] = useState(false);
  useEffect(() => {
    const ready = () => setReady(true);
    document.fonts.load("italic 300 100px 'Exo 2'").then(ready, ready);
  }, []);
  const field = useCallback((columns: number, rows: number): Field => {
    const canvas = document.createElement("canvas");
    canvas.width = columns;
    canvas.height = rows;
    const context = canvas.getContext("2d", { willReadFrequently: true });
    if (!context) return letters(() => 0, 1);
    const font = (size: number) => `italic 300 ${size}px "Exo 2", sans-serif`;
    context.font = font(100);
    const wide = context.measureText("dex").width;
    const size = Math.min((columns * 0.86 * 100) / wide, rows * 1.18);
    context.font = font(size);
    context.textAlign = "center";
    context.lineWidth = size * 0.028;
    context.lineJoin = "round";
    context.fillText("dex", columns / 2, rows * 0.93);
    context.strokeText("dex", columns / 2, rows * 0.93); // light letters lose their dots
    const { data } = context.getImageData(0, 0, columns, rows);
    return letters((x, y) => {
      const column = Math.round(x * rows + columns / 2);
      const row = Math.round(y * rows);
      return (data[(row * columns + column) * 4 + 3] ?? 0) / 255;
    }, columns / rows);
  }, []);
  return isReady && <Dither field={field} ramps={MIXTURES[theme].all} className="name" />;
}
