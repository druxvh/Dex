import { expect, it, vi } from "vitest";
import { paneOf } from "./glass";

it("hides the upper corners of the glass above the window", () => {
  const element = document.createElement("div");
  element.style.opacity = "0.5";
  document.body.append(element);
  vi.spyOn(element, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 0, 200, 40));
  expect(paneOf(element, 18)).toEqual({
    x: 10,
    y: -18,
    width: 200,
    height: 58,
    radius: 18,
    opacity: 0.5,
  });
});
