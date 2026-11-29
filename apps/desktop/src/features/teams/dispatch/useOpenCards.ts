import { useMemo } from 'react';
import { useTeam, useTeamSuggestions } from '@/ipc/teamsQueries';
import type { OpenCards } from './cards';

/** The open suggestion cards of `team` by id, once read (see `cards.ts`). */
export function useOpenCards(team: string | undefined): OpenCards {
  const { data: found } = useTeam(team ?? '');
  const { data: cards } = useTeamSuggestions(team ?? '', found?.dispatch !== undefined);
  return useMemo(
    () =>
      cards
        ? new Set(cards.filter((card) => card.state === 'open').map((card) => card.id))
        : undefined,
    [cards],
  );
}
