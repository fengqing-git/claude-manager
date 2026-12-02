import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { type CrewSearch, parseCrewSearch } from './crewSearch';

/** The address after `patch`, whatever older words the one before used. */
export function nextCrewSearch(
  previous: Record<string, unknown>,
  patch: Partial<CrewSearch>,
): CrewSearch {
  const shown = parseCrewSearch(previous);
  // Another task opens at the side unless it says otherwise.
  const at = 'task' in patch ? patch.at : shown.at;
  return parseCrewSearch({ ...shown, ...patch, at });
}

/** Moves within the 協作 page: what is given replaces what the address had. */
export function useCrewNav() {
  const navigate = useNavigate();
  return useCallback(
    (patch: Partial<CrewSearch>) => {
      void navigate({
        to: '/team',
        search: (previous) => nextCrewSearch(previous as Record<string, unknown>, patch),
        replace: true,
      });
    },
    [navigate],
  );
}
