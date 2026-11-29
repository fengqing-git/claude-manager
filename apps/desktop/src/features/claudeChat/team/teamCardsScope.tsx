// Collaboration is shown only on the 協作 page (docs/role-teams.md〈介面〉): its lead
// conversation wraps the transcript in this scope, and there tasks handed out are cards and
// their news reads as the app's own. Elsewhere the same calls are plain tool rows.
import { createContext, type ReactNode, useContext } from 'react';

const TeamCards = createContext(false);

export function TeamCardsScope({ children }: { children: ReactNode }) {
  return <TeamCards.Provider value={true}>{children}</TeamCards.Provider>;
}

/** Whether the transcript on screen draws collaboration as cards. */
export function useTeamCards(): boolean {
  return useContext(TeamCards);
}
