import { type ReactNode, type RefObject, useEffect, useRef, useState } from "react";

/** Whether an element is, or has been, in the part of the window that `margin` leaves. */
export function useInView(
  element: RefObject<HTMLElement | null>,
  { margin = "0px", once = false } = {},
) {
  const [isIn, setIn] = useState(false);
  useEffect(() => {
    if (!element.current) return;
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry) return;
        setIn(entry.isIntersecting);
        if (entry.isIntersecting && once) seen.disconnect();
      },
      { rootMargin: margin },
    );
    seen.observe(element.current);
    return () => seen.disconnect();
  }, [element, margin, once]);
  return isIn;
}

/** Something that comes up softly when the visitor gets to it. */
export function Reveal({ children, className = "" }: { children: ReactNode; className?: string }) {
  const element = useRef<HTMLDivElement>(null);
  const isIn = useInView(element, { margin: "0px 0px -12% 0px", once: true });
  return (
    <div ref={element} className={`reveal ${className}`} data-in={isIn}>
      {children}
    </div>
  );
}
