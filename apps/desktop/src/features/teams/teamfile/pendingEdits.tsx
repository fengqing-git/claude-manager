import { createContext, type ReactNode, useContext, useEffect, useId, useRef } from 'react';

/**
 * What keeping an edit came to: kept, not keepable as it stands (the person must fix or drop it),
 * or refused by the daemon (its part says why).
 */
export type FlushResult = 'saved' | 'invalid' | 'failed';

interface Entry {
  isPending: boolean;
  flush: () => Promise<FlushResult>;
}

export type PendingEdits = Map<string, { current: Entry }>;

const Context = createContext<PendingEdits | null>(null);

/** The team file's edits not yet kept: a typed step, the memory's words, the team's new name. */
export function PendingEditsProvider({
  edits,
  children,
}: {
  edits: PendingEdits;
  children: ReactNode;
}) {
  return <Context.Provider value={edits}>{children}</Context.Provider>;
}

/** Tells the sheet this part has an edit that closing it must keep first, and how. */
export function usePendingEdit(isPending: boolean, flush: () => Promise<FlushResult>) {
  const edits = useContext(Context);
  const id = useId();
  const entry = useRef<Entry>({ isPending, flush });
  entry.current = { isPending, flush };
  useEffect(() => {
    if (!edits) return;
    edits.set(id, entry);
    return () => {
      edits.delete(id);
    };
  }, [edits, id]);
}

/**
 * Keeps every pending edit it can. `saved` when nothing is left; `invalid` when one cannot be
 * kept as it stands; `failed` when the daemon refused one.
 */
export async function flushEdits(edits: PendingEdits): Promise<FlushResult> {
  const pending = [...edits.values()].filter((entry) => entry.current.isPending);
  const results = await Promise.all(pending.map((entry) => entry.current.flush()));
  if (results.includes('invalid')) return 'invalid';
  if (results.includes('failed')) return 'failed';
  return 'saved';
}
