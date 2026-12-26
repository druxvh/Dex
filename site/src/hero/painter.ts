/** Draws the valley with the visitor's graphics chip, one pixel for each of its dots. */

import scene from "../../art/valley.glsl?raw";
import picture from "./valley.frag?raw";

/** Everything that changes from one picture to the next. */
export type Moment = {
  seconds: number;
  /** 0 to 1: how much of the picture is there. */
  shown: number;
  /** 0 to 1: how much of it is night, which begins at `origin`. */
  dark: number;
  origin: { x: number; y: number };
  /** Where the pointer is and how much light it has. */
  hand: { x: number; y: number; light: number };
};

/** The canvas on the page, in CSS pixels. */
export type Area = {
  width: number;
  height: number;
  /** What the visitor sees of it before scrolling. */
  first: number;
  /** The words, which lie on a calmer part of the picture. */
  words: { x: number; y: number; width: number; height: number };
};

export type Painter = {
  /** Fits the picture to the page. */
  fit: (area: Area) => void;
  draw: (moment: Moment) => void;
  /** Loads what shows in one of the themes. Until then, that part stays empty. */
  load: (names: Name[]) => Promise<void>;
};

type Name = "landByDay" | "landByNight" | "clouds";
const FILES: Record<Name, string> = {
  landByDay: "valley-day",
  landByNight: "valley-night",
  clouds: "clouds",
};
const NAMES = Object.keys(FILES) as Name[];

/** Size of a dot, in CSS pixels. */
const DOT = 3;
const SMALL_DOT = 2.4;
/** Below this width, dots are smaller. */
const NARROW = 700;
/** The horizon is this far down what the visitor sees first. */
const HORIZON = 0.74;

const COVER = `#version 300 es
void main() {
  vec2 at = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0);
}`;
const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
#define CURTAINS 24
`;

/** Returns nothing if this browser cannot do it. */
export function openPainter(canvas: HTMLCanvasElement): Painter | null {
  const gl = canvas.getContext("webgl2", { antialias: false, powerPreference: "low-power" });
  const program = gl && link(gl);
  if (!gl || !program) return null;
  const at = (name: string) => gl.getUniformLocation(program, name);
  // biome-ignore lint/correctness/useHookAtTopLevel: this is WebGL and not React
  gl.useProgram(program);
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
  for (const [unit, name] of NAMES.entries()) {
    gl.uniform1i(at(name), unit);
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    // Nothing, until the picture is there.
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
  }
  const spots = Object.fromEntries(
    ["dots", "grain", "horizon", "ends", "shown", "dark", "origin", "hand", "words", "seconds"].map(
      (name) => [name, at(name)],
    ),
  );
  const spot = (name: string) => spots[name] ?? null;
  let size = DOT;

  const load = async (name: Name) => {
    const image = new Image();
    image.src = `${import.meta.env.BASE_URL}${FILES[name]}.webp`;
    await image.decode();
    if (gl.isContextLost()) return;
    gl.activeTexture(gl.TEXTURE0 + NAMES.indexOf(name));
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  };

  return {
    load: async (names) => {
      await Promise.all(names.map(load));
    },
    fit: ({ width, height, first, words }) => {
      const ratio = window.devicePixelRatio || 1;
      // A whole number of the screen's own pixels, so that all dots are the same.
      size = Math.max(1, Math.round((width < NARROW ? SMALL_DOT : DOT) * ratio)) / ratio;
      const [columns, rows] = [Math.ceil(width / size), Math.ceil(height / size)];
      canvas.width = columns;
      canvas.height = rows;
      canvas.style.width = `${columns * size}px`;
      canvas.style.height = `${rows * size}px`;
      gl.viewport(0, 0, columns, rows);
      // As high as the page needs it, or as wide.
      const tall = Math.max(width / 1.6, first * 1.12);
      const horizon = first * HORIZON;
      const end = Math.min(height, horizon + tall * 0.355);
      gl.uniform2f(spot("dots"), columns, rows);
      gl.uniform1f(spot("grain"), size / tall);
      gl.uniform1f(spot("horizon"), horizon / size);
      gl.uniform2f(spot("ends"), (end - first * 0.2) / size, end / size);
      const [x, y] = [words.x + words.width / 2, words.y + words.height / 2];
      gl.uniform4f(
        spot("words"),
        x / size,
        y / size,
        words.width / 2 / size,
        words.height / 2 / size,
      );
    },
    draw: ({ seconds, shown, dark, origin, hand }) => {
      gl.uniform1f(spot("seconds"), seconds);
      gl.uniform1f(spot("shown"), shown);
      gl.uniform1f(spot("dark"), dark);
      gl.uniform2f(spot("origin"), origin.x / size, origin.y / size);
      gl.uniform3f(spot("hand"), hand.x / size, hand.y / size, hand.light);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
  };
}

function link(gl: WebGL2RenderingContext): WebGLProgram | null {
  const program = gl.createProgram();
  for (const [kind, source] of [
    [gl.VERTEX_SHADER, COVER],
    [gl.FRAGMENT_SHADER, `${HEAD}${scene}\n${picture}`],
  ] as const) {
    const shader = gl.createShader(kind);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (gl.getProgramParameter(program, gl.LINK_STATUS)) return program;
  const logs = gl.getAttachedShaders(program)?.map((shader) => gl.getShaderInfoLog(shader));
  console.warn("The valley cannot be drawn here.", ...(logs ?? []));
  return null;
}
