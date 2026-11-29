// The effort each conversation last ran at, so starting it again (Reopen, a new tab from the list,
// the app's next launch) goes on at that effort: `--effort` lasts one launch, and the folder's
// effort may have moved on since. The prompt cache is kept per effort on some models, so a
// conversation that came back at another one would read its whole past again. Saved in this
// window's storage, and checked when read back.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import { isEffort } from '../modelCatalog';
import { isRecord } from '../wireValues';

const MAX_SESSIONS = 300;
const STORAGE_KEY = 'cm:chat-session-effort';
const SESSION_ID = /^[A-Za-z0-9][\w-]{0,127}$/;

interface SessionEffortState {
  /** By Claude Code session id; the one set most recently comes last. */
  sessions: Record<string, string>;
}

function loaded(persisted: unknown): Record<string, string> {
  if (!isRecord(persisted) || !isRecord(persisted.sessions)) return {};
  const entries = Object.entries(persisted.sessions).flatMap(([session, effort]) =>
    SESSION_ID.test(session) && typeof effort === 'string' && isEffort(effort)
      ? [[session, effort] as const]
      : [],
  );
  return Object.fromEntries(entries.slice(-MAX_SESSIONS));
}

export const useSessionEffort = create<SessionEffortState>()(
  persist(() => ({ sessions: {} }), {
    name: STORAGE_KEY,
    storage: createJSONStorage(() => localStorage),
    partialize: (state) => ({ sessions: state.sessions }),
    merge: (persisted, current) => ({ ...current, sessions: loaded(persisted) }),
  }),
);

/** The effort the session last ran at; null when this window never saw it run. */
export function sessionEffortOf(session: string | undefined): string | null {
  return session ? (useSessionEffort.getState().sessions[session] ?? null) : null;
}

/** Keeps the effort a session runs at now; anything but a level `--effort` takes is left out. */
export function rememberSessionEffort(session: string | null, effort: string | null): void {
  if (!session || !SESSION_ID.test(session) || !isEffort(effort)) return;
  useSessionEffort.setState((state) => {
    if (state.sessions[session] === effort) return state;
    const { [session]: _previous, ...others } = state.sessions;
    const entries = [...Object.entries(others), [session, effort] as const];
    return { sessions: Object.fromEntries(entries.slice(-MAX_SESSIONS)) };
  });
}
