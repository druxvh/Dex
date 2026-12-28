import { useCallback, useRef, useState } from "react";
import { type Rates, readRates } from "./answers";
import type { Host } from "./useBox";

/** How long rates are good for. */
const FRESH_MS = 6 * 3_600_000;
/** How long to wait before the next try after a failure. */
const PAUSE_MS = 60_000;
/** Older ones than this only come from somebody who could not get any others. No weekend is longer. */
const OLD_MS = 5 * 24 * 3_600_000;

/** What money is worth. Nobody is asked for it before somebody wants to know. */
export function useRates(host: Host) {
  const [rates, setRates] = useState<Rates>();
  const latest = useRef<Rates>(undefined);
  /** Until when there is nothing to ask for. */
  const [until, loading] = [useRef(0), useRef<Promise<void>>(undefined)];

  /** Gets new ones if it is time, and resolves once they are there. */
  const refresh = useCallback(async () => {
    if (!host.rates || (Date.now() < until.current && !loading.current)) return;
    loading.current ??= host
      .rates()
      .then(readRates, () => null)
      .then((fresh) => {
        const days = [...(fresh?.values() ?? [])].map(({ day }) => Date.parse(day));
        const isNew = Date.now() - Math.max(...days) < OLD_MS;
        until.current = Date.now() + (isNew ? FRESH_MS : PAUSE_MS);
        loading.current = undefined;
        if (!fresh) return;
        latest.current = fresh;
        setRates(fresh);
      });
    await loading.current;
  }, [host, until, loading]);
  return { rates, latest, refresh };
}
