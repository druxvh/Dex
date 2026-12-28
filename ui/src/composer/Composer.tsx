import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Sheet } from "../bindings/Sheet";
import { copyText } from "../lib/copy";
import { useGlass } from "../lib/glass";
import { type ComposerStart, ipc } from "../lib/ipc";
import { lookStyle, PLAIN_LOOK } from "../lib/look";
import { Box } from "./Box";
import { grow, type Page, readingTime } from "./sheet";
import { type Host, useBox } from "./useBox";

const JUSTIFY = { left: "flex-start", center: "center", right: "flex-end" };
/** Time to fold up. The window has to be gone by `FOLDING` in src-tauri/src/windows.rs. */
const FOLD_MS = 210;
/** Room for the corners at the edge, and as far from the side of the screen as the notch. */
const SIDE = 14;
/** How long an answer stays that was asked for aloud: this, and as long as it takes to say it. */
const LINGER_MS = 6_000;
const LETTER_MS = 65;
/** What Dex says if the answer is only for the eyes, such as a password. */
const HERE = "Here it is.";

/**
 * The window of the box. It grows out of the notch when it opens, and folds up into it again.
 *
 * It also shows what was asked aloud. The user goes on working somewhere else then, so it never
 * takes the keyboard, and goes away by itself. A click makes it the box that a key opens.
 */
export function Composer() {
  const field = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  /** How long what it shows to a question stays, while it does. */
  const [stays, setStays] = useState<number | null>(null);
  /** Nobody has opened the box, so the keyboard is somewhere else. */
  const [isAside, setAside] = useState(false);
  /** What somebody is saying to Dex meanwhile, which the box would hide otherwise. */
  const [heard, setHeard] = useState<string | null>(null);
  /** What Dex has read for the user. */
  const [sheet, setSheet] = useState<Page | null>(null);
  const [start, setStart] = useState<ComposerStart>({ active: true, inset: 0, look: PLAIN_LOOK });
  const { look, active } = start;
  const { background, position } = look.appearance;
  // The camera is in the middle. Beside it there is only the menu bar.
  const inset = position === "center" ? start.inset : 0;
  useGlass(panel, open ? 18 : 11, look.can_blur && background === "glass");

  const host = useMemo<Host>(() => {
    const fold = () => {
      setOpen(false);
      return new Promise((done) => setTimeout(done, FOLD_MS));
    };
    return {
      findApps: ipc.findApps,
      rates: ipc.loadRates,
      copy: copyText,
      close: () => void fold().then(ipc.closeComposer).catch(console.error),
      ask: async (text) => {
        await fold();
        try {
          await ipc.sendText(text);
        } catch (problem) {
          // Still here, so it was refused right away. The box says why.
          if (document.hasFocus()) setOpen(true);
          throw problem;
        }
      },
    };
  }, []);
  const box = useBox(host);
  const { text, refresh, hear, show, setText } = box;
  const latest = useRef({ open, text, refresh, hear, show, setText });
  useEffect(() => {
    latest.current = { open, text, refresh, hear, show, setText };
  });
  /** What Dex has written into the field. Everything else in it is the user's. */
  const own = useRef("");
  /** The next text that Dex writes is selected, so that whoever wants to type can go on. */
  const selects = useRef(false);
  /**
   * How far the answers have come. If somebody is typing when one arrives, they only hear it, so it
   * waits until they have seen it. `next` tells which of the two goes on, if any does.
   */
  const pages = useRef<{
    shown: Page | null;
    missed: Page | null;
    next: "shown" | "missed" | null;
  }>({ shown: null, missed: null, next: null });
  const reveal = useCallback(() => {
    const { missed, next } = pages.current;
    if (!missed) return;
    const goesOn = next === "missed";
    const shown = goesOn ? missed : { ...missed, isDone: true };
    pages.current = { shown, missed: null, next: goesOn ? "shown" : null };
    own.current = shown.request;
    selects.current = true;
    setSheet(shown);
    latest.current.setText(shown.request);
  }, []);
  /** Forgets what shows. Whatever is still to come of it has nowhere to go. */
  const forget = useCallback(() => {
    const { missed, next } = pages.current;
    pages.current = { shown: null, missed, next: next === "missed" ? next : null };
    setSheet(null);
  }, []);

  useEffect(() => {
    const unfold = () => {
      latest.current.refresh();
      // They have left without a word, and this is what they come back for.
      if (!latest.current.open) reveal();
      setHeard(null);
      setStays(null);
      setAside(false);
      ipc
        .composerReady()
        .then(setStart, console.error)
        .finally(() => {
          setOpen(true);
          // Whatever is still there can be read again, or typed over.
          field.current?.focus();
          field.current?.select();
        });
    };
    /** Somebody has opened it, or clicked on it. It is theirs until they close it. */
    const isTheirs = () => document.hasFocus() && latest.current.open;
    /** Whoever is typing does not want to lose that. The keyboard alone says little. */
    const isTyping = () => {
      const typed = latest.current.text.trim();
      return isTheirs() && typed !== "" && typed !== own.current.trim();
    };
    const away = () => {
      latest.current.refresh();
      setHeard(null);
      setStays(null);
      setAside(false);
      setOpen(false);
      forget();
    };
    const show = async (start: () => Promise<void>) => {
      await ipc.composerReady().then(setStart, console.error);
      // Only after this the window is there, so that the box can be seen unfolding.
      await start();
      setAside(true);
      setOpen(true);
    };
    const lookup = async (event: Event) => {
      const { id, text } = (event as CustomEvent<{ id: number; text: string }>).detail;
      const found = await latest.current.hear(text).catch(() => null);
      if (!found) return ipc.answered(id, null);
      const say = found.answer.say ?? HERE;
      if (isTyping()) return ipc.answered(id, say);
      forget();
      own.current = found.text;
      latest.current.show(found);
      if (isTheirs()) return ipc.answered(id, say);
      await show(() => ipc.answered(id, say));
      setStays(LINGER_MS + say.length * LETTER_MS);
    };
    const reply = (event: Event) => void lookup(event).catch(console.error);
    const read = (event: Event) => {
      const part = (event as CustomEvent<Sheet>).detail;
      const now = pages.current;
      if (part.type === "begins") now.next = isTyping() ? "missed" : "shown";
      if (!now.next) return;
      now[now.next] = grow(now[now.next], part);
      if (now.next === "missed") return;
      setSheet(now.shown);
      if (part.type === "begins") {
        setStays(null);
        own.current = part.request;
        latest.current.setText(part.request);
        // The window comes with this event, unless it is there.
        if (!isTheirs()) show(async () => {}).catch(console.error);
      }
      if (part.type !== "ends" || isTheirs()) return;
      if (now.shown) setStays(readingTime(now.shown));
      else host.close?.();
    };
    if (document.hasFocus()) unfold();
    const close = () => host.close?.();
    window.addEventListener("focus", unfold);
    window.addEventListener("blur", away);
    window.addEventListener("fold", close);
    // Whoever types sees what they type.
    const listen = (event: Event) =>
      setHeard(isTheirs() ? null : (event as CustomEvent<string | null>).detail);
    window.addEventListener("lookup", reply);
    window.addEventListener("sheet", read);
    window.addEventListener("hearing", listen);
    return () => {
      window.removeEventListener("focus", unfold);
      window.removeEventListener("blur", away);
      window.removeEventListener("fold", close);
      window.removeEventListener("lookup", reply);
      window.removeEventListener("sheet", read);
      window.removeEventListener("hearing", listen);
    };
  }, [host, reveal, forget]);

  // Once they are done with what they were typing, they get to see what has come meanwhile.
  useEffect(() => {
    if (open && text === "") reveal();
  }, [open, text, reveal]);
  useLayoutEffect(() => {
    if (!selects.current || text !== own.current) return;
    selects.current = false;
    field.current?.select();
  }, [text]);

  // Clicks next to the box go to what is behind it, so it has to be known where it is.
  const isShown = isAside && open;
  useEffect(() => {
    const element = panel.current;
    if (!isShown || !element) return;
    const fit = () => {
      const { offsetLeft: x, offsetTop: y, offsetWidth: width, offsetHeight: height } = element;
      ipc.fitAnswer({ x, y, width, height }).catch(console.error);
    };
    const size = new ResizeObserver(fit);
    size.observe(element);
    return () => size.disconnect();
  }, [isShown]);

  return (
    // A click next to the box closes it, like Esc.
    <div
      className="flex h-screen items-start"
      style={{ ...lookStyle(look), justifyContent: JUSTIFY[position], padding: `0 ${SIDE}px` }}
      onPointerDown={(event) => event.target === event.currentTarget && host.close?.()}
    >
      <Box
        box={box}
        look={look}
        open={open}
        fromNotch={active}
        inset={inset}
        panel={panel}
        field={field}
        stays={stays === null ? null : { ms: stays, onEnd: () => host.close?.() }}
        heard={heard}
        // Whoever types something else is done with it.
        sheet={sheet && sheet.request === box.text ? { page: sheet, copy: host.copy } : null}
      />
    </div>
  );
}
