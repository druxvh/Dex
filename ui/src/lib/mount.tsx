import { MotionConfig } from "motion/react";
import { type ReactNode, StrictMode } from "react";
import { createRoot } from "react-dom/client";

/** Renders a window's root component. */
export function mount(app: ReactNode) {
  const root = document.getElementById("root");
  if (!root) throw new Error("the page has no #root element");
  createRoot(root).render(
    <StrictMode>
      <MotionConfig reducedMotion="user">{app}</MotionConfig>
    </StrictMode>,
  );
}
