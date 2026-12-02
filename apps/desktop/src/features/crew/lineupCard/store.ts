// What the person changed on a lineup card, kept while the app runs, so the card in the
// conversation and its pinned copy show the same draft and one scrolled out of the window comes
// back as it was left. Also whether the card is in view now.
import { useMemo } from 'react';
import { create } from 'zustand';
import type { CrewLineup } from '@/ipc/types';
import { draftOf, type LineupDraft } from './draft';

interface LineupState {
  drafts: Record<string, LineupDraft>;
  /** Cards on screen now. */
  inView: Record<string, true>;
  setDraft: (lineup: string, draft: LineupDraft) => void;
  setInView: (lineup: string, isInView: boolean) => void;
}

export const useLineupStore = create<LineupState>((set) => ({
  drafts: {},
  inView: {},
  setDraft: (lineup, draft) => set(({ drafts }) => ({ drafts: { ...drafts, [lineup]: draft } })),
  setInView: (lineup, isInView) =>
    set((state) => {
      if (isInView === (state.inView[lineup] === true)) return state;
      const { [lineup]: _, ...others } = state.inView;
      return { inView: isInView ? { ...others, [lineup]: true } : others };
    }),
}));

export function useLineupDraft(lineup: CrewLineup): [LineupDraft, (draft: LineupDraft) => void] {
  const kept = useLineupStore((state) => state.drafts[lineup.id]);
  const setDraft = useLineupStore((state) => state.setDraft);
  const draft = useMemo(() => kept ?? draftOf(lineup), [kept, lineup]);
  return [draft, (next) => setDraft(lineup.id, next)];
}

/** Forgets every draft; tests start from the proposals. */
export function resetLineupDrafts(): void {
  useLineupStore.setState({ drafts: {}, inView: {} });
}
