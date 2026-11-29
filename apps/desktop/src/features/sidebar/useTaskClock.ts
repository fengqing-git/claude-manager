// One slow clock for every running task's row: a time that moves every few seconds, from a single
// timer that runs only while some row shows one.
import { useSyncExternalStore } from 'react';

export const TASK_CLOCK_MS = 5000;

let now = Date.now();
let timer: ReturnType<typeof setInterval> | null = null;
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (timer === null) {
    now = Date.now();
    timer = setInterval(() => {
      now = Date.now();
      for (const each of listeners) each();
    }, TASK_CLOCK_MS);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
}

const read = () => now;

/** Now, as of the last tick. */
export function useTaskClock(): number {
  return useSyncExternalStore(subscribe, read);
}
