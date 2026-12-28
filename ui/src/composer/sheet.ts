import type { Sheet } from "../bindings/Sheet";

/** What Dex has read for the user, as far as it has come. */
export type Page = {
  request: string;
  /** The website or the document, once that is known. Empty if it is about neither. */
  source: string | null;
  /** Dex has all of the text, and not only what can be seen. */
  isWhole: boolean;
  title: string | null;
  blocks: Block[];
  isDone: boolean;
};

/** A piece of text, which can stand out. */
export type Run = { text: string; isBold: boolean };
export type Block = { type: "point" | "text" | "heading"; runs: Run[] };

/** Applies one part of what Dex sends. Returns null if there is nothing to show after all. */
export function grow(page: Page | null, part: Sheet): Page | null {
  if (part.type === "begins") {
    const { request } = part;
    return { request, source: null, isWhole: false, title: null, blocks: [], isDone: false };
  }
  if (!page) return null;
  switch (part.type) {
    case "reads":
      return { ...page, source: part.source, isWhole: part.is_whole };
    case "adds":
      return added(page, part.line);
    case "ends":
      return page.blocks.length > 0 ? { ...page, isDone: true } : null;
  }
}

const HEADING = /^#{1,6}\s+(.+?)\s*#*$/;
const POINT = /^\s*(?:[-*•]|\d{1,2}[.)])\s+(.+)$/;

function added(page: Page, line: string): Page {
  const heading = HEADING.exec(line)?.[1];
  if (heading && page.title === null && page.blocks.length === 0) {
    return { ...page, title: plain(heading) };
  }
  const point = POINT.exec(line)?.[1];
  const type = heading ? "heading" : point ? "point" : "text";
  const block: Block = { type, runs: runs(heading ?? point ?? line.trim()) };
  return { ...page, blocks: [...page.blocks, block] };
}

/** Splits a line at its bold parts. Whatever else is marked is only text. */
function runs(line: string): Run[] {
  return line
    .replace(LINK, "$1")
    .split(/(\*\*[^*]+\*\*)/)
    .filter(Boolean)
    .map((part) => ({ text: plain(part), isBold: part.startsWith("**") && part.length > 4 }));
}

/** Its text is all that is left of it, so it leads nowhere. */
const LINK = /!?\[([^\]]*)\]\((?:[^()]|\([^()]*\))*\)/g;

const plain = (text: string) =>
  text
    .replace(LINK, "$1")
    .replace(/\*\*|__|`/g, "")
    .replace(/(^|\s)[*_](\S.*?\S|\S)[*_](?=\s|[.,;:!?]|$)/g, "$1$2");

const textOf = ({ runs }: Block) => runs.map(({ text }) => text).join("");

/** All of it, for other applications. */
export function copyOf({ title, blocks }: Page): string {
  const lines = blocks.map((block) =>
    block.type === "point" ? `• ${textOf(block)}` : textOf(block),
  );
  return [...(title ? [title, ""] : []), ...lines].join("\n");
}

/** Nobody reads faster than this, and most people a lot slower. */
const LETTER_MS = 62;
const LEAST_MS = 14_000;
const MOST_MS = 120_000;

/** How long it stays once it is complete. */
export const readingTime = (page: Page) =>
  Math.min(MOST_MS, LEAST_MS + copyOf(page).length * LETTER_MS);
