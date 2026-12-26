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

/** The window of the box. It grows out of the notch when it opens, and folds up into it again. */
export function Composer() {
  const field = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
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
  const refresh = useRef(box.refresh);
  useEffect(() => {
    refresh.current = box.refresh;
  });

  useEffect(() => {
    const unfold = () => {
      refresh.current();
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
      refresh.current();
      setOpen(false);
    };
    if (document.hasFocus()) unfold();
    const close = () => host.close?.();
    window.addEventListener("focus", unfold);
    window.addEventListener("blur", away);
    window.addEventListener("fold", close);
    return () => {
      window.removeEventListener("focus", unfold);
      window.removeEventListener("blur", away);
      window.removeEventListener("fold", close);
    };
  }, [host]);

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
      />
    </div>
  );
}
