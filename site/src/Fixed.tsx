/** What stays at the top of the window while the page scrolls. */

import { AnimatePresence } from "motion/react";
import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import { Box } from "../../ui/src/composer/Box";
import { useBox } from "../../ui/src/composer/useBox";
import { lookStyle, PLAIN_LOOK } from "../../ui/src/lib/look";
import { useStrokes } from "../../ui/src/lib/pointer";
import { Notch } from "../../ui/src/overlay/Notch";
import { CODE, GitHubMark } from "./links";
import { STROKED, useDex } from "./phrases";
import { useInView } from "./Reveal";
import { PAGE } from "./Try";
import { middleOf, switchTheme, useTheme } from "./theme";

/** Whether the visitor has scrolled past something. */
function usePassed(selector: string) {
  const [isPassed, setPassed] = useState(false);
  useEffect(() => {
    const element = document.querySelector(selector);
    if (!element) return;
    const seen = new IntersectionObserver(
      ([entry]) => entry && setPassed(!entry.isIntersecting && entry.boundingClientRect.top < 0),
    );
    seen.observe(element);
    return () => seen.disconnect();
  }, [selector]);
  return isPassed;
}

/** The switch between day and night and, once the first section is gone, the way to the code. */
export function Corner() {
  const isShown = usePassed(".hero");
  const { theme } = useTheme();
  return (
    <div className="corner">
      <a className="capsule" href={CODE} data-shown={isShown} inert={!isShown}>
        <GitHubMark />
        <span className="capsule-name">GitHub</span>
      </a>
      <button
        type="button"
        className="switch"
        role="switch"
        aria-checked={theme === "dark"}
        aria-label="Dark mode"
        onClick={(event) => switchTheme(middleOf(event.currentTarget))}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <mask id="moon">
            <rect width="24" height="24" fill="#fff" />
            <circle className="switch-bite" cx="12" cy="12" r="6" fill="#000" />
          </mask>
          <circle className="switch-disc" cx="12" cy="12" r="4.200" mask="url(#moon)" />
          <path
            className="switch-rays"
            d="M12 2.800v2.400M12 18.800v2.400M2.800 12h2.400M18.800 12h2.400M5.500 5.500l1.700 1.700M16.800 16.800l1.700 1.700M18.500 5.500l-1.700 1.700M7.200 16.800l-1.700 1.700"
          />
        </svg>
      </button>
    </div>
  );
}

const LOOK = lookStyle(PLAIN_LOOK);

/**
 * The notch of the page itself, for when the screen under the headline is gone. Like in the app, a
 * click or ⌥D opens the box. It makes way for the `other` notch further down.
 */
export function Perch({ other }: { other: RefObject<HTMLElement | null> }) {
  const [overlay, play] = useDex();
  const isPassed = usePassed(".mac");
  const isMakingWay = useInView(other, { margin: "-20% 0px -20% 0px" });
  const isShown = isPassed && !isMakingWay;
  const [isNear, setNear] = useState(false);
  const [isOpen, setOpen] = useState(false);
  useStrokes(isNear, (kind) => play(STROKED[kind]));
  const field = useRef<HTMLInputElement>(null);
  const host = useMemo(() => ({ ...PAGE, close: () => setOpen(false) }), []);
  const box = useBox(host);

  useEffect(() => {
    const toggle = (event: KeyboardEvent) => {
      // With the Option key, D is another letter. Elsewhere, Alt and D belong to the browser.
      if (event.code !== "KeyD" || !event.altKey || event.metaKey || event.ctrlKey) return;
      if (!navigator.platform.startsWith("Mac")) return;
      event.preventDefault();
      setOpen((before) => !before);
    };
    window.addEventListener("keydown", toggle);
    return () => window.removeEventListener("keydown", toggle);
  }, []);
  useEffect(() => {
    if (!isOpen) return;
    const before = document.activeElement;
    field.current?.focus({ preventScroll: true });
    field.current?.select();
    return () => {
      if (before instanceof HTMLElement) before.focus({ preventScroll: true });
    };
  }, [isOpen]);

  return (
    <>
      <div className="perch" style={LOOK} data-hidden={isOpen}>
        <AnimatePresence>
          {isShown && (
            <button
              key="notch"
              type="button"
              className="perch-notch"
              aria-label="Open Dex’s box, Option D"
              onPointerEnter={(event) => setNear(event.pointerType === "mouse")}
              onPointerLeave={() => setNear(false)}
              onClick={() => {
                setNear(false);
                setOpen(true);
              }}
            >
              <Notch overlay={overlay} look={PLAIN_LOOK} near={isNear} />
            </button>
          )}
        </AnimatePresence>
      </div>
      <div
        className="perch-box"
        style={LOOK}
        data-open={isOpen}
        inert={!isOpen}
        onPointerDown={(event) => event.target === event.currentTarget && setOpen(false)}
      >
        <Box box={box} look={PLAIN_LOOK} open={isOpen} fromNotch={isShown} field={field} />
      </div>
    </>
  );
}
