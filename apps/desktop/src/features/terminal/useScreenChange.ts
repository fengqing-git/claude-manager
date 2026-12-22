import { useEffect, useRef } from 'react';
import { useTerminalStore } from './terminalStore';

export interface ScreenChange {
  /** The tab now on screen was not open before: it has just been opened. */
  isNew: boolean;
  /** The tab that was on screen closed; this one took its place by itself. */
  isAfterClose: boolean;
}

const NO_TABS: readonly string[] = [];

/** Runs `onChange` each time another of the account's tabs comes on screen, whatever brought it. */
export function useScreenChange(slot: number, onChange: (change: ScreenChange) => void): void {
  const active = useTerminalStore((state) => state.active[slot] ?? null);
  const ids = useTerminalStore((state) => state.order[slot] ?? NO_TABS);
  const latest = useRef(onChange);
  latest.current = onChange;
  const before = useRef({ active, ids });
  useEffect(() => {
    const was = before.current;
    before.current = { active, ids };
    if (was.active === active || active === null) return;
    latest.current({
      isNew: !was.ids.includes(active),
      isAfterClose: was.active !== null && !ids.includes(was.active),
    });
  }, [active, ids]);
}
