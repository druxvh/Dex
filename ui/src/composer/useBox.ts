import { type KeyboardEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { App } from "../lib/ipc";
import { answer, here } from "./answers";
import { lookUp, type Spoken } from "./lookup";
import { type Action, type Result, suggest, wantedApp } from "./suggest";
import { useRates } from "./useRates";

/** What the box needs from where it is: the window of the app, or a web page that shows it. */
export type Host = {
  /** Finds applications whose names a text begins. */
  findApps: (text: string) => Promise<App[]>;
  /** Hands a request to Dex. Rejects with a message for the user. */
  ask: (text: string) => Promise<void>;
  copy: (text: string) => Promise<void>;
  /** Gets what money is worth today, as `RATES_URL` sends it. */
  rates?: () => Promise<unknown>;
  /** The user is done here. A web page does not close it. */
  close?: () => void;
};

/** How long a copied answer says so. */
const COPIED_MS = 1100;
/** How long to look at that before the box closes, so that the answer can be pasted. */
const LINGER_MS = 620;

export type Box = ReturnType<typeof useBox>;

/** Everything the box knows and does. How it looks is up to Box.tsx. */
export function useBox(host: Host) {
  const [text, write] = useState("");
  /** Counts the tries at something that is left to chance. */
  const [round, setRound] = useState(0);
  const [found, setFound] = useState<{ name: string; apps: App[] }>({ name: "", apps: [] });
  const [picked, setPicked] = useState(0);
  /** The action that is picked in the menu, while that is open. */
  const [menu, setMenu] = useState<number | null>(null);
  /** The action whose text was just copied. */
  const [copied, setCopied] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const timers = useRef<ReturnType<typeof setTimeout>[]>([]);

  /** What was asked aloud. Dex has said the answer, so it must not be worked out again. */
  const [spoken, setSpoken] = useState<Spoken | null>(null);
  const { rates, latest, refresh: renew } = useRates(host);
  const given = spoken?.text === text ? spoken.answer : null;

  // biome-ignore lint/correctness/useExhaustiveDependencies: each round gives another answer
  const worked = useMemo(() => given ?? answer(text, here(rates)), [given, text, round, rates]);
  const isMoney = worked?.kind === "money";
  useEffect(() => {
    if (isMoney) void renew();
  }, [isMoney, renew]);
  const name = wantedApp(text)?.name ?? "";
  useEffect(() => {
    let isCurrent = true;
    const take = (apps: App[]) => isCurrent && setFound({ name, apps });
    if (name === "") take([]);
    else host.findApps(name).then(take, () => take([]));
    return () => {
      isCurrent = false;
    };
  }, [host, name]);
  const results = useMemo(() => {
    // Until the new ones are there, some of those for a shorter text still fit.
    const fits = (app: App) => app.name.toLowerCase().includes(name.toLowerCase());
    const isOld = found.name !== name;
    const isShorter = found.name !== "" && name.startsWith(found.name);
    const apps = isOld ? found.apps.filter((app) => isShorter && fits(app)) : found.apps;
    return suggest(text, worked, apps);
  }, [text, worked, found, name]);
  const at = Math.min(picked, results.length - 1);
  const result = results[at] as Result;

  const stopTimers = useCallback(() => {
    timers.current.forEach(clearTimeout);
    timers.current = [];
  }, []);
  useEffect(() => stopTimers, [stopTimers]);

  /** For when the box opens or goes away: what was true then may not be true now. */
  const refresh = () => {
    stopTimers();
    setCopied(null);
    if (worked?.kind === "time" || worked?.kind === "date") setRound((before) => before + 1);
  };

  const setText = (next: string) => {
    // Whoever goes on typing is not done here.
    stopTimers();
    setSpoken(null);
    write(next);
    setPicked(0);
    setMenu(null);
    setCopied(null);
    setProblem(null);
  };

  const copy = (action: Action & { text: string }) => {
    host.copy(action.text).then(
      () => {
        setCopied(action.id);
        stopTimers();
        timers.current = [setTimeout(() => setCopied(null), COPIED_MS)];
        if (host.close) timers.current.push(setTimeout(host.close, LINGER_MS));
      },
      () => setProblem("That could not be copied"),
    );
  };
  const ask = (request: string) => {
    const before = text;
    setText("");
    host.ask(request).catch((reason: unknown) => {
      write(before);
      setProblem(String(reason));
    });
  };
  const perform = (action: Action) => {
    setMenu(null);
    if (action.type === "copy") copy(action);
    else if (action.type === "ask") ask(action.text);
    else if (action.type === "fill") setText(action.text);
    else tryAgain();
  };
  const tryAgain = () => {
    setSpoken(null);
    setRound((before) => before + 1);
  };

  /** Works out what somebody asked aloud. Returns null if that is not for the box. */
  const hear = (question: string) => lookUp(question, spoken, { latest, refresh: renew });
  /** Shows it, with the answer that Dex says. */
  const show = (next: Spoken) => {
    setText(next.text);
    setSpoken(next);
  };

  /** Goes back by one step: the menu, then the text, then the box itself. */
  const back = () => {
    if (menu !== null) setMenu(null);
    else if (text !== "") setText("");
    else {
      stopTimers();
      host.close?.();
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // Enter can also confirm a character that takes several keys to write.
    if (event.nativeEvent.isComposing) return;
    const { key, metaKey, ctrlKey } = event;
    const command = metaKey || ctrlKey;
    const { selectionStart, selectionEnd } = event.currentTarget;
    const step = { ArrowDown: 1, ArrowUp: -1 }[key];
    const move = (from: number, count: number) => (from + (step ?? 0) + count) % count;
    const run = () => {
      if (step && menu !== null) setMenu(move(menu, result.actions.length));
      else if (step) setPicked(move(at, results.length));
      else if (key === "Escape") back();
      else if (key === "Enter" && command && text.trim() !== "") ask(text.trim());
      else if (key === "Enter") perform(result.actions[menu ?? 0] ?? result.actions[0]);
      else if (command && key === "k") setMenu(menu === null ? 0 : null);
      else if (command && key === "r" && worked?.again) tryAgain();
      else if (command && key === "c" && worked && selectionStart === selectionEnd) {
        perform(result.actions[0]);
      } else return false;
      return true;
    };
    if (run()) event.preventDefault();
  };

  return {
    text,
    setText,
    results,
    picked: at,
    pick: setPicked,
    result,
    menu,
    setMenu,
    copied,
    problem,
    perform,
    back,
    /** Whether going back can still do something. */
    canGoBack: menu !== null || text !== "" || host.close !== undefined,
    onKeyDown,
    refresh,
    hear,
    show,
  };
}
