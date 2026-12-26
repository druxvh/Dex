import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { movePointer } from "../lib/pointer";
import { Eyes } from "./Eyes";

afterEach(cleanup);

const gaze = () => {
  const eyes = document.querySelector<HTMLElement>(".eyes");
  return Number(eyes?.style.getPropertyValue("--gaze-x"));
};

it("follows the pointer also while that is on the notch", () => {
  for (const mood of ["idle", "curious", "called"] as const) {
    render(<Eyes mood={mood} shape="pill" toward={null} watches />);
    act(() => movePointer({ x: 400, y: 10 }));
    expect(gaze(), mood).toBeGreaterThan(2);
    act(() => movePointer({ x: -400, y: 10 }));
    expect(gaze(), mood).toBeLessThan(-2);
    cleanup();
  }
});
