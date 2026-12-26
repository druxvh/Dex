import { useEffect, useRef } from "react";

/** How far the eyes can look, in pixels. */
const FAR = 2.6;

/** The name, with eyes that follow the pointer. */
export function Logo() {
  const eyes = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const follow = (event: PointerEvent) => {
      const element = eyes.current;
      if (!element || event.pointerType !== "mouse") return;
      const { x, y, width, height } = element.getBoundingClientRect();
      const [dx, dy] = [event.clientX - x - width / 2, event.clientY - y - height / 2];
      const far = Math.max(1, Math.hypot(dx, dy) / 90);
      const reach = (length: number) => ((length / 90 / far) * FAR).toFixed(2);
      element.style.transform = `translate(${reach(dx)}px, ${reach(dy)}px)`;
    };
    window.addEventListener("pointermove", follow, { passive: true });
    return () => window.removeEventListener("pointermove", follow);
  }, []);
  return (
    <span className="logo">
      <span className="logo-eyes" ref={eyes} aria-hidden="true">
        <i />
        <i />
      </span>
      dex
    </span>
  );
}
