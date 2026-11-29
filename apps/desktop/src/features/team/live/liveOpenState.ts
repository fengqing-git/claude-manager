import { useCallback, useState } from 'react';

const KEY = 'cm:team-live-open';
const MAX_REMEMBERED = 200;

/** The tasks whose live transcript was left open on their card, latest last. */
function readOpen(): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(value) ? value.filter((id): id is string => typeof id === 'string') : [];
  } catch {
    return [];
  }
}

function writeOpen(ids: readonly string[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(ids.slice(-MAX_REMEMBERED)));
  } catch {
    // Not remembered: the card opens closed next time, as it does at first.
  }
}

/** Whether a card shows its task's live transcript; closed at first, then as last left. */
export function useLiveOpen(job: string): [boolean, (isOpen: boolean) => void] {
  const [isOpen, setIsOpen] = useState(() => readOpen().includes(job));
  const set = useCallback(
    (next: boolean) => {
      setIsOpen(next);
      const others = readOpen().filter((id) => id !== job);
      writeOpen(next ? [...others, job] : others);
    },
    [job],
  );
  return [isOpen, set];
}
