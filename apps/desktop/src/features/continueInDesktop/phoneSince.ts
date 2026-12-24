// The conversations a phone went on with since they went to Claude Desktop, by session: the
// background service says only which run now. The latest are kept across launches, in this window's
// storage.
import { create } from 'zustand';

const KEY = 'cm:phone-since';
const MOST_KEPT = 100;

function read(): ReadonlySet<string> {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return new Set(Array.isArray(kept) ? kept.filter((each) => typeof each === 'string') : []);
  } catch {
    return new Set();
  }
}

const usePhoneSince = create<{ sessions: ReadonlySet<string> }>()(() => ({ sessions: read() }));

function keep(sessions: readonly string[]): void {
  const latest = sessions.slice(-MOST_KEPT);
  usePhoneSince.setState({ sessions: new Set(latest) });
  try {
    localStorage.setItem(KEY, JSON.stringify(latest));
  } catch {
    // A full or blocked storage only costs what a tab says after the next launch.
  }
}

/** A phone goes on with it: Claude Desktop had let go of it. */
export function notePhone(session: string): void {
  const { sessions } = usePhoneSince.getState();
  const key = session.toLowerCase();
  if (!sessions.has(key)) keep([...sessions, key]);
}

/** It went to Claude Desktop again. */
export function forgetPhone(session: string): void {
  const { sessions } = usePhoneSince.getState();
  const key = session.toLowerCase();
  if (sessions.has(key)) keep([...sessions].filter((each) => each !== key));
}

export function useWasOnPhone(session: string | null): boolean {
  return usePhoneSince(({ sessions }) => session !== null && sessions.has(session.toLowerCase()));
}
