// How many open sub-sessions of a tab's conversation run with something else than it does, for the
// row of the model menu that switches them. An open menu stays as it is, so this is asked for
// ahead, as the pointer or the focus comes to the menu's button. Where the answer is not there yet
// the menu waits for it, too short a time to be noticed; one that comes later shows the next time.
import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { useChatStore } from '../chatStore';
import { linkOf } from '../viewer/daemonLink';

/** No second question this soon: the pointer comes to the button, then presses it. */
const FRESH_MS = 1000;
/** An answer this old still does where the next one takes too long. */
const KEPT_MS = 60_000;
const PATIENCE_MS = 80;

const keyOf = (session: string, runsWith: string) => ['subSessionModels', session, runsWith];

/** None where there is nobody to ask, or no answer. */
async function ask(queries: QueryClient, tabId: string, runsWith: string | null): Promise<number> {
  const link = linkOf(tabId);
  if (!link || runsWith === null) return 0;
  const { calls, chat } = link;
  return queries.fetchQuery({
    queryKey: keyOf(chat.session, runsWith),
    queryFn: () =>
      calls.subSessionModels({ chat }).then(
        ({ others }) => others,
        () => 0,
      ),
    staleTime: FRESH_MS,
    gcTime: KEPT_MS,
    networkMode: 'always',
  });
}

function lastHeard(queries: QueryClient, tabId: string, runsWith: string | null): number {
  const link = linkOf(tabId);
  if (!link || runsWith === null) return 0;
  return queries.getQueryData<number>(keyOf(link.chat.session, runsWith)) ?? 0;
}

/** `runsWith`: the conversation's model and effort, which each answer goes by; null for none yet. */
export function useSubSessionModels(tabId: string, isOpen: boolean, runsWith: string | null) {
  const queries = useQueryClient();
  const isOnEngine = useChatStore((state) => state.viewers[tabId] !== undefined);
  const asked = isOnEngine ? runsWith : null;
  // What this opening of the menu shows; null while it waits for the answer.
  const [opening, setOpening] = useState<{ isOpen: boolean; others: number | null }>({
    isOpen: false,
    others: 0,
  });
  let { others } = opening;
  if (opening.isOpen !== isOpen) {
    // While it closes it keeps what it showed.
    if (isOpen) others = asked === null ? 0 : null;
    setOpening({ isOpen, others });
  }

  const isWaiting = isOpen && others === null;
  useEffect(() => {
    if (!isWaiting) return;
    let isOver = false;
    const show = (count: number) => {
      if (!isOver) setOpening({ isOpen: true, others: count });
      isOver = true;
    };
    const timer = setTimeout(() => show(lastHeard(queries, tabId, asked)), PATIENCE_MS);
    void ask(queries, tabId, asked).then(show);
    return () => {
      isOver = true;
      clearTimeout(timer);
    };
  }, [isWaiting, queries, tabId, asked]);

  return {
    others: others ?? 0,
    isReady: !isWaiting,
    askAhead: () => void ask(queries, tabId, asked),
    /** They were switched: what was heard before is no longer so. */
    forget: () =>
      queries.removeQueries({ queryKey: ['subSessionModels', linkOf(tabId)?.chat.session] }),
  };
}
