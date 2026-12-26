import type { Answer } from "./types";

const BASE64 = /^(?:base64|b64)(?: (encode|decode))? ([\s\S]+)$/i;
const URL_CODE = /^url ?(encode|decode) ([\s\S]+)$/i;
const NUMBER =
  /^(0x[0-9a-f]+|0b[01]+|0o[0-7]+|\d{1,15}) (?:in|to|as) (hex|hexadecimal|binary|octal|decimal)$/i;

const card = (asked: string, value: string): Answer => ({
  kind: "code",
  asked,
  value,
  copy: value,
});

function toBase64(text: string): string {
  // `btoa` only knows the first 256 characters, so the text goes in as bytes.
  return btoa(String.fromCharCode(...new TextEncoder().encode(text)));
}

function fromBase64(code: string): string | null {
  try {
    const bytes = Uint8Array.from(
      atob(code.replace(/\s/g, "").replace(/-/g, "+").replace(/_/g, "/")),
      (c) => c.charCodeAt(0),
    );
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return null; // no Base64, or no text
  }
}

function fromUrl(code: string): string | null {
  try {
    return decodeURIComponent(code.replace(/\+/g, " "));
  } catch {
    return null;
  }
}

/** Translates "base64 hello", "url decode a%20b" and "255 in hex". */
export function code(text: string): Answer | null {
  const said = text.trim();
  if (said.length > 2_000) return null;
  const [, way = "encode", what = ""] = BASE64.exec(said) ?? [];
  if (what) {
    const isBack = way.toLowerCase() === "decode";
    const value = isBack ? fromBase64(what) : toBase64(what);
    return value === null ? null : card(isBack ? "From Base64" : "To Base64", value);
  }
  const [, direction = "", part = ""] = URL_CODE.exec(said) ?? [];
  if (part) {
    const isBack = direction.toLowerCase() === "decode";
    const value = isBack ? fromUrl(part) : encodeURIComponent(part);
    return value === null ? null : card(isBack ? "From a URL" : "For a URL", value);
  }
  const [, number = "", system = ""] = NUMBER.exec(said) ?? [];
  const value = Number(number);
  if (!number || !Number.isSafeInteger(value)) return null;
  const written = {
    d: String(value),
    h: `0x${value.toString(16).toUpperCase()}`,
    b: `0b${value.toString(2)}`,
    o: `0o${value.toString(8)}`,
  };
  const wanted = system.charAt(0).toLowerCase() as keyof typeof written;
  const names = { d: "Decimal", h: "Hex", b: "Binary", o: "Octal" };
  const others = (Object.keys(written) as (keyof typeof written)[]).filter((key) => key !== wanted);
  const details = others.map((key) => ({ label: names[key], value: written[key] }));
  return { ...card(number, written[wanted]), details };
}
