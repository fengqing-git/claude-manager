// 協作 is shown only on its own page (docs/crew.md〈介面〉): its conversations wrap the transcript in
// this scope, and there 駕駛員's crew calls are cards. Elsewhere the same calls are plain tool rows.
import { createContext, type ReactNode, useContext } from 'react';

const CrewCards = createContext(false);

export function CrewCardsScope({ children }: { children: ReactNode }) {
  return <CrewCards.Provider value={true}>{children}</CrewCards.Provider>;
}

/** Whether the transcript on screen draws crew calls as cards. */
export function useCrewCards(): boolean {
  return useContext(CrewCards);
}
