import { useEffect, useMemo, useRef, useState } from "react";
import { copyText } from "../lib/copy";
import { useGlass } from "../lib/glass";
import { type ComposerStart, ipc } from "../lib/ipc";
import { lookStyle, PLAIN_LOOK } from "../lib/look";
import { Box } from "./Box";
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
  const { refresh, hear, show } = box;
  const latest = useRef({ refresh, hear, show });
  useEffect(() => {
    latest.current = { refresh, hear, show };
  });

  useEffect(() => {
    const unfold = () => {
      latest.current.refresh();
      setStays(null);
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
    const away = () => {
      latest.current.refresh();
      setStays(null);
      setOpen(false);
    };
    const lookup = async (event: Event) => {
      const { id, text } = (event as CustomEvent<{ id: number; text: string }>).detail;
      const found = await latest.current.hear(text).catch(() => null);
      if (!found) return ipc.answered(id, null);
      const say = found.answer.say ?? HERE;
      // Whoever is typing here does not want to lose that. They hear the answer.
      if (document.hasFocus()) return ipc.answered(id, say);
      latest.current.show(found);
      await ipc.composerReady().then(setStart, console.error);
      // Only after this the window is there, so that the box can be seen unfolding.
      await ipc.answered(id, say);
      setStays(LINGER_MS + say.length * LETTER_MS);
      setOpen(true);
    };
    const reply = (event: Event) => void lookup(event).catch(console.error);
    if (document.hasFocus()) unfold();
    const close = () => host.close?.();
    window.addEventListener("focus", unfold);
    window.addEventListener("blur", away);
    window.addEventListener("fold", close);
    window.addEventListener("lookup", reply);
    return () => {
      window.removeEventListener("focus", unfold);
      window.removeEventListener("blur", away);
      window.removeEventListener("fold", close);
      window.removeEventListener("lookup", reply);
    };
  }, [host]);

  // Clicks next to the box go to what is behind it, so it has to be known where it is.
  const isShown = stays !== null && open;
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
      />
    </div>
  );
}
