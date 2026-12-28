import { renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SHIPPED } from "./answers/money";
import type { Host } from "./useBox";
import { useRates } from "./useRates";

const DAY = 24 * 3_600_000;
const table = (day: number) =>
  [...SHIPPED.keys()].map((quote) => ({
    quote,
    rate: 1.1,
    date: new Date(day).toISOString().slice(0, 10),
  }));

it("asks for new rates again soon if it only got old ones", async () => {
  const now = vi.spyOn(Date, "now");
  const start = Date.parse("2026-12-28T10:00:00Z");
  const rates = vi.fn(async () => table(start - 10 * DAY));
  const { result } = renderHook(() => useRates({ rates } as unknown as Host));
  const refreshAt = async (time: number) => {
    now.mockReturnValue(start + time);
    await result.current.refresh();
    return rates.mock.calls.length;
  };
  expect(await refreshAt(0)).toBe(1);
  expect(result.current.latest.current?.get("USD")?.rate).toBe(1.1);
  expect(await refreshAt(30_000)).toBe(1);
  // The network is back.
  rates.mockResolvedValue(table(start - DAY));
  expect(await refreshAt(61_000)).toBe(2);
  expect(await refreshAt(3_600_000)).toBe(2);
  expect(await refreshAt(7 * 3_600_000)).toBe(3);
  now.mockRestore();
});
